//! The preparer: fills the store (`record_store`, `thumb_store`) in the
//! background for every photo under the folders of the folder tree, so that
//! opening any of them later shows its details, filters, map and thumbnails
//! at once instead of reading every photo while the user waits.
//!
//! One thread works through the tree twice: first it brings every folder's
//! records up to date, which is quick and makes the details of the whole
//! tree available; then it makes the thumbnails, which takes reading and
//! decoding each photo whole. For those, one more thread reads the photos
//! ahead, in large pieces and at a low disk priority, and a few decode them
//! at once (`decoders`), so that the disk is the only limit: Windows' JPEG
//! decoder reads in small pieces, which are slow from a hard disk at the
//! lowest priority, and one decoder alone keeps up with no disk. It keeps
//! out of the user's way: its own thread runs in Windows' background mode,
//! the others below normal priority; it waits while the program says it is
//! busy loading what the user looks at, and it ends when the store reaches
//! its size budget. It can be stopped between any two photos. A preparer started later (after the
//! roots changed, or in the next session) passes quickly over what is
//! prepared already: a look at each photo's size and time, and at its
//! thumbnail's header.
//!
//! What it writes is what the program itself writes for the same photos, so
//! the program takes it as complete and does not read those photos again.
//! The records of a folder the program holds in memory are left to the
//! program, which writes them itself.

