//! The app's side of the store's upkeep: one thread that counts the store,
//! keeps it under its limit, deletes what a folder removed from the tree
//! had, and empties it, so that none of this walks the disk on the window's
//! thread; and the background preparer of the tree's folders, started,
//! paused and stopped as the app goes. Both run only for the real app: not
//! in tests, captures or measurements, which must neither change nor wait
//! on the user's tree.

use super::*;
use crate::library;
use crate::prepare::{self, Phase, Preparer, State};
use crate::store_keeper;
use std::fs;

/// Work for the upkeep thread, done in the order sent.
enum Chore {
    /// Brings the store under its limit and counts what is left.
    Trim { roots: Vec<String>, open: HashSet<PathBuf> },
    Count,
    /// A folder left the tree: what was kept for it goes, except what
    /// another folder still in the tree covers and what is on screen.
    Remove { root: PathBuf, roots: Vec<String>, open: HashSet<PathBuf> },
    /// Deletes everything; the folders on screen are then marked as used
    /// again, as what the program writes for them comes back at once.
    Empty { open: HashSet<PathBuf> },
}
/// What the upkeep thread did.
enum Finished {
    /// The store's size, and whether the preparer may add to it.
    Counted { bytes: u64, room: bool },
    Removed,
    Emptied { freed: u64 },
}

/// How often the store is brought under its limit while the app runs, and
/// how long after the start the first time: the start's own reading of the
/// disk goes first. The preparer starts with that first count.
const TRIM_EVERY: Duration = Duration::from_secs(600);
pub(super) const FIRST_TRIM: Duration = Duration::from_secs(15);
/// How often the app looks again whether the preparer may go on, while it
/// waits and nothing else draws a frame.
const PAUSE_LOOK: Duration = Duration::from_millis(500);
/// The share of the preparer's ring the details take: on a hard disk
/// they are read about six times as fast as the thumbnails are made.
const DETAILS_SHARE: f32 = 0.15;
/// How long the preparer keeps waiting after the app was last busy:
/// flipping through photos loads one after another, with short breaks.
const QUIET_AFTER: Duration = Duration::from_millis(1500);
/// How often the line under the tree is redrawn while the preparer works.
const PROGRESS_EVERY: Duration = Duration::from_millis(250);

