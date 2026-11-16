//! Five independent, coalescing decode lanes. Old detail work never queues
//! ahead of a newly selected thumbnail, and no worker owns GUI objects.
//!
//! Lanes: 0 selected thumbnail · 1 selected preview · 2 selected full
//! resolution · 3 neighbor thumbnails · 4 neighbor previews ("boost"). Like
//! ImageGlass's ImageBooster, lane 4 decodes the photos next to the current
//! one at screen size while it is being looked at, so stepping through a
//! folder at a normal pace shows each photo sharp immediately.
use crate::{decode, types::Decoded};
use eframe::egui;
use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::SystemTime,
};

/// Long edge, in physical pixels, that a screen-sized preview needs.
pub const DEFAULT_DISPLAY_EDGE: u32 = 1920;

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
    pub result: Result<Arc<Decoded>, String>,
}
#[derive(Clone)]
struct Job {
    path: PathBuf,
    token: u64,
    stage: Stage,
}
struct Queue {
    jobs: Mutex<VecDeque<Job>>,
    wake: Condvar,
    closed: AtomicBool,
}
impl Queue {
    fn new() -> Self {
        Self {
            jobs: Mutex::new(VecDeque::new()),
            wake: Condvar::new(),
            closed: AtomicBool::new(false),
        }
    }
    fn replace(&self, jobs: impl IntoIterator<Item = Job>) {
        let mut q = self.jobs.lock().unwrap();
        q.clear();
        q.extend(jobs.into_iter().take(24));
        self.wake.notify_one();
    }
    fn append(&self, job: Job) {
        let mut q = self.jobs.lock().unwrap();
        if q.len() < 24 && !q.iter().any(|j| j.path == job.path) {
            q.push_back(job);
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
pub struct Loader {
    queues: Vec<Arc<Queue>>,
    thumbs: Arc<Mutex<Cache>>,
    previews: Arc<Mutex<Cache>>,
    display_edge: Arc<AtomicU32>,
    pub receiver: Receiver<Completion>,
}
impl Loader {
    pub fn new(ctx: egui::Context) -> Self {
        let (sender, receiver) = mpsc::channel();
        let thumbs = Arc::new(Mutex::new(Cache::new(64 * 1024 * 1024)));
        // Room for the current photo, its preloaded neighbors, and recent ones
        // at screen size (a 2880 × 1920 preview is about 22 MB).
        let previews = Arc::new(Mutex::new(Cache::new(320 * 1024 * 1024)));
        let display_edge = Arc::new(AtomicU32::new(DEFAULT_DISPLAY_EDGE));
        let mut queues = Vec::new();
        // Lanes: 0 thumbnail, 1 preview and 2 full detail of the selected
        // photo; 3 filmstrip thumbnails; 4 neighbor previews; 5 the compare
        // view's candidate.
        for lane in 0..6 {
            let queue = Arc::new(Queue::new());
            queues.push(queue.clone());
            let tx = sender.clone();
            let context = ctx.clone();
            let t = thumbs.clone();
            let p = previews.clone();
            let edge = display_edge.clone();
            thread::Builder::new()
                .name(format!("photo-decode-{lane}"))
                .spawn(move || worker(queue, tx, context, t, p, edge))
                .expect("image worker");
        }
        Self {
            queues,
            thumbs,
            previews,
            display_edge,
            receiver,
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
                }),
        );
    }
    pub fn request_preview(&self, path: &Path, token: u64) {
        self.queues[1].replace([Job {
            path: path.into(),
            token,
            stage: Stage::Preview,
        }]);
    }
    pub fn request_full(&self, path: &Path, token: u64) {
        self.queues[2].replace([Job {
            path: path.into(),
            token,
            stage: Stage::Full,
        }]);
    }
    pub fn request_thumbnail(&self, path: &Path) {
        if self.thumbnail(path).is_none() {
            self.queues[3].append(Job {
                path: path.into(),
                token: 0,
                stage: Stage::Thumbnail,
            });
        }
    }
    /// Decode the compare view's candidate on its own lane, so the selected
    /// photo's lanes are not disturbed. Replaces earlier candidate work.
    pub fn request_candidate(&self, path: &Path, token: u64, stages: &[Stage]) {
        self.queues[5].replace(stages.iter().map(|stage| Job {
            path: path.into(),
            token,
            stage: *stage,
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
fn worker(
    queue: Arc<Queue>,
    sender: Sender<Completion>,
    ctx: egui::Context,
    thumbs: Arc<Mutex<Cache>>,
    previews: Arc<Mutex<Cache>>,
    display_edge: Arc<AtomicU32>,
) {
    while let Some(job) = queue.pop() {
        let edge = display_edge.load(Ordering::Relaxed);
        let cached = match job.stage {
            Stage::Thumbnail => thumbs.lock().unwrap().get(&job.path),
            Stage::Preview => previews
                .lock()
                .unwrap()
                .get(&job.path)
                .filter(|data| covers(data, edge)),
            Stage::Full => None,
        };
        let result = cached.map(Ok).unwrap_or_else(|| {
            decode::decode(
                &job.path,
                match job.stage {
                    Stage::Thumbnail => Some(384),
                    Stage::Preview => Some(edge),
                    Stage::Full => None,
                },
                job.stage == Stage::Full,
            )
            .map(Arc::new)
        });
        if queue.closed.load(Ordering::Relaxed) {
            break;
        }
        if let Ok(data) = &result {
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
        }]);
        q.replace([Job {
            path: "new.jpg".into(),
            token: 2,
            stage: Stage::Full,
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
            });
        }
        assert_eq!(q.jobs.lock().unwrap().len(), 1);
        for i in 0..50 {
            q.append(Job {
                path: format!("{i}.jpg").into(),
                token: 0,
                stage: Stage::Thumbnail,
            });
        }
        assert_eq!(q.jobs.lock().unwrap().len(), 24);
    }
    #[test]
    fn close_drops_pending_work() {
        let q = Queue::new();
        q.replace([Job {
            path: "old.jpg".into(),
            token: 1,
            stage: Stage::Full,
        }]);
        q.close();
        assert!(q.pop().is_none());
    }
}