use crate::decode;
use crate::library;
use crate::loading::THUMBNAIL_EDGE;
use crate::record_store::{self, Record, Stored};
use crate::records::{self, Answer, Job};
use crate::review_xmp::{self, Storage};
use crate::thumb_store;
use std::{
    cell::Cell,
    collections::{HashMap, HashSet, VecDeque, hash_map::Entry},
    fs,
    io::{self, Read, Seek, SeekFrom, Write},
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

/// The program is told about progress at most this often: often enough for
/// a line that moves, rarely enough that drawing it costs nothing.
const TELL_EVERY: Duration = Duration::from_millis(100);
/// How long it sleeps between looks while the program asks it to wait.
const PAUSE_STEP: Duration = Duration::from_millis(100);
/// A note in the store naming the photo the preparer decodes, or the folder
/// whose records it reads; empty in between and while it waits. Decoders
/// include C code (LibRaw, libheif), and a photo that crashes one ends the
/// whole program; left behind by such an end, the note makes the next
/// preparer pass that photo or folder over for good, instead of the program
/// crashing at every start. The program reads it when the user opens it, as
/// before there was a preparer. One preparer at a time holds the note open,
/// so that no other one (an earlier one still on its last photo, or one in
/// a second window of the program) takes its note for a crash's.
const UNDERWAY: &str = "preparing.txt";
/// How long a preparer waits for another one to let go of the note before
/// it leaves the work to that one.
const NOTE_WAIT: Duration = Duration::from_secs(30);
/// What was passed over for that reason, one line each. Kept when the store
/// is emptied.
pub(crate) const PASSED_OVER: &str = "passed-over.txt";
/// Photos the note named together, decoded at the same time when the
/// program ended: which of them did it is not known. The next preparer
/// decodes each alone, after the others; one that ends the program then is
/// passed over.
const SUSPECTS: &str = "suspects.txt";
/// The lists kept when the store is emptied.
pub(crate) const KEPT_LISTS: [&str; 2] = [PASSED_OVER, SUSPECTS];
/// The pieces in which photos are read ahead.
const READ_PIECE: usize = 4 << 20;

/// What to prepare, and where.
#[derive(Clone, Debug)]
pub struct Config {
    /// The store: `<settings folder>\store`.
    pub store: PathBuf,
    /// The folders of the folder tree, in the tree's order. The folders
    /// inside them belong to them.
    pub roots: Vec<PathBuf>,
    /// Whether records hold the rating, flag and keywords of the photo's
    /// file. It must be what the program's own passes read: a record without
    /// a part the program reads is read again by the program.
    pub files: bool,
    /// The store's size in bytes now, and the most it may grow to.
    pub bytes_now: u64,
    pub budget: u64,
    /// How many photos are decoded at once (see `decoders`).
    pub threads: usize,
}

/// How many photos the preparer decodes at once: a quarter of the
/// processor's threads, from 2 to 6. One decoder makes about ten thumbnails
/// of 24-megapixel JPEGs a second, and a hard disk delivers about fourteen
/// of them, so two keep up with it; from an SSD, six make about 55 a second
/// and leave the rest of a larger processor free.
pub fn decoders() -> usize {
    thread::available_parallelism().map_or(2, |threads| threads.get() / 4).clamp(2, 6)
}

/// What the program shares with the preparer while it works. The program
/// keeps one and hands it to every preparer it starts.
#[derive(Debug, Default)]
pub struct Shared {
    /// Set while the program loads what the user looks at: the preparer
    /// waits before its next photo until it is cleared.
    pub pause: AtomicBool,
    /// The folders whose records the program holds in memory and writes
    /// itself: the preparer writes no records for them, only thumbnails.
    /// Folders compare as the store compares them, in any case.
    pub skip: Mutex<HashSet<PathBuf>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    /// The records of every folder.
    #[default]
    Records,
    /// Then the thumbnails of every folder.
    Thumbnails,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    /// Finding the photos under the roots.
    #[default]
    Listing,
    Preparing,
    /// Waiting while the program is busy.
    Paused,
    /// Ended because the store reached its budget with work left.
    Full,
    /// Ended with every photo prepared, but those that could not be read.
    Done,
    /// Ended because it was stopped.
    Stopped,
}

impl State {
    /// The preparer's work is over: it writes nothing more.
    pub fn ended(self) -> bool {
        matches!(self, Self::Full | Self::Done | Self::Stopped)
    }
}

/// How far the preparer is, for the ring beside the folder tree's title.
#[derive(Clone, Debug, Default)]
pub struct Progress {
    pub state: State,
    pub phase: Phase,
    /// Photos dealt with in this phase, of `total`: every photo under the
    /// roots, known once listing ends.
    pub done: usize,
    pub total: usize,
    /// The folder being worked on (while listing, the root).
    pub folder: Option<PathBuf>,
    /// Photos read for their records and thumbnails made: the work really
    /// done, where `done` also counts photos found prepared already.
    pub read: usize,
    pub made: usize,
    /// Photos whose thumbnail could not be made or kept (a damaged file, a
    /// format the decoder cannot read). They are tried again next time.
    pub failed: usize,
    /// The store's size as counted: `Config::bytes_now` and the growth of
    /// every file written since.
    pub bytes: u64,
}

/// The preparer's thread, working until it is done, full or stopped.
pub struct Preparer {
    note: Held,
    stop: Arc<AtomicBool>,
    progress: Arc<Mutex<Progress>>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Preparer {
    /// Starts preparing on a thread of its own. `notify` is called when
    /// progress changed, at most about ten times a second, and when the work
    /// ends. `folder_written` is called with a photo folder after its
    /// records file was written, and after the first of its thumbnails made
    /// by this preparer was written: once per folder and phase at most.
    pub fn start(
        config: Config,
        shared: Arc<Shared>,
        notify: impl Fn() + Send + 'static,
        folder_written: impl Fn(&Path) + Send + 'static,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let note = Held::default();
        let holding = note.clone();
        let progress = Arc::new(Mutex::new(Progress { bytes: config.bytes_now, ..Progress::default() }));
        let (stopping, reporting) = (stop.clone(), progress.clone());
        let thread = thread::Builder::new()
            .name("photo-preparer".into())
            .spawn(move || {
                in_background();
                let Some(Taken { passed_over, suspects }) = take_note(&config.store, &holding, &stopping) else {
                    lock(&reporting).state = State::Stopped;
                    notify();
                    return;
                };
                let work = Work {
                    passed_over,
                    suspects,
                    note: holding,
                    config,
                    shared,
                    stop: stopping,
                    progress: reporting,
                    notify: Box::new(notify),
                    folder_written: Box::new(folder_written),
                    told: Cell::new(None),
                    untold: Cell::new(false),
                };
                let end = work.run();
                // Let go of the note before the end shows, so that a
                // preparer started then finds it free.
                work.underway(None);
                lock(&work.note).file.take();
                work.update(|progress| {
                    progress.state = end;
                    progress.folder = None;
                });
                work.tell(true);
            })
            .ok();
        if thread.is_none() {
            lock(&progress).state = State::Stopped;
        }
        Self { note, stop, progress, thread }
    }

    /// The progress as it is now.
    pub fn progress(&self) -> Progress {
        lock(&self.progress).clone()
    }

    /// Asks the thread to stop, without waiting for it. It stops before its
    /// next photo (while listing, after the root it is listing); its
    /// progress then says `Stopped`.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// Stops the thread and waits up to `limit` for it to end: for closing
    /// the program, or before the store is emptied.
    pub fn finish(mut self, limit: Duration) {
        self.stop();
        let started = Instant::now();
        if let Some(handle) = self.thread.take() {
            while !handle.is_finished() && started.elapsed() < limit {
                thread::sleep(Duration::from_millis(5));
            }
            if handle.is_finished() {
                let _ = handle.join();
            }
        }
    }
}

impl Drop for Preparer {
    /// Stops the thread without waiting for it: the photo it is on may take
    /// a moment (a large RAW, a slow disk), and the window should not wait.
    /// What it still writes is complete and correct, so a preparer started
    /// at once only finds it done.
    fn drop(&mut self) {
        self.stop();
        // A photo still being decoded now crashed nothing: the program may
        // close before it is done. Stopped, the threads note nothing more.
        let mut note = lock(&self.note);
        note.closed = true;
        note.write();
    }
}

/// A photo folder and its photos, in the order they are prepared.
type Folder = (PathBuf, Vec<PathBuf>);

/// A photo on its way through reading and decoding, with its folder's
/// place in the list.
struct Pending {
    folder: usize,
    photo: PathBuf,
}

/// What became of one photo's thumbnail.
#[derive(Clone, Copy)]
enum Outcome {
    /// Kept, in a file of the store that was `before` bytes and is `after`.
    Made { before: u64, after: u64 },
    Failed,
    /// Nothing to make: the photo is gone, or the store keeps no thumbnail
    /// for its name.
    Nothing,
    /// Not begun: the program is busy, and it comes again after the pause.
    Later,
    /// Not begun: the preparer was stopped.
    Dropped,
}

/// The preparer's thread at work.
struct Work {
    config: Config,
    /// Photos and folders that ended the program before (see `UNDERWAY`),
    /// and photos that may have (see `SUSPECTS`).
    passed_over: HashSet<String>,
    suspects: HashSet<String>,
    /// The note, held open, and what it names.
    note: Held,
    shared: Arc<Shared>,
    stop: Arc<AtomicBool>,
    progress: Arc<Mutex<Progress>>,
    notify: Box<dyn Fn() + Send>,
    folder_written: Box<dyn Fn(&Path) + Send>,
    /// When the program was last told, and whether progress changed since.
    told: Cell<Option<Instant>>,
    untold: Cell<bool>,
}

impl Work {
    /// Does the work and says how it ended.
    fn run(&self) -> State {
        let Some(folders) = self.list() else {
            return State::Stopped;
        };
        let total = folders.iter().map(|(_, photos)| photos.len()).sum();
        self.update(|progress| {
            progress.state = State::Preparing;
            progress.total = total;
        });
        self.tell(true);
        for (folder, photos) in &folders {
            if let Some(end) = self.records(folder, photos) {
                return end;
            }
        }
        self.update(|progress| {
            progress.phase = Phase::Thumbnails;
            progress.done = 0;
        });
        self.tell(true);
        self.thumbnails(&folders).unwrap_or(State::Done)
    }

    /// The photos under the roots, by folder: the roots in their order, and
    /// within each the folders in the order of their first photo as
    /// `discover_images` lists them (the folder tree's rules). A folder under
    /// two roots comes once. `None` when stopped meanwhile.
    fn list(&self) -> Option<Vec<Folder>> {
        let mut folders: Vec<Folder> = Vec::new();
        // Each folder's place in `folders` and the root it was listed under,
        // by where the store keeps it: that compares paths as Windows does.
        let mut places: HashMap<PathBuf, (usize, usize)> = HashMap::new();
        for (root_index, root) in self.config.roots.iter().enumerate() {
            if !self.carry_on() {
                return None;
            }
            self.update(|progress| progress.folder = Some(root.clone()));
            self.tell(false);
            // A root that cannot be listed, on an unplugged drive say, is
            // passed over.
            let Ok(photos) = library::discover_images(root, true) else {
                continue;
            };
            for photo in photos {
                let Some(folder) = photo.parent().map(Path::to_path_buf) else {
                    continue;
                };
                match places.entry(record_store::folder_dir(&self.config.store, &folder)) {
                    Entry::Occupied(place) => {
                        let (index, listed_under) = *place.get();
                        // Under an earlier root it was listed in full already.
                        if listed_under == root_index {
                            folders[index].1.push(photo);
                        }
                    }
                    Entry::Vacant(place) => {
                        place.insert((folders.len(), root_index));
                        folders.push((folder, vec![photo]));
                    }
                }
            }
        }
        Some(folders)
    }

    /// Brings one folder's records file up to date: a photo whose record is
    /// complete and whose stamp still matches is only looked at, the others
    /// are read, and the file is written when that changed what it holds.
    /// `Some` with how the work ended, when it ends here.
    fn records(&self, folder: &Path, photos: &[PathBuf]) -> Option<State> {
        self.update(|progress| progress.folder = Some(folder.to_path_buf()));
        if self.held(folder) {
            self.update(|progress| progress.done += photos.len());
            self.tell(false);
            return None;
        }
        let (store, files) = (&self.config.store, self.config.files);
        let note = note("records", folder);
        if self.passed_over.contains(&note) {
            self.update(|progress| progress.done += photos.len());
            return None;
        }
        let mut kept: HashMap<PathBuf, Stored> =
            record_store::load(store, folder).into_iter().map(|stored| (stored.path.clone(), stored)).collect();
        let jobs = photos
            .iter()
            .map(|path| Job {
                path: path.clone(),
                known: kept.get(path).filter(|stored| complete(stored, files)).map(|stored| stored.stamp),
            })
            .collect();
        let (mut answers, mut finished, mut full) = (Vec::new(), false, false);
        self.underway(Some(&note));
        records::run(
            jobs,
            files,
            // Asked before every photo: the pause and a stop take effect
            // between photos.
            || self.carry_on(),
            |found, last| {
                let read = found.iter().filter(|found| matches!(found.answer, Answer::Read { .. })).count();
                // A full store takes nothing new; photos found prepared
                // already still pass.
                if read > 0 && self.full() {
                    full = true;
                    return false;
                }
                self.update(|progress| {
                    progress.done += found.len();
                    progress.read += read;
                });
                self.tell(false);
                answers.extend(found);
                finished = last;
                true
            },
        );
        self.underway(None);
        let mut changed = false;
        for found in answers {
            if let Answer::Read { details, file } = found.answer {
                changed |= match found.stamp {
                    Some(stamp) => {
                        kept.insert(found.path.clone(), Stored { path: found.path, stamp, details, file });
                        true
                    }
                    // Not read completely: not kept, as the program keeps
                    // none, so that it is read again next time.
                    None => kept.remove(&found.path).is_some(),
                };
            }
        }
        // Asked again: the program may have taken the folder in meanwhile,
        // and then its records are the program's to write.
        if changed && !self.held(folder) {
            let file = record_store::file_of(store, folder);
            let before = size(&file);
            let records = kept.values().map(|stored| Record {
                path: &stored.path,
                stamp: &stored.stamp,
                details: &stored.details,
                file: stored.file.as_ref().map(|(review, keywords)| (review, keywords)),
            });
            if record_store::snapshot(store, folder, records).is_some_and(|snapshot| snapshot.write().is_ok()) {
                self.grew(before, size(&file));
                (self.folder_written)(folder);
            }
        }
        if full {
            Some(State::Full)
        } else if !finished {
            Some(State::Stopped)
        } else {
            None
        }
    }

    /// Makes the thumbnails of the photos that have none for the photo as
    /// it is now: one thread reads them ahead, `threads` decode them, and
    /// this one hands out the photos in order and counts what comes back.
    /// Suspects (see `SUSPECTS`) come last, each alone. `Some` with how the
    /// work ended, when it ends here.
    fn thumbnails(&self, folders: &[Folder]) -> Option<State> {
        let store = self.config.store.as_path();
        let threads = self.config.threads.max(1);
        let mut waiting: VecDeque<Pending> = folders
            .iter()
            .enumerate()
            .flat_map(|(folder, (_, photos))| photos.iter().map(move |photo| Pending { folder, photo: photo.clone() }))
            .collect();
        let mut written = vec![false; folders.len()];
        let mut alone = Vec::new();
        let mut end = None;
        let (to_read, reading) = mpsc::channel::<Pending>();
        let (to_decode, decoding) = mpsc::channel::<Pending>();
        let decoding = Mutex::new(decoding);
        let (to_count, counting) = mpsc::channel::<(Pending, Outcome)>();
        let (shared, stop, held) = (&*self.shared, &*self.stop, &self.note);
        thread::scope(|scope| {
            scope.spawn(move || read_ahead(reading, to_decode, shared, stop));
            for _ in 0..threads {
                let (decoding, to_count) = (&decoding, to_count.clone());
                scope.spawn(move || decode_ahead(decoding, to_count, store, held, shared, stop));
            }
            drop(to_count);
            // Sent on and not counted yet. A few more than are decoded at
            // once, so that the next photo is read while those decode.
            let mut underway = 0;
            let mut take = |(pending, outcome): (Pending, Outcome), waiting: &mut VecDeque<Pending>| {
                if let Outcome::Later = outcome {
                    waiting.push_front(pending);
                } else if !matches!(outcome, Outcome::Dropped) {
                    self.count(&folders[pending.folder].0, outcome, &mut written[pending.folder]);
                }
            };
            loop {
                for done in counting.try_iter() {
                    underway -= 1;
                    take(done, &mut waiting);
                }
                let ending = end.is_some() || self.stop.load(Ordering::Relaxed);
                if ending || self.paused() {
                    if underway == 0 {
                        if ending {
                            break;
                        }
                        // Nothing underway now: it waits as the records do.
                        self.carry_on();
                        continue;
                    }
                } else if underway < threads + 2 {
                    let Some(pending) = waiting.pop_front() else {
                        if underway == 0 {
                            break;
                        }
                        if let Ok(done) = counting.recv() {
                            underway -= 1;
                            take(done, &mut waiting);
                        }
                        continue;
                    };
                    let line = note("thumbnail", &pending.photo);
                    if self.passed_over.contains(&line) || thumb_store::is_current(store, &pending.photo) {
                        self.update(|progress| progress.done += 1);
                        self.tell(false);
                    } else if self.suspects.contains(&line) {
                        alone.push(pending);
                    } else if self.full() {
                        end = Some(State::Full);
                    } else {
                        self.update(|progress| progress.folder = Some(folders[pending.folder].0.clone()));
                        underway += 1;
                        let _ = to_read.send(pending);
                    }
                    continue;
                }
                if let Ok(done) = counting.recv_timeout(PAUSE_STEP) {
                    underway -= 1;
                    take(done, &mut waiting);
                }
            }
            // Ends the reader, and with it the decoders.
            drop(to_read);
        });
        if end.is_some() {
            return end;
        }
        for pending in alone {
            if !self.carry_on() {
                return Some(State::Stopped);
            }
            if self.full() {
                return Some(State::Full);
            }
            let outcome = make(store, &self.note, &self.stop, &pending.photo);
            if matches!(outcome, Outcome::Dropped) {
                return Some(State::Stopped);
            }
            self.count(&folders[pending.folder].0, outcome, &mut written[pending.folder]);
            cleared(store, &note("thumbnail", &pending.photo));
        }
        if self.stop.load(Ordering::Relaxed) { Some(State::Stopped) } else { None }
    }

    /// Counts what became of one photo's thumbnail. The program is told of
    /// the folder's first thumbnail made.
    fn count(&self, folder: &Path, outcome: Outcome, written: &mut bool) {
        if let Outcome::Made { before, after } = outcome {
            self.grew(before, after);
        }
        self.update(|progress| {
            match outcome {
                Outcome::Made { after, .. } if after > 0 => progress.made += 1,
                Outcome::Failed => progress.failed += 1,
                _ => {}
            }
            progress.done += 1;
        });
        if matches!(outcome, Outcome::Made { after, .. } if after > 0) && !std::mem::replace(written, true) {
            (self.folder_written)(folder);
        }
        self.tell(false);
    }

    /// Waits while the program asks it to. Whether to go on: false once
    /// stopped.
    fn carry_on(&self) -> bool {
        if self.paused() {
            let mut before = State::Paused;
            self.update(|progress| before = std::mem::replace(&mut progress.state, State::Paused));
            // A crash while it waits is not its records' doing.
            self.quiet(true);
            while self.paused() {
                self.tell(false);
                thread::sleep(PAUSE_STEP);
            }
            self.quiet(false);
            self.update(|progress| progress.state = before);
            self.tell(false);
        }
        !self.stop.load(Ordering::Relaxed)
    }

    /// Notes the folder whose records are read now (see `UNDERWAY`), or
    /// that none is. Once stopped, the program may be closing: a note
    /// written then could outlive it and blame a folder that crashed nothing.
    fn underway(&self, records: Option<&str>) {
        let mut note = lock(&self.note);
        if records.is_some() && self.stop.load(Ordering::Relaxed) {
            return;
        }
        note.records = records.map(str::to_owned);
        note.write();
    }
    /// While it waits, the folder whose records it reads is not to blame.
    fn quiet(&self, quiet: bool) {
        let mut note = lock(&self.note);
        note.quiet = quiet;
        note.write();
    }

    fn paused(&self) -> bool {
        self.shared.pause.load(Ordering::Relaxed) && !self.stop.load(Ordering::Relaxed)
    }

    /// Whether the program holds the folder's records itself.
    fn held(&self, folder: &Path) -> bool {
        let store = &self.config.store;
        let place = record_store::folder_dir(store, folder);
        lock(&self.shared.skip).iter().any(|held| record_store::folder_dir(store, held) == place)
    }

    /// Whether the store has reached its budget.
    fn full(&self) -> bool {
        lock(&self.progress).bytes >= self.config.budget
    }

    /// Counts a file of the store that was `before` bytes and is `after`.
    fn grew(&self, before: u64, after: u64) {
        self.update(|progress| progress.bytes = progress.bytes.saturating_add(after).saturating_sub(before));
    }

    fn update(&self, change: impl FnOnce(&mut Progress)) {
        change(&mut lock(&self.progress));
        self.untold.set(true);
    }

    /// Tells the program that progress changed: at once with `now`, else
    /// when it was last told at least `TELL_EVERY` ago. What is not told
    /// yet is told at a later call.
    fn tell(&self, now: bool) {
        if self.untold.get() && (now || self.told.get().is_none_or(|told| told.elapsed() >= TELL_EVERY)) {
            self.untold.set(false);
            self.told.set(Some(Instant::now()));
            (self.notify)();
        }
    }
}

/// Whether a kept record holds every part a pass reads, as the program
/// decides it (`App::record_stamp`): with files read, also the file's part,
/// for every format that has a place for it.
fn complete(stored: &Stored, files: bool) -> bool {
    !files || stored.file.is_some() || review_xmp::storage(&stored.path) == Storage::LibraryOnly
}


/// How `UNDERWAY` and `PASSED_OVER` name a photo or folder.
fn note(kind: &str, path: &Path) -> String {
    format!("{kind}\t{}", path.display())
}

/// The note (see `UNDERWAY`) while a preparer holds it open, and what it
/// names: the folder whose records are read, unless the preparer waits, and
/// the photos being decoded.
#[derive(Default)]
struct Note {
    file: Option<fs::File>,
    records: Option<String>,
    quiet: bool,
    decoding: Vec<String>,
    /// The program is closing, or the store is emptied: a decode cut off
    /// now crashed nothing, and nothing more is noted.
    closed: bool,
}
type Held = Arc<Mutex<Note>>;

impl Note {
    /// Writes what it names now into its file.
    fn write(&mut self) {
        let mut text = String::new();
        if !self.closed {
            let records = self.records.as_ref().filter(|_| !self.quiet);
            for line in records.into_iter().chain(&self.decoding) {
                text.push_str(line);
                text.push('\n');
            }
        }
        if let Some(file) = self.file.as_mut() {
            let _ = file.set_len(0).and_then(|()| file.seek(SeekFrom::Start(0))).and_then(|_| file.write_all(text.as_bytes()));
        }
    }
}

/// What earlier preparers left: see `PASSED_OVER` and `SUSPECTS`.
struct Taken {
    passed_over: HashSet<String>,
    suspects: HashSet<String>,
}

/// Takes the note (see `UNDERWAY`) for this preparer: waits while another
/// one holds it, and gives up when stopped or after `NOTE_WAIT`. What the
/// note still names (a crash ended its preparer) is added to what is passed
/// over when it is one photo or folder, and to the suspects when it is
/// several photos decoded at once.
fn take_note(store: &Path, held: &Held, stop: &AtomicBool) -> Option<Taken> {
    let started = Instant::now();
    let mut file = loop {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        match open_note(store) {
            Ok(file) => break file,
            Err(_) if started.elapsed() < NOTE_WAIT => thread::sleep(PAUSE_STEP),
            Err(_) => return None,
        }
    };
    let mut left = String::new();
    let _ = file.read_to_string(&mut left);
    let left: Vec<&str> = left.lines().filter(|line| !line.trim().is_empty()).collect();
    if !left.is_empty() {
        let list = store.join(if left.len() == 1 { PASSED_OVER } else { SUSPECTS });
        let mut lines = fs::read_to_string(&list).unwrap_or_default();
        for line in left {
            lines.push_str(line);
            lines.push('\n');
        }
        let _ = library::atomic_write(&list, lines.as_bytes());
    }
    let _ = file.set_len(0);
    lock(held).file = Some(file);
    let read = |name: &str| fs::read_to_string(store.join(name)).unwrap_or_default().lines().map(str::to_owned).collect();
    Some(Taken { passed_over: read(PASSED_OVER), suspects: read(SUSPECTS) })
}

/// A suspect that was decoded alone without ending the program: taken off
/// the list.
fn cleared(store: &Path, line: &str) {
    let list = store.join(SUSPECTS);
    let Ok(lines) = fs::read_to_string(&list) else {
        return;
    };
    let left: String = lines.lines().filter(|kept| *kept != line).flat_map(|kept| [kept, "\n"]).collect();
    let _ = if left.is_empty() { fs::remove_file(&list) } else { library::atomic_write(&list, left.as_bytes()) };
}

/// The reading thread: reads each photo once, whole and in large pieces, so
/// that the decoder finds it in the system's file cache, and hands it on.
/// While the program is busy, or once stopped, it hands photos on unread,
/// and so it does RAW files: their thumbnail is the preview inside, which
/// is a small part of the file.
fn read_ahead(photos: Receiver<Pending>, decode: Sender<Pending>, shared: &Shared, stop: &AtomicBool) {
    below_normal();
    let mut piece = vec![0; READ_PIECE];
    let go_on = || !shared.pause.load(Ordering::Relaxed) && !stop.load(Ordering::Relaxed);
    for pending in photos {
        if go_on() && !decode::is_raw(&pending.photo) {
            read_whole(&pending.photo, &mut piece, &go_on);
        }
        if decode.send(pending).is_err() {
            return;
        }
    }
}

/// Reads a file to its end and forgets what it read, at a low disk
/// priority, piece by piece while `go_on` says so: the photos the user
/// opens are read first. Not with Windows' hint that a file is read once
/// from start to end: with it, reading ran at 100 instead of 180 MB/s from
/// a hard disk, and the decoders took longer, as if they read the photos
/// from the disk again.
fn read_whole(photo: &Path, piece: &mut [u8], go_on: &dyn Fn() -> bool) {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        FILE_IO_PRIORITY_HINT_INFO, FileIoPriorityHintInfo, IoPriorityHintLow,
        SetFileInformationByHandle,
    };
    let Ok(mut file) = fs::File::open(photo) else {
        return;
    };
    let hint = FILE_IO_PRIORITY_HINT_INFO { PriorityHint: IoPriorityHintLow };
    // SAFETY: the handle is the open file's own, and the information is the
    // structure the class names, with its size.
    let _ = unsafe {
        SetFileInformationByHandle(
            HANDLE(file.as_raw_handle()),
            FileIoPriorityHintInfo,
            std::ptr::from_ref(&hint).cast(),
            std::mem::size_of::<FILE_IO_PRIORITY_HINT_INFO>() as u32,
        )
    };
    while go_on() && matches!(file.read(piece), Ok(read) if read > 0) {}
}

/// A decoding thread: makes the thumbnail of each photo it is handed, unless
/// the program is busy (the photo comes again later) or the preparer was
/// stopped, and says what became of it.
fn decode_ahead(
    photos: &Mutex<Receiver<Pending>>,
    counted: Sender<(Pending, Outcome)>,
    store: &Path,
    held: &Held,
    shared: &Shared,
    stop: &AtomicBool,
) {
    below_normal();
    loop {
        let Ok(pending) = lock(photos).recv() else {
            return;
        };
        let outcome = if stop.load(Ordering::Relaxed) {
            Outcome::Dropped
        } else if shared.pause.load(Ordering::Relaxed) {
            Outcome::Later
        } else {
            make(store, held, stop, &pending.photo)
        };
        if counted.send((pending, outcome)).is_err() {
            return;
        }
    }
}

/// Makes one photo's thumbnail as the loader does, and keeps it. The photo
/// is in the note while it is decoded.
fn make(store: &Path, held: &Held, stop: &AtomicBool, photo: &Path) -> Outcome {
    // Taken before decoding, as the loader does: a photo that changes
    // meanwhile is not kept with its newer stamp.
    let Some(made) = thumb_store::key(photo) else {
        return Outcome::Nothing;
    };
    let line = note("thumbnail", photo);
    {
        let mut note = lock(held);
        if note.closed || stop.load(Ordering::Relaxed) {
            return Outcome::Dropped;
        }
        note.decoding.push(line.clone());
        note.write();
    }
    let decoded = decode::decode(photo, Some(THUMBNAIL_EDGE), false);
    {
        let mut note = lock(held);
        if let Some(place) = note.decoding.iter().position(|named| *named == line) {
            note.decoding.swap_remove(place);
        }
        note.write();
    }
    let Ok(data) = decoded else {
        return Outcome::Failed;
    };
    let file = thumb_store::file_of(store, photo);
    let before = file.as_deref().map_or(0, size);
    if thumb_store::save(store, photo, made, &data).is_err() {
        return Outcome::Failed;
    }
    let after = file.as_deref().map_or(0, size);
    if after > 0 { Outcome::Made { before, after } } else { Outcome::Nothing }
}

/// Lowers the calling thread below normal priority: the window's thread
/// comes first.
fn below_normal() {
    use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
    // SAFETY: it changes only the calling thread's own priority, through a
    // pseudo handle that needs no closing.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
}

/// Opens the note so that nothing else can open it while it is open.
fn open_note(store: &Path) -> io::Result<fs::File> {
    fs::create_dir_all(store)?;
    fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).share_mode(0).open(store.join(UNDERWAY))
}