pub(super) struct Upkeep {
    chores: Sender<Chore>,
    finished: Receiver<Finished>,
    next_trim: Instant,
    /// The first trim was sent: the preparer has had its start.
    trimmed_once: bool,
    /// The preparer is to be started (again) at the next count.
    prepare_after_count: bool,
    /// The preparer was stopped by "Empty": it starts again with the app.
    prepare_off: bool,
    /// The last count found no room for preparing: a running preparer was
    /// stopped.
    full: bool,
}
impl Upkeep {
    fn start(store: PathBuf, first: Duration, ctx: egui::Context) -> Self {
        let (chores, work) = mpsc::channel::<Chore>();
        let (done, finished) = mpsc::channel();
        let _ = thread::Builder::new().name("photo-store-upkeep".into()).spawn(move || {
            for chore in work {
                let result = match chore {
                    Chore::Trim { roots, open } => {
                        let in_tree = |folder: &Path| crate::persistence::in_roots(&roots, folder);
                        let trimmed = store_keeper::trim(&store, store_keeper::LIMIT, &in_tree, &open);
                        crate::tiles::forget_old(&crate::tiles::cache_dir());
                        Finished::Counted { bytes: trimmed.bytes, room: !trimmed.full && trimmed.bytes < store_keeper::PREPARE_UP_TO }
                    }
                    Chore::Count => {
                        let bytes = store_keeper::usage(&store).bytes;
                        Finished::Counted { bytes, room: bytes < store_keeper::PREPARE_UP_TO }
                    }
                    Chore::Remove { root, roots, open } => {
                        let open: HashSet<String> = open.iter().map(|folder| record_store::key(folder)).collect();
                        let keep = |folder: &Path| {
                            crate::persistence::in_roots(&roots, folder) || open.contains(&record_store::key(folder))
                        };
                        store_keeper::remove_folders(&store, &root, &keep);
                        Finished::Removed
                    }
                    Chore::Empty { open } => {
                        // What crashed the program, or may have, stays known.
                        let lists = prepare::KEPT_LISTS.map(|name| {
                            let list = store.join(name);
                            let kept = fs::read(&list).ok();
                            (list, kept)
                        });
                        let mut freed = store_keeper::empty(&store);
                        for (list, kept) in lists {
                            if let Some(kept) = kept.filter(|_| !list.exists()) {
                                if library::atomic_write(&list, &kept).is_ok() {
                                    freed = freed.saturating_sub(kept.len() as u64);
                                }
                            }
                        }
                        for folder in &open {
                            let _ = store_keeper::mark_used(&store, folder);
                        }
                        Finished::Emptied { freed }
                    }
                };
                if done.send(result).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
        Self {
            chores,
            finished,
            next_trim: Instant::now() + first,
            trimmed_once: false,
            prepare_after_count: false,
            prepare_off: false,
            full: false,
        }
    }
}

/// The folders whose photos are shown: the limit never takes them.
fn open_folders(paths: &[PathBuf]) -> HashSet<PathBuf> {
    paths.iter().filter_map(|path| path.parent().map(Path::to_path_buf)).collect()
}

impl PhotoApp {
    fn open_folders(&self) -> HashSet<PathBuf> {
        open_folders(&self.paths)
    }
    /// The store's upkeep and the preparer, once a frame.
    pub(super) fn poll_upkeep(&mut self) {
        // Set again while the folder tree is drawn this frame.
        self.prepare_shown.store(false, Ordering::Relaxed);
        if let (None, Some(first)) = (&self.upkeep, self.upkeep_after) {
            self.upkeep = self.record_store_dir().map(|store| Upkeep::start(store, first, self.ctx.clone()));
        }
        let wanted = self.prepare_wanted();
        let Some(upkeep) = &mut self.upkeep else {
            return;
        };
        if Instant::now() >= upkeep.next_trim {
            upkeep.next_trim = Instant::now() + TRIM_EVERY;
            // The first time, the preparer starts with the store's size.
            if !std::mem::replace(&mut upkeep.trimmed_once, true) {
                upkeep.prepare_after_count |= wanted && !upkeep.prepare_off;
            }
            let open = open_folders(&self.paths);
            let _ = upkeep.chores.send(Chore::Trim { roots: self.settings.browsing.roots.clone(), open });
        }
        // The window may be idle by then.
        self.ctx.request_repaint_after(upkeep.next_trim.saturating_duration_since(Instant::now()));
        let (mut prepare, mut emptied) = (None, None);
        for finished in upkeep.finished.try_iter() {
            match finished {
                Finished::Counted { bytes, room } => {
                    if self.dialogs.show_preferences {
                        self.dialogs.store_bytes = Some(bytes);
                    }
                    // The program's own writes filled it: preparing more
                    // would only push out other tree folders.
                    upkeep.full = !room;
                    if let (false, Some(preparer)) = (room, &self.preparer) {
                        preparer.stop();
                    }
                    if std::mem::take(&mut upkeep.prepare_after_count) && room && !upkeep.prepare_off {
                        prepare = Some(bytes);
                    }
                }
                Finished::Removed => (),
                Finished::Emptied { freed } => {
                    upkeep.full = false;
                    emptied = Some(freed);
                }
            }
        }
        if let Some(freed) = emptied {
            self.dialogs.store_bytes = Some(0);
            self.notice(tf("notice.store_emptied", &[("size", &lang::size(freed))]));
        }
        if let Some(bytes) = prepare {
            self.start_preparer(bytes);
        }
        if self.preparer.as_ref().is_some_and(|preparer| !preparer.progress().state.ended()) {
            // It waits while what the user looks at is listed, loading or
            // being read, and a moment after.
            let now = Instant::now();
            if self.loader.busy() || self.record_pass || self.scan_done != self.scan_token {
                self.prepare_quiet_from = now + QUIET_AFTER;
            }
            let busy = now < self.prepare_quiet_from;
            self.prepare_shared.pause.store(busy, Ordering::Relaxed);
            if busy {
                self.ctx.request_repaint_after((self.prepare_quiet_from - now).min(PAUSE_LOOK));
            }
        }
    }
    /// Preferences opened: the size they show is counted afresh (at once
    /// where there is no upkeep thread: in tests and verification runs,
    /// whose store is small).
    pub(super) fn open_preferences(&mut self) {
        self.dialogs.open_preferences(&self.settings.preferences);
        self.dialogs.store_limit = store_keeper::LIMIT;
        self.dialogs.store_bytes = None;
        match &self.upkeep {
            Some(upkeep) => {
                let _ = upkeep.chores.send(Chore::Count);
            }
            None => self.dialogs.store_bytes = self.record_store_dir().map(|store| store_keeper::usage(&store).bytes),
        }
    }
    /// For the screenshots: a size that does not depend on the run.
    pub(super) fn capture_store_sample(&mut self) {
        self.dialogs.store_limit = store_keeper::LIMIT;
        self.dialogs.store_bytes = Some(412 << 20);
    }
    /// "Empty" in Preferences. The preparer stops until the next start, so
    /// that the store does not fill again at once.
    pub(super) fn empty_store(&mut self) {
        self.finish_preparer();
        let open = self.open_folders();
        match &mut self.upkeep {
            Some(upkeep) => {
                upkeep.prepare_off = true;
                upkeep.prepare_after_count = false;
                let _ = upkeep.chores.send(Chore::Empty { open });
            }
            None => {
                if let Some(store) = self.record_store_dir() {
                    store_keeper::empty(&store);
                    self.dialogs.store_bytes = Some(0);
                }
            }
        }
    }
    /// The folders of the tree changed (one added or removed): what a
    /// removed one had is deleted, and the preparer starts over with the
    /// tree as it is now (or with the first trim, if that is still to come).
    pub(super) fn tree_changed(&mut self, removed: Option<PathBuf>) {
        self.preparer = None;
        let wanted = self.prepare_wanted();
        let open = self.open_folders();
        let Some(upkeep) = &mut self.upkeep else {
            return;
        };
        let roots = self.settings.browsing.roots.clone();
        if let Some(root) = removed {
            let _ = upkeep.chores.send(Chore::Remove { root, roots, open });
        }
        if wanted && !upkeep.prepare_off && upkeep.trimmed_once {
            upkeep.prepare_after_count = true;
            let _ = upkeep.chores.send(Chore::Count);
        }
    }
    fn prepare_wanted(&self) -> bool {
        self.upkeep_after.is_some() && !self.settings.browsing.roots.is_empty()
    }
    fn start_preparer(&mut self, bytes: u64) {
        let Some(store) = self.record_store_dir() else {
            return;
        };
        let config = prepare::Config {
            store: store.clone(),
            roots: self.settings.browsing.roots.iter().map(PathBuf::from).collect(),
            files: self.files_writable || self.reads_files,
            bytes_now: bytes,
            budget: store_keeper::PREPARE_UP_TO,
            threads: prepare::decoders(),
        };
        let (ctx, shown) = (self.ctx.clone(), self.prepare_shown.clone());
        let notify = move || {
            // Only for the ring beside the tree's title: a hidden tree costs no frames.
            if shown.load(Ordering::Relaxed) {
                ctx.request_repaint_after(PROGRESS_EVERY);
            }
        };
        // A folder only prepared counts as never used, so the limit takes it
        // before any folder that was opened.
        let written = move |folder: &Path| {
            let _ = store_keeper::mark_known(&store, folder);
        };
        self.preparer = Some(Preparer::start(config, self.prepare_shared.clone(), notify, written));
    }
    /// Stops the preparer and gives it a moment to end: the program is
    /// closing, or the store is to be emptied.
    pub(super) fn finish_preparer(&mut self) {
        if let Some(preparer) = self.preparer.take() {
            preparer.finish(Duration::from_millis(500));
        }
    }
    /// What the ring beside the folder tree's title shows while the preparer
    /// works, or after it stopped because the store is full, with its
    /// tooltip's first line.
    pub(super) fn prepare_status(&self) -> Option<(controls::Ring, String)> {
        use controls::Ring;
        let progress = match &self.preparer {
            Some(preparer) => preparer.progress(),
            None => self.prepare_sample.clone()?,
        };
        let count = |key: &str| {
            tf(key, &[("done", &lang::count(progress.done.min(progress.total))), ("total", &lang::count(progress.total))])
        };
        // One sweep for both phases, the details first: reading them takes
        // about a sixth of the time making the thumbnails takes.
        let part = progress.done.min(progress.total) as f32 / progress.total.max(1) as f32;
        let full = self.upkeep.as_ref().is_some_and(|upkeep| upkeep.full);
        let (line, share) = match (progress.state, progress.phase) {
            (State::Full, _) => return Some((Ring::Halted, t("folders.prepare_full").to_owned())),
            (State::Stopped, _) if full => return Some((Ring::Halted, t("folders.prepare_full").to_owned())),
            (state, _) if state.ended() => return None,
            // How many photos there are is known once they are listed.
            (State::Listing, _) | (_, Phase::Records) if progress.total == 0 => (t("folders.prepare_listing").to_owned(), None),
            (_, Phase::Records) => (count("folders.prepare_details"), Some(DETAILS_SHARE * part)),
            (_, Phase::Thumbnails) => (count("folders.prepare_thumbnails"), Some(DETAILS_SHARE + (1. - DETAILS_SHARE) * part)),
        };
        Some(match progress.state {
            State::Paused => (Ring::Waiting(share), format!("{line} · {}", t("folders.prepare_paused"))),
            _ => (Ring::Working(share), line),
        })
    }
}
