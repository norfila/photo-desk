//! Five independent, coalescing decode lanes. Old detail work never queues
//! ahead of a newly selected thumbnail, and no worker owns GUI objects.
//!
//! Lanes: 0 selected thumbnail · 1 selected preview · 2 selected full
//! resolution · 3 neighbor thumbnails · 4 neighbor previews ("boost"). Like
//! ImageGlass's ImageBooster, lane 4 decodes the photos next to the current
//! one at screen size while it is being looked at, so stepping through a
//! folder at a normal pace shows each photo sharp immediately.
//!
//! The thumbnail grid has a lane of its own (6) with several workers: it
//! asks for all the rows in view at once, and what scrolled away is dropped.
//!
//! In the grid and the filmstrip, a large camera JPEG first shows the small
//! picture in its EXIF block ("quick"): it is read from the first kilobytes,
//! while the real thumbnail needs the whole file. Every quick picture asked
//! for comes before any full decode, so a screen fills at once.
//!
//! Thumbnails are also kept on disk (`thumb_store`): one missing from memory
//! comes from there before it is made again, and in the quick round already,
//! since reading it is as fast as reading the embedded picture.
use crate::{decode, thumb_store, types::Decoded};
use eframe::egui;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, RwLock,
        atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::SystemTime,
};

/// Long edge, in physical pixels, that a screen-sized preview needs.
pub const DEFAULT_DISPLAY_EDGE: u32 = 1920;
/// The longest edge of a thumbnail, as made and as kept on disk.
pub const THUMBNAIL_EDGE: u32 = 384;

/// Workers that decode the thumbnail grid's rows in view.
const GRID_WORKERS: usize = 3;
/// The most thumbnails the grid can have waiting: more than any window shows.
const RANGE_JOBS: usize = 1024;