/// A file's size; 0 when there is none.
fn size(file: &Path) -> u64 {
    fs::metadata(file).map_or(0, |data| data.len())
}

/// A lock that holds also after a thread panicked with it: progress and the
/// skip list stay readable.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Puts the calling thread in Windows' background mode: the smallest share
/// of the processor, and of the disk too, so that the photos the user opens
/// are read first. A thread that cannot be lowered works all the same.
fn in_background() {
    use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN};
    // SAFETY: it changes only the calling thread's own priority, through a
    // pseudo handle that needs no closing.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::records::Stamp;
    use std::sync::atomic::AtomicUsize;

    /// A fresh folder for one test, named as the program names it: in full
    /// and in the case it has on disk.
    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("photo-viewer-prepare-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        library::absolute_path(&folder).unwrap()
    }
    /// A small photo. Its size sets its dimensions: a photo written again
    /// with another size has another stamp (file times are too coarse to
    /// tell two writes in a row apart).
    fn photo(path: &Path, size: u32) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        image::RgbImage::from_fn(size, size * 2 / 3, |x, y| image::Rgb([(x * 5) as u8, (y * 7) as u8, 120]))
            .save(path)
            .unwrap();
    }
    /// Everything in a folder and the folders inside it, in bytes.
    fn size_of(folder: &Path) -> u64 {
        fs::read_dir(folder).map_or(0, |entries| {
            entries
                .flatten()
                .map(|entry| {
                    let path = entry.path();
                    if path.is_dir() { size_of(&path) } else { size(&path) }
                })
                .sum()
        })
    }

    /// A preparer under test, with what it told.
    struct Run {
        preparer: Preparer,
        told: Arc<AtomicUsize>,
        written: Arc<Mutex<Vec<PathBuf>>>,
    }
    impl Run {
        fn written(&self) -> Vec<PathBuf> {
            self.written.lock().unwrap().clone()
        }
        /// Waits until the progress is as `wanted` says; fails after 30 s.
        fn wait(&self, wanted: impl Fn(&Progress) -> bool) -> Progress {
            wait(&self.preparer.progress, wanted)
        }
        fn end(&self) -> Progress {
            self.wait(|progress| progress.state.ended())
        }
    }
    fn wait(progress: &Mutex<Progress>, wanted: impl Fn(&Progress) -> bool) -> Progress {
        let started = Instant::now();
        loop {
            let now = lock(progress).clone();
            if wanted(&now) {
                return now;
            }
            assert!(started.elapsed() < Duration::from_secs(30), "still {now:?}");
            thread::sleep(Duration::from_millis(5));
        }
    }
    /// Without the files' ratings and keywords.
    fn config(store: &Path, roots: &[&Path], bytes_now: u64, budget: u64) -> Config {
        Config {
            store: store.to_path_buf(),
            roots: roots.iter().map(|root| root.to_path_buf()).collect(),
            files: false,
            bytes_now,
            budget,
            threads: 3,
        }
    }
    fn start(store: &Path, roots: &[&Path], shared: &Arc<Shared>, bytes_now: u64, budget: u64) -> Run {
        start_with(config(store, roots, bytes_now, budget), shared, |_| {})
    }
    /// With `hook` called with the number of each `folder_written` call, from
    /// 0, on the preparer's thread.
    fn start_with(config: Config, shared: &Arc<Shared>, hook: impl Fn(usize) + Send + 'static) -> Run {
        let (told, written) = (Arc::new(AtomicUsize::new(0)), Arc::new(Mutex::new(Vec::new())));
        let (telling, writing) = (told.clone(), written.clone());
        let preparer = Preparer::start(
            config,
            shared.clone(),
            move || {
                telling.fetch_add(1, Ordering::Relaxed);
            },
            move |folder| {
                let mut written = writing.lock().unwrap();
                written.push(folder.to_path_buf());
                hook(written.len() - 1);
            },
        );
        Run { preparer, told, written }
    }

    #[test]
    fn a_tree_is_prepared_and_a_second_preparer_finds_it_done() {
        let root = folder("tree");
        let (store, photos, more) = (root.join("store"), root.join("photos"), root.join("more"));
        let (sub, deeper) = (photos.join("sub"), photos.join("sub").join("deeper"));
        let all = [
            photos.join("a.jpg"),
            photos.join("b.png"),
            sub.join("c.jpg"),
            deeper.join("d.jpg"),
            deeper.join("e.jpg"),
            more.join("f.jpg"),
        ];
        for (index, path) in all.iter().enumerate() {
            photo(path, 24 + 4 * index as u32);
        }
        let shared = Arc::new(Shared::default());
        // `sub` is a root of its own as well, inside `photos`: its photos
        // are prepared once.
        let roots = [photos.as_path(), sub.as_path(), more.as_path()];
        let first = start(&store, &roots, &shared, 0, u64::MAX);
        let end = first.end();
        assert_eq!(end.state, State::Done);
        assert_eq!((end.phase, end.done, end.total, end.read, end.made, end.failed), (Phase::Thumbnails, 6, 6, 6, 6, 0));
        assert!(end.folder.is_none());
        assert!(first.told.load(Ordering::Relaxed) > 0, "the program was told");
        // The roots in order, the folders in the order of their first photo:
        // each once for its records, then once for its thumbnails.
        let order = [&photos, &sub, &deeper, &more];
        let mut in_order: Vec<PathBuf> = order.iter().map(|folder| folder.to_path_buf()).collect();
        let written = first.written();
        assert_eq!(written[..4], in_order[..], "the records in order");
        // The thumbnails are made several at once: as they come.
        let mut thumbnails = written[4..].to_vec();
        thumbnails.sort();
        in_order.sort();
        assert_eq!(thumbnails, in_order, "each folder once for its thumbnails");
        for folder in order {
            let records = record_store::load(&store, folder);
            assert_eq!(records.len(), all.iter().filter(|photo| photo.parent() == Some(folder.as_path())).count());
            assert!(records.iter().all(|record| Some(record.stamp) == Stamp::of(&record.path) && record.file.is_none()));
            assert!(records.iter().all(|record| !record.details.is_empty()), "the details as read");
        }
        assert!(all.iter().all(|photo| thumb_store::is_current(&store, photo)));
        assert!(
            all.iter().all(|photo| thumb_store::file_of(&store, photo).is_some_and(|file| file.is_file())),
            "each thumbnail is where its size is counted"
        );
        assert_eq!(end.bytes, size_of(&store), "every byte written is counted");

        let second = start(&store, &roots, &shared, end.bytes, u64::MAX);
        let again = second.end();
        assert_eq!((again.state, again.done, again.total, again.read, again.made), (State::Done, 6, 6, 0, 0));
        assert_eq!(again.bytes, end.bytes);
        assert!(second.written().is_empty(), "nothing written");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_changed_photo_is_read_and_its_thumbnail_made_again() {
        let root = folder("changed");
        let (store, photos) = (root.join("store"), root.join("photos"));
        let (a, b) = (photos.join("a.jpg"), photos.join("b.jpg"));
        photo(&a, 24);
        photo(&b, 30);
        let shared = Arc::new(Shared::default());
        let first = start(&store, &[&photos], &shared, 0, u64::MAX).end();
        assert_eq!((first.read, first.made), (2, 2));

        photo(&a, 48);
        let run = start(&store, &[&photos], &shared, first.bytes, u64::MAX);
        let again = run.end();
        assert_eq!((again.state, again.read, again.made), (State::Done, 1, 1));
        assert_eq!(run.written(), [photos.clone(), photos.clone()]);
        let records = record_store::load(&store, &photos);
        assert_eq!(records.len(), 2, "the unchanged record is kept");
        assert_eq!(records.iter().find(|record| record.path == a).map(|record| record.stamp), Stamp::of(&a));
        assert!(thumb_store::is_current(&store, &a));
        assert_eq!(again.bytes, size_of(&store), "a file written again counts its growth");
        let _ = fs::remove_dir_all(root);
    }

    /// A record is complete as the program decides it: with the files read,
    /// it needs the file's part where the format has one.
    #[test]
    fn records_read_with_the_files_hold_their_part_and_count_as_complete() {
        let root = folder("files");
        let (store, photos) = (root.join("store"), root.join("photos"));
        let (jpeg, bitmap) = (photos.join("a.jpg"), photos.join("b.bmp"));
        photo(&jpeg, 24);
        photo(&bitmap, 30);
        let shared = Arc::new(Shared::default());
        let run = |files: bool| {
            let run = start_with(Config { files, ..config(&store, &[&photos], 0, u64::MAX) }, &shared, |_| {});
            let end = run.end();
            assert_eq!(end.state, State::Done);
            let part = record_store::load(&store, &photos)
                .into_iter()
                .find(|record| record.path == jpeg)
                .is_some_and(|record| record.file.is_some());
            (end.read, run.written().len(), part)
        };
        assert_eq!(run(false), (2, 2, false), "details only");
        assert_eq!(run(true), (1, 1, true), "the JPEG again for its file's part; a bitmap has none");
        assert_eq!(run(true), (0, 0, true), "complete");
        assert_eq!(run(false), (0, 0, true), "more than is needed is complete too, and kept");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_folder_the_program_holds_gets_thumbnails_but_no_records() {
        let root = folder("held");
        let (store, photos) = (root.join("store"), root.join("photos"));
        let held = photos.join("held");
        let (a, b) = (photos.join("a.jpg"), held.join("b.jpg"));
        photo(&a, 24);
        photo(&b, 30);
        let shared = Arc::new(Shared::default());
        // Named in another case: the store does not tell them apart.
        shared.skip.lock().unwrap().insert(PathBuf::from(held.to_string_lossy().to_uppercase()));
        let end = start(&store, &[&photos], &shared, 0, u64::MAX).end();
        assert_eq!((end.state, end.done, end.read, end.made), (State::Done, 2, 1, 2));
        assert!(!record_store::file_of(&store, &held).exists(), "the program writes its records");
        assert_eq!(record_store::load(&store, &photos).len(), 1);
        assert!(thumb_store::is_current(&store, &b));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn pausing_holds_the_work_back_and_resuming_finishes_it() {
        let root = folder("pause");
        let (store, photos) = (root.join("store"), root.join("photos"));
        let all = [photos.join("a.jpg"), photos.join("sub").join("b.jpg")];
        all.iter().for_each(|path| photo(path, 24));
        let shared = Arc::new(Shared::default());
        shared.pause.store(true, Ordering::Relaxed);
        let run = start(&store, &[&photos], &shared, 0, u64::MAX);
        run.wait(|progress| progress.state == State::Paused);
        thread::sleep(Duration::from_millis(150));
        let held = run.preparer.progress();
        assert_eq!((held.state, held.read, held.made), (State::Paused, 0, 0));
        assert_eq!(size_of(&store), 0, "nothing written but its empty note");

        shared.pause.store(false, Ordering::Relaxed);
        let end = run.end();
        assert_eq!((end.state, end.read, end.made), (State::Done, 2, 2));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_full_store_ends_the_work_unless_nothing_is_left_to_write() {
        let root = folder("full");
        let (store, photos) = (root.join("store"), root.join("photos"));
        for name in ["a", "b", "c"] {
            photo(&photos.join(name).join("photo.jpg"), 24);
        }
        let shared = Arc::new(Shared::default());
        // Room for one records file: the next folder that has something to
        // write finds the store full.
        let end = start(&store, &[&photos], &shared, 0, 1).end();
        assert_eq!((end.state, end.phase, end.read, end.made), (State::Full, Phase::Records, 1, 0));
        assert_eq!(end.bytes, size_of(&store));
        assert!(end.bytes > 1, "one file past the budget at most");

        // Prepared in full, then started again in a store at its budget:
        // nothing is left to write, so the work is done.
        let done = start(&store, &[&photos], &shared, end.bytes, u64::MAX).end();
        assert_eq!(done.state, State::Done);
        let again = start(&store, &[&photos], &shared, done.bytes, done.bytes).end();
        assert_eq!((again.state, again.read, again.made), (State::Done, 0, 0));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_stopped_preparer_ends_before_its_next_photo() {
        let root = folder("stop");
        let (store, photos) = (root.join("store"), root.join("photos"));
        let all: Vec<PathBuf> = (0..4).map(|index| photos.join(format!("{index}.jpg"))).collect();
        all.iter().for_each(|path| photo(path, 24));
        let shared = Arc::new(Shared::default());
        // The program gets busy right after the first thumbnail is written
        // (the second write after the folder's records). With one decoder,
        // the photo it may have begun meanwhile is finished; no other is.
        let pausing = shared.clone();
        let one = Config { threads: 1, ..config(&store, &[&photos], 0, u64::MAX) };
        let run = start_with(one, &shared, move |call| {
            if call == 1 {
                pausing.pause.store(true, Ordering::Relaxed);
            }
        });
        let paused = run.wait(|progress| progress.state == State::Paused);
        assert_eq!(paused.phase, Phase::Thumbnails);
        assert!((1..=2).contains(&paused.made), "it waits before the next photo: {paused:?}");
        thread::sleep(Duration::from_millis(150));
        assert_eq!(run.preparer.progress().made, paused.made, "nothing begun while it waits");
        // Dropped: it ends without writing more, even while it waits.
        let progress = run.preparer.progress.clone();
        drop(run.preparer);
        let stopped = wait(&progress, |progress| progress.state.ended());
        assert_eq!((stopped.state, stopped.made), (State::Stopped, paused.made));
        assert_eq!(all.iter().filter(|photo| thumb_store::is_current(&store, photo)).count(), paused.made);

        // Finishing stops it too, and waits for the thread.
        let run = start(&store, &[&photos], &shared, 0, u64::MAX);
        run.wait(|progress| progress.state == State::Paused);
        let progress = run.preparer.progress.clone();
        run.preparer.finish(Duration::from_secs(10));
        assert_eq!(lock(&progress).state, State::Stopped);
        let _ = fs::remove_dir_all(root);
    }

    /// A photo whose decoding ended the program (a crash in a decoder's C
    /// code) is passed over from then on, and so is a folder whose records
    /// were being read; the rest is prepared.
    #[test]
    fn what_was_underway_when_the_program_ended_is_passed_over_from_then_on() {
        let root = folder("crash");
        let (store, photos, other) = (root.join("store"), root.join("photos"), root.join("other"));
        let (bad, good, elsewhere) = (photos.join("a.jpg"), photos.join("b.jpg"), other.join("c.jpg"));
        [&bad, &good, &elsewhere].iter().for_each(|path| photo(path, 24));
        let shared = Arc::new(Shared::default());
        fs::create_dir_all(&store).unwrap();
        fs::write(store.join(UNDERWAY), note("thumbnail", &bad)).unwrap();
        let end = start(&store, &[&photos], &shared, 0, u64::MAX).end();
        assert_eq!((end.state, end.made), (State::Done, 1));
        assert!(!thumb_store::is_current(&store, &bad) && thumb_store::is_current(&store, &good));
        assert_eq!(fs::read_to_string(store.join(UNDERWAY)).unwrap(), "", "taken into the list");
        assert!(record_store::load(&store, &photos).iter().any(|record| record.path == bad), "its record is read");
        let again = start(&store, &[&photos], &shared, end.bytes, u64::MAX).end();
        assert_eq!((again.made, again.failed), (0, 0), "still passed over, and not as a failure");

        fs::write(store.join(UNDERWAY), note("records", &other)).unwrap();
        let end = start(&store, &[&other], &shared, 0, u64::MAX).end();
        assert_eq!((end.state, end.read, end.made), (State::Done, 0, 1), "no records, the thumbnail all the same");
        assert!(!record_store::file_of(&store, &other).exists());
        let _ = fs::remove_dir_all(root);
    }

    /// Several photos named at once (decoded together when the program
    /// ended) are suspects: each is made alone after the others, and taken
    /// off the list once that went well. None is passed over.
    #[test]
    fn photos_decoded_together_at_a_crash_are_tried_again_alone() {
        let root = folder("suspects");
        let (store, photos) = (root.join("store"), root.join("photos"));
        let all: Vec<PathBuf> = (0..4).map(|index| photos.join(format!("{index}.jpg"))).collect();
        all.iter().for_each(|path| photo(path, 24));
        let shared = Arc::new(Shared::default());
        fs::create_dir_all(&store).unwrap();
        let named = format!("{}\n{}\n", note("thumbnail", &all[1]), note("thumbnail", &all[2]));
        fs::write(store.join(UNDERWAY), named).unwrap();
        let end = start(&store, &[&photos], &shared, 0, u64::MAX).end();
        assert_eq!((end.state, end.done, end.made, end.failed), (State::Done, 4, 4, 0));
        assert!(all.iter().all(|photo| thumb_store::is_current(&store, photo)));
        assert!(!store.join(SUSPECTS).exists(), "both cleared");
        assert!(!store.join(PASSED_OVER).exists(), "none passed over");
        let _ = fs::remove_dir_all(root);
    }

    /// While another preparer holds the note (one in a second window of the
    /// program, or one dropped and still on its last photo), a new one
    /// waits, and does the work once the note is free.
    #[test]
    fn a_preparer_waits_while_another_holds_the_note() {
        let root = folder("held-note");
        let (store, photos) = (root.join("store"), root.join("photos"));
        photo(&photos.join("a.jpg"), 24);
        let shared = Arc::new(Shared::default());
        let other = open_note(&store).unwrap();
        let run = start(&store, &[&photos], &shared, 0, u64::MAX);
        thread::sleep(Duration::from_millis(300));
        let waiting = run.preparer.progress();
        assert_eq!((waiting.state, waiting.read, waiting.made), (State::Listing, 0, 0));
        drop(other);
        let end = run.end();
        assert_eq!((end.state, end.read, end.made), (State::Done, 1, 1));
        // Stopped while it waits, it ends without the work.
        let other = open_note(&store).unwrap();
        let run = start(&store, &[&photos], &shared, 0, u64::MAX);
        let progress = run.preparer.progress.clone();
        run.preparer.finish(Duration::from_secs(10));
        assert_eq!(lock(&progress).state, State::Stopped);
        drop(other);
        let _ = fs::remove_dir_all(root);
    }

    /// A real folder (`PHOTO_VIEWER_PREPARE_ROOT`) prepared into a store of
    /// its own, as the program would, and then again: how long it takes and
    /// what it keeps. The photos are only read.
    #[test]
    #[ignore = "reads a folder of real photos"]
    fn a_real_folder_is_prepared() {
        let Some(root) = std::env::var_os("PHOTO_VIEWER_PREPARE_ROOT").map(PathBuf::from) else {
            return;
        };
        let home = folder("real");
        let store = home.join("store");
        let shared = Arc::new(Shared::default());
        let mut bytes = 0;
        for pass in ["first", "second"] {
            let started = Instant::now();
            let config = Config { files: true, threads: decoders(), ..config(&store, &[&root], bytes, u64::MAX) };
            let run = start_with(config, &shared, |_| {});
            let mut details = None;
            let end = loop {
                let now = run.preparer.progress();
                if details.is_none() && now.phase == Phase::Thumbnails {
                    details = Some(started.elapsed());
                }
                if now.state.ended() {
                    break now;
                }
                thread::sleep(Duration::from_millis(50));
            };
            eprintln!("{pass}: the details took {:.1} s", details.unwrap_or_default().as_secs_f64());
            bytes = end.bytes;
            eprintln!(
                "{pass}: {:?} {}/{} photos, {} read, {} made, {} failed, {:.1} MB counted ({:.1} MB on disk) in {:.1} s",
                end.state,
                end.done,
                end.total,
                end.read,
                end.made,
                end.failed,
                end.bytes as f64 / 1e6,
                size_of(&store) as f64 / 1e6,
                started.elapsed().as_secs_f64()
            );
        }
        let _ = fs::remove_dir_all(home);
    }

    /// Where the time goes, on real photos (`PHOTO_VIEWER_SPEED_DIR`, a
    /// folder of large JPEGs the system has not read lately), each variant
    /// on 40 photos of its own: reading at normal priority, in background
    /// mode and with a low priority hint; decoding read photos on one
    /// thread and on several; and reading and decoding as the preparer does
    /// it now. The photos are only read.
    #[test]
    #[ignore = "reads a folder of real photos"]
    fn where_the_time_goes() {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::Storage::FileSystem::{
            FILE_IO_PRIORITY_HINT_INFO, FileIoPriorityHintInfo, IoPriorityHintLow, SetFileInformationByHandle,
        };
        use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN, THREAD_MODE_BACKGROUND_END};
        let Some(dir) = std::env::var_os("PHOTO_VIEWER_SPEED_DIR").map(PathBuf::from) else {
            return;
        };
        let mut photos: Vec<PathBuf> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("jpg")))
            .collect();
        photos.sort();
        // Which five sets of 40: a second run takes others, not read yet.
        let base: usize = std::env::var("PHOTO_VIEWER_SPEED_SET").ok().and_then(|value| value.parse().ok()).unwrap_or(0);
        let set = |index: usize| photos[(base + index) * 60..(base + index) * 60 + 40].to_vec();
        let report = |what: &str, paths: &[PathBuf], took: Duration| {
            let mb = paths.iter().map(|path| size(path)).sum::<u64>() as f64 / 1e6;
            let seconds = took.as_secs_f64();
            eprintln!(
                "{what:<44} {:>3} photos {:>6.0} MB {:>6.2} s {:>6.1} MB/s {:>6.1} photos/s {:>6.1} ms/photo",
                paths.len(),
                mb,
                seconds,
                mb / seconds,
                paths.len() as f64 / seconds,
                seconds * 1000. / paths.len() as f64
            );
        };
        let timed = |paths: &[PathBuf], each: &dyn Fn(&Path)| {
            let started = Instant::now();
            paths.iter().for_each(|path| each(path));
            started.elapsed()
        };
        let read = |path: &Path| {
            std::hint::black_box(fs::read(path).unwrap());
        };
        let thumbnail = |path: &Path| {
            std::hint::black_box(decode::decode(path, Some(THUMBNAIL_EDGE), false).unwrap());
        };
        let background = |on: bool| {
            let mode = if on { THREAD_MODE_BACKGROUND_BEGIN } else { THREAD_MODE_BACKGROUND_END };
            let _ = unsafe { SetThreadPriority(GetCurrentThread(), mode) };
        };

        let normal = set(0);
        report("read, normal priority", &normal, timed(&normal, &read));
        let quiet = set(1);
        background(true);
        report("read, background mode", &quiet, timed(&quiet, &read));
        background(false);
        let low = set(2);
        let took = timed(&low, &|path| {
            let mut file = fs::File::open(path).unwrap();
            let hint = FILE_IO_PRIORITY_HINT_INFO { PriorityHint: IoPriorityHintLow };
            let hinted = unsafe {
                SetFileInformationByHandle(
                    HANDLE(file.as_raw_handle()),
                    FileIoPriorityHintInfo,
                    std::ptr::from_ref(&hint).cast(),
                    std::mem::size_of::<FILE_IO_PRIORITY_HINT_INFO>() as u32,
                )
            };
            if let Err(error) = hinted {
                eprintln!("no hint: {error}");
            }
            let mut bytes = Vec::with_capacity(size(path) as usize);
            file.read_to_end(&mut bytes).unwrap();
            std::hint::black_box(bytes);
        });
        report("read, low priority hint", &low, took);

        // Read now: decoding alone.
        report("decode read photos, 1 thread", &normal, timed(&normal, &thumbnail));
        let both: Vec<PathBuf> = normal.iter().chain(&low).cloned().collect();
        for threads in [4, 8, 16] {
            let next = AtomicUsize::new(0);
            let started = Instant::now();
            thread::scope(|scope| {
                for _ in 0..threads {
                    scope.spawn(|| {
                        while let Some(path) = both.get(next.fetch_add(1, Ordering::Relaxed)) {
                            thumbnail(path);
                        }
                    });
                }
            });
            report(&format!("decode read photos, {threads} threads"), &both, started.elapsed());
        }

        // As the preparer does it now, and the same at normal priority.
        let now = set(3);
        background(true);
        report("read and decode, background mode (now)", &now, timed(&now, &thumbnail));
        background(false);
        let plain = set(4);
        report("read and decode, normal priority", &plain, timed(&plain, &thumbnail));
    }

    /// The same for the details (`records::run`, the files' part included):
    /// 80 photos each at normal priority, in background mode, and split
    /// over 4 and 8 threads.
    #[test]
    #[ignore = "reads a folder of real photos"]
    fn where_the_details_time_goes() {
        use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN, THREAD_MODE_BACKGROUND_END};
        let Some(dir) = std::env::var_os("PHOTO_VIEWER_SPEED_DIR").map(PathBuf::from) else {
            return;
        };
        let mut photos: Vec<PathBuf> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("jpg")))
            .collect();
        photos.sort();
        let set = |index: usize| photos[index * 100..index * 100 + 80].to_vec();
        let details = |paths: Vec<PathBuf>| {
            let jobs = paths.into_iter().map(|path| Job { path, known: None }).collect();
            records::run(jobs, true, || true, |found, _| {
                std::hint::black_box(found);
                true
            });
        };
        let report = |what: &str, count: usize, took: Duration| {
            let seconds = took.as_secs_f64();
            eprintln!("{what:<36} {count:>3} photos {seconds:>6.2} s {:>6.1} photos/s {:>6.1} ms/photo", count as f64 / seconds, seconds * 1000. / count as f64);
        };
        let started = Instant::now();
        details(set(0));
        report("details, normal priority", 80, started.elapsed());
        let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) };
        let started = Instant::now();
        details(set(1));
        report("details, background mode", 80, started.elapsed());
        let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_END) };
        for (index, threads) in [(2, 4), (3, 8)] {
            let paths = set(index);
            let started = Instant::now();
            thread::scope(|scope| {
                for part in paths.chunks(paths.len().div_ceil(threads)) {
                    scope.spawn(|| details(part.to_vec()));
                }
            });
            report(&format!("details, {threads} threads"), 80, started.elapsed());
        }
    }

    /// How much reading ahead slows the program's own loading from the same
    /// disk (`PHOTO_VIEWER_SPEED_DIR`, at least 900 photos the system has not
    /// read whole lately): 25 thumbnails made the program's way (Windows'
    /// decoder reading the file, normal priority) alone, beside a reader with
    /// the low priority hint, and beside a reader in background mode (with
    /// normal memory priority, so that what it reads stays in the cache).
    #[test]
    #[ignore = "reads a folder of real photos"]
    fn reading_ahead_beside_the_program() {
        use std::sync::atomic::AtomicU64;
        use windows::Win32::System::Threading::{
            GetCurrentThread, MEMORY_PRIORITY_INFORMATION, MEMORY_PRIORITY_NORMAL, SetThreadInformation, SetThreadPriority,
            THREAD_MODE_BACKGROUND_BEGIN, ThreadMemoryPriority,
        };
        let Some(dir) = std::env::var_os("PHOTO_VIEWER_SPEED_DIR").map(PathBuf::from) else {
            return;
        };
        let mut photos: Vec<PathBuf> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("jpg")))
            .collect();
        photos.sort();
        let program = |paths: &[PathBuf]| {
            let started = Instant::now();
            for path in paths {
                std::hint::black_box(decode::decode(path, Some(THUMBNAIL_EDGE), false).unwrap());
            }
            started.elapsed().as_secs_f64() * 1000. / paths.len() as f64
        };
        let beside = |reader: &[PathBuf], background: bool, own: &[PathBuf]| {
            let (done, bytes) = (AtomicBool::new(false), AtomicU64::new(0));
            thread::scope(|scope| {
                let reading = scope.spawn(|| {
                    if background {
                        let normal = MEMORY_PRIORITY_INFORMATION { MemoryPriority: MEMORY_PRIORITY_NORMAL };
                        unsafe {
                            let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
                            let _ = SetThreadInformation(
                                GetCurrentThread(),
                                ThreadMemoryPriority,
                                std::ptr::from_ref(&normal).cast(),
                                std::mem::size_of::<MEMORY_PRIORITY_INFORMATION>() as u32,
                            );
                        }
                    } else {
                        below_normal();
                    }
                    let mut piece = vec![0; READ_PIECE];
                    let started = Instant::now();
                    for path in reader {
                        if done.load(Ordering::Relaxed) {
                            break;
                        }
                        if background {
                            let mut file = fs::File::open(path).unwrap();
                            while !done.load(Ordering::Relaxed) && matches!(file.read(&mut piece), Ok(read) if read > 0) {}
                        } else {
                            read_whole(path, &mut piece, &|| !done.load(Ordering::Relaxed));
                        }
                        bytes.fetch_add(size(path), Ordering::Relaxed);
                    }
                    bytes.load(Ordering::Relaxed) as f64 / 1e6 / started.elapsed().as_secs_f64()
                });
                thread::sleep(Duration::from_millis(300));
                let own = program(own);
                done.store(true, Ordering::Relaxed);
                (own, reading.join().unwrap())
            })
        };
        eprintln!("the program's thumbnails alone:              {:6.1} ms/photo", program(&photos[400..425]));
        let (own, reader) = beside(&photos[500..700], false, &photos[425..450]);
        eprintln!("beside a reader with the low hint:           {own:6.1} ms/photo; the reader {reader:5.1} MB/s");
        let (own, reader) = beside(&photos[700..900], true, &photos[450..475]);
        eprintln!("beside a reader in background mode:          {own:6.1} ms/photo; the reader {reader:5.1} MB/s");
    }

    #[test]
    fn a_photo_that_cannot_be_decoded_is_counted_and_the_work_goes_on() {
        let root = folder("damaged");
        let (store, photos) = (root.join("store"), root.join("photos"));
        let (bad, good) = (photos.join("a.jpg"), photos.join("b.jpg"));
        fs::create_dir_all(&photos).unwrap();
        fs::write(&bad, b"not a photo at all").unwrap();
        photo(&good, 24);
        let shared = Arc::new(Shared::default());
        let end = start(&store, &[&photos], &shared, 0, u64::MAX).end();
        assert_eq!((end.state, end.done, end.made, end.failed), (State::Done, 2, 1, 1));
        assert!(thumb_store::is_current(&store, &good) && !thumb_store::is_current(&store, &bad));
        assert!(record_store::load(&store, &photos).iter().any(|record| record.path == good));
        // Tried again next time, as the program would.
        let again = start(&store, &[&photos], &shared, end.bytes, u64::MAX).end();
        assert_eq!((again.state, again.made, again.failed), (State::Done, 0, 1));
        let _ = fs::remove_dir_all(root);
    }
}