/// A preview is good enough when it is the whole image or covers the screen.
pub fn covers(data: &Decoded, edge: u32) -> bool {
    !data.preview || data.width.max(data.height) as f32 >= edge as f32 * 0.9
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    Thumbnail,
    Preview,
    Full,
}
impl Stage {
    pub fn label(self) -> &'static str {
        match self {
            Self::Thumbnail => "Quick preview",
            Self::Preview => "Preview",
            Self::Full => "Full resolution",
        }
    }
}
pub struct Completion {
    pub path: PathBuf,
    pub token: u64,
    pub stage: Stage,
    /// The embedded picture that stands in until the real thumbnail is
    /// there; it is never cached as the thumbnail.
    pub quick: bool,
    pub result: Result<Arc<Decoded>, String>,
}
#[derive(Clone)]
struct Job {
    path: PathBuf,
    token: u64,
    stage: Stage,
    quick: bool,
}
struct Queue {
    jobs: Mutex<VecDeque<Job>>,
    wake: Condvar,
    closed: AtomicBool,
    /// For a queue several workers share: what they are decoding right now
    /// (and whether quick), so that asking again does not start it twice.
    busy: Option<Mutex<HashSet<(PathBuf, bool)>>>,
    /// Jobs taken by a worker and not done yet.
    working: AtomicUsize,
}
impl Queue {
    fn new() -> Self {
        Self {
            jobs: Mutex::new(VecDeque::new()),
            wake: Condvar::new(),
            closed: AtomicBool::new(false),
            busy: None,
            working: AtomicUsize::new(0),
        }
    }
    fn shared() -> Self {
        Self { busy: Some(Mutex::new(HashSet::new())), ..Self::new() }
    }
    /// The grid's rows in view: all of them, in place of what was asked
    /// before. Photos a worker is already decoding are not queued again.
    fn replace_range(&self, jobs: impl IntoIterator<Item = Job>) {
        let mut q = self.jobs.lock().unwrap();
        q.clear();
        match &self.busy {
            Some(busy) => {
                let busy = busy.lock().unwrap();
                q.extend(jobs.into_iter().filter(|job| !busy.contains(&(job.path.clone(), job.quick))).take(RANGE_JOBS));
            }
            None => q.extend(jobs.into_iter().take(RANGE_JOBS)),
        }
        self.wake.notify_all();
    }
    /// Every job a worker takes ends here, once.
    fn done(&self, job: &Job) {
        self.working.fetch_sub(1, Ordering::Relaxed);
        if let Some(busy) = &self.busy {
            busy.lock().unwrap().remove(&(job.path.clone(), job.quick));
        }
    }
    fn replace(&self, jobs: impl IntoIterator<Item = Job>) {
        let mut q = self.jobs.lock().unwrap();
        q.clear();
        q.extend(jobs.into_iter().take(24));
        self.wake.notify_one();
    }
    /// One more job, unless it is waiting or being done already. A quick
    /// picture goes before every full decode that waits.
    fn append(&self, job: Job) {
        let mut q = self.jobs.lock().unwrap();
        let busy = self.busy.as_ref().is_some_and(|busy| busy.lock().unwrap().contains(&(job.path.clone(), job.quick)));
        if q.len() < 48 && !busy && !q.iter().any(|j| j.path == job.path && j.quick == job.quick) {
            let at = if job.quick { q.iter().position(|j| !j.quick).unwrap_or(q.len()) } else { q.len() };
            q.insert(at, job);
            self.wake.notify_one();
        }
    }
    fn pop(&self) -> Option<Job> {
        let mut q = self.jobs.lock().unwrap();
        loop {
            if self.closed.load(Ordering::Relaxed) {
                return None;
            }
            if let Some(j) = q.pop_front() {
                if let Some(busy) = &self.busy {
                    busy.lock().unwrap().insert((j.path.clone(), j.quick));
                }
                self.working.fetch_add(1, Ordering::Relaxed);
                return Some(j);
            }
            q = self.wake.wait(q).unwrap();
        }
    }
    fn close(&self) {
        self.closed.store(true, Ordering::Relaxed);
        self.jobs.lock().unwrap().clear();
        self.wake.notify_all();
    }
}
#[derive(Clone, PartialEq, Eq)]
struct Signature {
    modified: Option<SystemTime>,
    bytes: u64,
}
fn signature(path: &Path) -> Signature {
    let s = path.metadata().ok();
    Signature {
        modified: s.as_ref().and_then(|s| s.modified().ok()),
        bytes: s.map_or(0, |s| s.len()),
    }
}
struct Entry {
    signature: Signature,
    data: Arc<Decoded>,
}
struct Cache {
    items: HashMap<PathBuf, Entry>,
    order: VecDeque<PathBuf>,
    bytes: usize,
    budget: usize,
}
impl Cache {
    fn new(budget: usize) -> Self {
        Self {
            items: HashMap::new(),
            order: VecDeque::new(),
            bytes: 0,
            budget,
        }
    }
    fn get(&mut self, path: &Path) -> Option<Arc<Decoded>> {
        let entry = self.items.get(path)?;
        if entry.signature != signature(path) {
            return None;
        }
        let data = entry.data.clone();
        self.order.retain(|p| p != path);
        self.order.push_back(path.to_path_buf());
        Some(data)
    }
    fn put(&mut self, path: PathBuf, data: Arc<Decoded>) {
        if let Some(old) = self.items.remove(&path) {
            self.bytes -= old.data.byte_size();
        }
        self.order.retain(|p| p != &path);
        let size = data.byte_size();
        if size > self.budget {
            return;
        }
        self.bytes += size;
        self.order.push_back(path.clone());
        self.items.insert(
            path.clone(),
            Entry {
                signature: signature(&path),
                data,
            },
        );
        while self.bytes > self.budget {
            if let Some(p) = self.order.pop_front() {
                if let Some(old) = self.items.remove(&p) {
                    self.bytes -= old.data.byte_size();
                }
            } else {
                break;
            }
        }
    }
}
/// A thumbnail just made, to be kept on disk.
struct ThumbWrite {
    store: PathBuf,
    path: PathBuf,
    made: thumb_store::Key,
    data: Arc<Decoded>,
}
/// Where thumbnails are kept on disk, if anywhere, and the thread that
/// writes them, so that decoding does not wait for the disk.
#[derive(Clone)]
struct Kept {
    store: Arc<RwLock<Option<PathBuf>>>,
    writer: Sender<ThumbWrite>,
    /// Thumbnails handed to the writer and not yet written.
    waiting: Arc<AtomicUsize>,
}
impl Kept {
    fn store(&self) -> Option<PathBuf> {
        self.store.read().unwrap().clone()
    }
    fn load(&self, path: &Path) -> Option<Arc<Decoded>> {
        thumb_store::load(&self.store()?, path).map(Arc::new)
    }
    /// The photo's key before it is decoded, when thumbnails are kept.
    fn key(&self, path: &Path) -> Option<thumb_store::Key> {
        self.store.read().unwrap().as_ref().and_then(|_| thumb_store::key(path))
    }
    fn save(&self, path: &Path, made: thumb_store::Key, data: &Arc<Decoded>) {
        if let Some(store) = self.store() {
            self.waiting.fetch_add(1, Ordering::Relaxed);
            if self.writer.send(ThumbWrite { store, path: path.to_path_buf(), made, data: data.clone() }).is_err() {
                self.waiting.fetch_sub(1, Ordering::Relaxed);
            }
        }
    }
}
/// Photos no thumbnail could be made of, with what their files were like.
/// A view asks for what it lacks at each drawing, and each answer asks for
/// a drawing: without this, one damaged photo in view would never let the
/// window rest.
type Failed = Arc<Mutex<HashMap<PathBuf, Signature>>>;
pub struct Loader {
    queues: Vec<Arc<Queue>>,
    thumbs: Arc<Mutex<Cache>>,
    failed: Failed,
    kept: Kept,
    previews: Arc<Mutex<Cache>>,
    display_edge: Arc<AtomicU32>,
    pub receiver: Receiver<Completion>,
}
impl Loader {
    pub fn new(ctx: egui::Context) -> Self {
        let (sender, receiver) = mpsc::channel();
        // About 330 thumbnails of 384 × 256: the rows of a large grid in
        // view and those around them.
        let thumbs = Arc::new(Mutex::new(Cache::new(128 * 1024 * 1024)));
        // Room for the current photo, its preloaded neighbors, and recent ones
        // at screen size (a 2880 × 1920 preview is about 22 MB).
        let previews = Arc::new(Mutex::new(Cache::new(320 * 1024 * 1024)));
        let display_edge = Arc::new(AtomicU32::new(DEFAULT_DISPLAY_EDGE));
        let failed = Failed::default();
        let (writer, written) = mpsc::channel::<ThumbWrite>();
        let waiting = Arc::new(AtomicUsize::new(0));
        let left = waiting.clone();
        thread::Builder::new()
            .name("photo-thumb-writer".into())
            .spawn(move || {
                for write in written {
                    let _ = thumb_store::save(&write.store, &write.path, write.made, &write.data);
                    left.fetch_sub(1, Ordering::Relaxed);
                }
            })
            .expect("thumbnail writer");
        let kept = Kept { store: Arc::new(RwLock::new(None)), writer, waiting };
        let mut queues = Vec::new();
        // Lanes: 0 thumbnail, 1 preview and 2 full detail of the selected
        // photo; 3 filmstrip thumbnails; 4 neighbor previews; 5 the compare
        // view's candidate.
        for lane in 0..6 {
            // The filmstrip's lane is asked again every frame for what it
            // shows, so it, too, keeps track of what is being decoded.
            let queue = Arc::new(if lane == 3 { Queue::shared() } else { Queue::new() });
            queues.push(queue.clone());
            let tx = sender.clone();
            let context = ctx.clone();
            let t = thumbs.clone();
            let p = previews.clone();
            let edge = display_edge.clone();
            let k = kept.clone();
            let f = failed.clone();
            thread::Builder::new()
                .name(format!("photo-decode-{lane}"))
                .spawn(move || worker(queue, tx, context, t, p, edge, k, f))
                .expect("image worker");
        }
        // Lane 6: the grid's thumbnails, shared by several workers.
        let grid = Arc::new(Queue::shared());
        queues.push(grid.clone());
        for number in 0..GRID_WORKERS {
            let (queue, tx, context) = (grid.clone(), sender.clone(), ctx.clone());
            let (t, p, edge, k, f) = (thumbs.clone(), previews.clone(), display_edge.clone(), kept.clone(), failed.clone());
            thread::Builder::new()
                .name(format!("photo-decode-grid-{number}"))
                .spawn(move || worker(queue, tx, context, t, p, edge, k, f))
                .expect("image worker");
        }
        Self {
            queues,
            thumbs,
            failed,
            kept,
            previews,
            display_edge,
            receiver,
        }
    }
    /// Whether pictures asked for are waiting or being made: what the user
    /// looks at is loading, and work in the background should hold back.
    pub fn busy(&self) -> bool {
        self.queues.iter().any(|queue| queue.working.load(Ordering::Relaxed) > 0 || !queue.jobs.lock().unwrap().is_empty())
    }
    /// Keep thumbnails on disk under `store` from now on.
    pub fn keep_thumbnails_in(&self, store: PathBuf) {
        *self.kept.store.write().unwrap() = Some(store);
    }
    /// On closing: stops decoding and gives the thumbnails made last, which
    /// are those of the screen in view, up to `limit` to reach the disk.
    pub fn finish_thumbnail_writes(&self, limit: std::time::Duration) {
        for q in &self.queues {
            q.close();
        }
        let until = std::time::Instant::now() + limit;
        while self.kept.waiting.load(Ordering::Relaxed) > 0 && std::time::Instant::now() < until {
            thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    /// Size previews for the screen the window is on (physical pixels).
    pub fn set_display_edge(&self, edge: u32) {
        // Round up so small window changes do not invalidate cached previews.
        let edge = edge.clamp(1024, 8192).div_ceil(256) * 256;
        self.display_edge.store(edge, Ordering::Relaxed);
    }
    pub fn display_edge(&self) -> u32 {
        self.display_edge.load(Ordering::Relaxed)
    }
    /// Whether `data` already looks as sharp as a preview could on this screen.
    pub fn is_ready(&self, data: &Decoded) -> bool {
        covers(data, self.display_edge())
    }
    /// Decode the neighbors of the current photo at screen size, nearest first.
    pub fn boost(&self, neighbors: &[PathBuf]) {
        let edge = self.display_edge();
        let jobs: Vec<_> = neighbors
            .iter()
            .filter(|p| {
                !self
                    .previews
                    .lock()
                    .unwrap()
                    .get(p)
                    .is_some_and(|d| covers(&d, edge))
            })
            .map(|p| Job {
                path: p.clone(),
                token: 0,
                stage: Stage::Preview,
                quick: false,
            })
            .collect();
        self.queues[4].replace(jobs);
    }
    pub fn cached(&self, path: &Path) -> Option<(Stage, Arc<Decoded>)> {
        if let Some(d) = self.previews.lock().unwrap().get(path) {
            Some((Stage::Preview, d))
        } else {
            self.thumbs
                .lock()
                .unwrap()
                .get(path)
                .map(|d| (Stage::Thumbnail, d))
        }
    }
    pub fn thumbnail(&self, path: &Path) -> Option<Arc<Decoded>> {
        self.thumbs.lock().unwrap().get(path)
    }
    pub fn select(
        &self,
        path: &Path,
        token: u64,
        neighbors: &[PathBuf],
    ) -> Option<(Stage, Arc<Decoded>)> {
        self.queues[1].replace([]);
        self.queues[2].replace([]);
        // Neighbor previews are re-planned once the new photo is on screen.
        self.queues[4].replace([]);
        let cached = self.cached(path);
        self.queues[0].replace(if cached.is_none() {
            vec![Job {
                path: path.into(),
                token,
                stage: Stage::Thumbnail,
                quick: false,
            }]
        } else {
            vec![]
        });
        self.prefetch(neighbors);
        cached
    }
    pub fn prefetch(&self, neighbors: &[PathBuf]) {
        self.queues[3].replace(
            neighbors
                .iter()
                .filter(|p| self.thumbnail(p).is_none())
                .map(|p| Job {
                    path: p.clone(),
                    token: 0,
                    stage: Stage::Thumbnail,
                    quick: false,
                }),
        );
    }
    pub fn request_preview(&self, path: &Path, token: u64) {
        self.queues[1].replace([Job {
            path: path.into(),
            token,
            stage: Stage::Preview,
            quick: false,
        }]);
    }
    pub fn request_full(&self, path: &Path, token: u64) {
        self.queues[2].replace([Job {
            path: path.into(),
            token,
            stage: Stage::Full,
            quick: false,
        }]);
    }
    /// A folder is opened or read again: a photo that could not be read may
    /// be there now. It may have been on a drive that was out of reach, which
    /// changes neither its date nor its size.
    pub fn try_failed_again(&self) {
        self.failed.lock().unwrap().clear();
    }
    /// A filmstrip thumbnail; `quick`: nothing is shown for it yet, so the
    /// embedded picture is wanted first. One that could not be made is tried
    /// again once the file is another one, or see `try_failed_again`.
    pub fn request_thumbnail(&self, path: &Path, quick: bool) {
        let failed = |path: &Path| self.failed.lock().unwrap().get(path).is_some_and(|before| *before == signature(path));
        if self.thumbnail(path).is_none() && !failed(path) {
            let job = |quick| Job { path: path.into(), token: 0, stage: Stage::Thumbnail, quick };
            if quick && decode::quick::worth_trying(path) {
                self.queues[3].append(job(true));
            }
            self.queues[3].append(job(false));
        }
    }
    /// The grid's thumbnails that are missing, nearest the middle of the
    /// view first, each with whether nothing is shown for it yet (so its
    /// embedded picture is wanted first). Replaces what was asked before.
    pub fn request_range(&self, paths: impl IntoIterator<Item = (PathBuf, bool)>) {
        self.queues[6].replace_range(range_jobs(paths.into_iter().collect()));
    }
    /// Decode the compare view's candidate on its own lane, so the selected
    /// photo's lanes are not disturbed. Replaces earlier candidate work.
    pub fn request_candidate(&self, path: &Path, token: u64, stages: &[Stage]) {
        self.queues[5].replace(stages.iter().map(|stage| Job {
            path: path.into(),
            token,
            stage: *stage,
            quick: false,
        }));
    }
    pub fn cancel_candidate(&self) {
        self.queues[5].replace([]);
    }
    pub fn cancel(&self) {
        for q in &self.queues {
            q.replace([])
        }
    }
}
impl Drop for Loader {
    fn drop(&mut self) {
        for q in &self.queues {
            q.close();
        }
    }
}
/// The grid's jobs: every quick picture first, then every thumbnail, each
/// in the order asked for.
fn range_jobs(paths: Vec<(PathBuf, bool)>) -> Vec<Job> {
    let job = |path: &PathBuf, quick| Job { path: path.clone(), token: 0, stage: Stage::Thumbnail, quick };
    let quick = paths.iter().filter(|(path, quick)| *quick && decode::quick::worth_trying(path)).map(|(path, _)| job(path, true));
    let full = paths.iter().map(|(path, _)| job(path, false));
    quick.chain(full).collect()
}
fn worker(
    queue: Arc<Queue>,
    sender: Sender<Completion>,
    ctx: egui::Context,
    thumbs: Arc<Mutex<Cache>>,
    previews: Arc<Mutex<Cache>>,
    display_edge: Arc<AtomicU32>,
    kept: Kept,
    failed: Failed,
) {
    while let Some(job) = queue.pop() {
        if job.quick {
            // Not once the real thumbnail is there.
            let cached = thumbs.lock().unwrap().get(&job.path).is_some();
            // A thumbnail kept on disk is read as fast as the embedded
            // picture, and is the real one.
            if let Some(data) = (!cached).then(|| kept.load(&job.path)).flatten() {
                thumbs.lock().unwrap().put(job.path.clone(), data.clone());
                queue.done(&job);
                if queue.closed.load(Ordering::Relaxed) {
                    break;
                }
                let completion = Completion { path: job.path, token: job.token, stage: job.stage, quick: false, result: Ok(data) };
                if sender.send(completion).is_err() {
                    break;
                }
                ctx.request_repaint();
                continue;
            }
            let quick = if cached { None } else { decode::quick::embedded(&job.path) };
            queue.done(&job);
            if queue.closed.load(Ordering::Relaxed) {
                break;
            }
            if let Some(data) = quick {
                let completion = Completion { path: job.path, token: job.token, stage: job.stage, quick: true, result: Ok(Arc::new(data)) };
                if sender.send(completion).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
            continue;
        }
        let edge = display_edge.load(Ordering::Relaxed);
        let cached = match job.stage {
            Stage::Thumbnail => thumbs.lock().unwrap().get(&job.path).or_else(|| kept.load(&job.path)),
            Stage::Preview => previews
                .lock()
                .unwrap()
                .get(&job.path)
                .filter(|data| covers(data, edge)),
            Stage::Full => None,
        };
        // Taken before decoding: a photo changed meanwhile is not kept with
        // its newer stamp.
        let made = (job.stage == Stage::Thumbnail && cached.is_none()).then(|| kept.key(&job.path)).flatten();
        // The Windows version draws all the time and tries again each time.
        let before = (!cfg!(windows) && job.stage == Stage::Thumbnail && cached.is_none()).then(|| signature(&job.path));
        let result = cached.map(Ok).unwrap_or_else(|| {
            decode::decode(
                &job.path,
                match job.stage {
                    Stage::Thumbnail => Some(THUMBNAIL_EDGE),
                    Stage::Preview => Some(edge),
                    Stage::Full => None,
                },
                job.stage == Stage::Full,
            )
            .map(Arc::new)
        });
        queue.done(&job);
        if queue.closed.load(Ordering::Relaxed) {
            break;
        }
        if let Some(before) = before {
            let mut failed = failed.lock().unwrap();
            match &result {
                Ok(_) => failed.remove(&job.path),
                Err(_) => failed.insert(job.path.clone(), before),
            };
        }
        if let Ok(data) = &result {
            if let Some(made) = made {
                kept.save(&job.path, made, data);
            }
            match job.stage {
                Stage::Thumbnail => thumbs.lock().unwrap().put(job.path.clone(), data.clone()),
                Stage::Preview => previews.lock().unwrap().put(job.path.clone(), data.clone()),
                Stage::Full => (),
            }
        }
        if sender
            .send(Completion {
                path: job.path,
                token: job.token,
                stage: job.stage,
                quick: false,
                result,
            })
            .is_err()
        {
            break;
        }
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn queued_selected_work_is_replaced() {
        let q = Queue::new();
        q.replace([Job {
            path: "old.jpg".into(),
            token: 1,
            stage: Stage::Full,
            quick: false,
        }]);
        q.replace([Job {
            path: "new.jpg".into(),
            token: 2,
            stage: Stage::Full,
            quick: false,
        }]);
        assert_eq!(q.pop().unwrap().path, PathBuf::from("new.jpg"));
        assert!(q.jobs.lock().unwrap().is_empty());
    }
    #[test]
    fn background_queue_is_bounded_and_deduplicated() {
        let q = Queue::new();
        for _ in 0..30 {
            q.append(Job {
                path: "same.jpg".into(),
                token: 0,
                stage: Stage::Thumbnail,
                quick: false,
            });
        }
        assert_eq!(q.jobs.lock().unwrap().len(), 1);
        for i in 0..50 {
            q.append(Job {
                path: format!("{i}.jpg").into(),
                token: 0,
                stage: Stage::Thumbnail,
                quick: false,
            });
        }
        assert_eq!(q.jobs.lock().unwrap().len(), 48);
    }
    #[test]
    fn quick_pictures_come_before_every_full_decode() {
        let jobs = range_jobs(vec![("a.jpg".into(), true), ("b.png".into(), true), ("c.jpg".into(), false), ("d.JPG".into(), true)]);
        let order: Vec<(String, bool)> = jobs.iter().map(|job| (job.path.display().to_string(), job.quick)).collect();
        let expected = [("a.jpg", true), ("d.JPG", true), ("a.jpg", false), ("b.png", false), ("c.jpg", false), ("d.JPG", false)];
        assert_eq!(order, expected.map(|(name, quick)| (name.to_owned(), quick)));
        // The filmstrip's lane: a quick picture asked for later still goes
        // ahead of the full decodes that wait, and one being done is not
        // queued again.
        let q = Queue::shared();
        let job = |name: &str, quick| Job { path: name.into(), token: 0, stage: Stage::Thumbnail, quick };
        q.append(job("a.jpg", false));
        q.append(job("b.jpg", false));
        q.append(job("c.jpg", true));
        assert_eq!(q.pop().map(|job| (job.path, job.quick)), Some(("c.jpg".into(), true)));
        q.append(job("c.jpg", true));
        assert_eq!(q.jobs.lock().unwrap().len(), 2);
    }
    #[test]
    fn a_range_replaces_the_one_before_and_skips_what_is_being_decoded() {
        let job = |name: &str| Job { path: name.into(), token: 0, stage: Stage::Thumbnail, quick: false };
        let q = Queue::shared();
        q.replace_range((0..100).map(|i| job(&format!("{i}.jpg"))));
        assert_eq!(q.jobs.lock().unwrap().len(), 100);
        // A worker takes the first; the view scrolls on by one photo.
        assert_eq!(q.pop().unwrap().path, PathBuf::from("0.jpg"));
        q.replace_range((0..3).map(|i| job(&format!("{i}.jpg"))));
        let waiting: Vec<PathBuf> = q.jobs.lock().unwrap().iter().map(|job| job.path.clone()).collect();
        assert_eq!(waiting, [PathBuf::from("1.jpg"), PathBuf::from("2.jpg")]);
        // Decoded: it can be asked for again (after its file changed, say).
        q.done(&job("0.jpg"));
        q.replace_range([job("0.jpg")]);
        assert_eq!(q.jobs.lock().unwrap().len(), 1);
    }
    /// A thumbnail made once is kept on disk: another loader (a later
    /// session) takes it from there, in the quick round already, without
    /// reading the photo.
    #[test]
    fn a_thumbnail_made_once_comes_from_disk_in_the_next_session() {
        use std::time::Duration;
        let root = std::env::temp_dir().join(format!("photo-desk-loader-kept-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("photos")).unwrap();
        let (photo, store) = (root.join("photos").join("a.jpg"), root.join("store"));
        image::RgbImage::from_fn(1200, 800, |x, y| image::Rgb([(x / 5) as u8, (y / 4) as u8, 90])).save(&photo).unwrap();
        let next = |loader: &Loader| loader.receiver.recv_timeout(Duration::from_secs(10)).expect("a thumbnail");

        let first = Loader::new(egui::Context::default());
        first.keep_thumbnails_in(store.clone());
        first.request_range([(photo.clone(), false)]);
        let made = next(&first).result.expect("decoded");
        assert!(!first.busy(), "nothing left to do once it is sent");
        // Written by a thread of its own, which closing waits for.
        first.finish_thumbnail_writes(Duration::from_secs(5));
        assert!(thumb_store::load(&store, &photo).is_some(), "written before closing");
        drop(first);

        // The photo can no longer be decoded, with its size and time kept:
        // what comes now can only be the kept thumbnail.
        let stat = std::fs::metadata(&photo).unwrap();
        std::fs::write(&photo, vec![0; stat.len() as usize]).unwrap();
        std::fs::File::options().write(true).open(&photo).unwrap().set_modified(stat.modified().unwrap()).unwrap();
        let second = Loader::new(egui::Context::default());
        second.keep_thumbnails_in(store.clone());
        second.request_range([(photo.clone(), true)]);
        let kept = next(&second);
        assert!(!kept.quick, "the real thumbnail, in the quick round");
        let kept = kept.result.expect("kept");
        assert_eq!((kept.width, kept.height, kept.original_size), (made.width, made.height, [1200, 800]));
        assert!(made.width.max(made.height) <= THUMBNAIL_EDGE);
        // Without a place to keep them, nothing is kept or taken.
        let third = Loader::new(egui::Context::default());
        third.request_range([(photo.clone(), false)]);
        assert!(next(&third).result.is_err(), "the photo itself cannot be decoded");
        drop((second, third));
        let _ = std::fs::remove_dir_all(root);
    }
    #[test]
    fn close_drops_pending_work() {
        let q = Queue::new();
        q.replace([Job {
            path: "old.jpg".into(),
            token: 1,
            stage: Stage::Full,
            quick: false,
        }]);
        q.close();
        assert!(q.pop().is_none());
    }

    /// A view asks at each drawing for the thumbnails it lacks, and each
    /// answer asks for a drawing. For a damaged photo that ends after one
    /// attempt, until its file has changed or its folder is read again.
    #[cfg(not(windows))]
    #[test]
    fn a_damaged_photo_is_tried_once_until_its_file_changes() {
        let folder = std::env::temp_dir().join(format!("photo-desk-damaged-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let photo = folder.join("damaged.jpg");
        std::fs::write(&photo, b"no picture").unwrap();
        let loader = Loader::new(egui::Context::default());
        let patience = std::time::Duration::from_secs(10);
        let nothing = std::time::Duration::from_millis(200);
        loader.request_thumbnail(&photo, false);
        assert!(loader.receiver.recv_timeout(patience).unwrap().result.is_err());
        loader.request_thumbnail(&photo, false);
        assert!(loader.receiver.recv_timeout(nothing).is_err(), "not again");
        loader.try_failed_again();
        loader.request_thumbnail(&photo, false);
        assert!(loader.receiver.recv_timeout(patience).unwrap().result.is_err(), "its folder is read again");
        loader.request_thumbnail(&photo, false);
        assert!(loader.receiver.recv_timeout(nothing).is_err(), "and not again");
        image::RgbImage::new(8, 6).save(&photo).unwrap();
        loader.request_thumbnail(&photo, false);
        assert!(loader.receiver.recv_timeout(patience).unwrap().result.is_ok(), "now it is one");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
