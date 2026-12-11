//! Opt-in, isolated process-to-render measurements. A completed eframe screenshot
//! confirms a rendered framebuffer. The time is taken in the frame after the
//! screenshot arrived, so it also includes an extra event-loop/readback delay,
//! and it does not measure the physical monitor's presentation latency.
use crate::{loading::Stage, types::Decoded};
use eframe::egui;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn QueryPerformanceCounter(value: *mut i64) -> i32;
    fn QueryPerformanceFrequency(value: *mut i64) -> i32;
}

fn counter() -> i64 {
    let mut value = 0;
    unsafe {
        QueryPerformanceCounter(&mut value);
    }
    value
}

#[derive(Clone)]
struct Snapshot {
    stage: Stage,
    dimensions: [u32; 2],
    display_size: [u32; 2],
    format: String,
    decode_ms: f64,
}
impl Snapshot {
    fn new(stage: Stage, image: &Decoded) -> Self {
        Self {
            stage,
            dimensions: image.original_size,
            display_size: [image.width, image.height],
            format: image.format.clone(),
            decode_ms: image.elapsed_ms,
        }
    }
}

pub struct Measurement {
    output: PathBuf,
    started: Instant,
    frequency: i64,
    first_frame: Option<i64>,
    first_image: Option<(i64, Snapshot)>,
    refined: Option<(i64, Snapshot)>,
    pending: Option<Snapshot>,
    /// Set by the window toolkit once the requested screenshot was read back.
    arrived: Arc<AtomicBool>,
    done: bool,
}

impl Measurement {
    pub fn new(output: PathBuf) -> Self {
        let mut frequency = 0;
        unsafe {
            QueryPerformanceFrequency(&mut frequency);
        }
        Self {
            output,
            started: Instant::now(),
            frequency,
            first_frame: None,
            first_image: None,
            refined: None,
            pending: None,
            arrived: Arc::default(),
            done: false,
        }
    }

    /// Call after painting the canvas, once per frame. The recorded stage belongs
    /// to the frame requested, even if a sharper decode arrives before its event.
    pub fn frame(&mut self, ctx: &egui::Context, stage: Option<Stage>, image: Option<&Decoded>) {
        if self.done {
            return;
        }
        self.first_frame.get_or_insert_with(counter);
        let finished = self.arrived.swap(false, Ordering::Relaxed);
        if finished {
            if let Some(snapshot) = self.pending.take() {
                let stamp = counter();
                if self.first_image.is_none() {
                    self.first_image = Some((stamp, snapshot.clone()));
                }
                if snapshot.stage >= Stage::Preview {
                    self.refined = Some((stamp, snapshot));
                }
            }
        }
        if self.refined.is_some() {
            self.finish(ctx, None);
            return;
        }
        if self.started.elapsed() > Duration::from_secs(15) {
            self.finish(ctx, Some("No refined image framebuffer within 15 seconds"));
            return;
        }
        if self.pending.is_none() {
            if let (Some(stage), Some(image)) = (stage, image) {
                if self.first_image.is_none() || stage >= Stage::Preview {
                    self.pending = Some(Snapshot::new(stage, image));
                    let (arrived, repaint) = (self.arrived.clone(), ctx.clone());
                    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(
                        egui::ScreenshotCallback::new(move |_| {
                            arrived.store(true, Ordering::Relaxed);
                            repaint.request_repaint();
                        }),
                    ));
                }
            }
        }
        ctx.request_repaint_after(Duration::from_millis(1));
    }

    fn finish(&mut self, ctx: &egui::Context, error: Option<&str>) {
        let first = self.first_image.as_ref();
        let refined = self.refined.as_ref();
        let record = serde_json::json!({
            "ok": error.is_none() && self.frequency > 0,
            "error": error,
            "qpc_frequency": self.frequency,
            "first_frame_qpc": self.first_frame,
            "first_image_qpc": first.map(|(stamp, _)| stamp),
            "refined_qpc": refined.map(|(stamp, _)| stamp),
            "first_stage": first.map(|(_, snapshot)| snapshot.stage.label()),
            "refined_stage": refined.map(|(_, snapshot)| snapshot.stage.label()),
            "dimensions": refined.or(first).map(|(_, snapshot)| snapshot.dimensions),
            "display_size": refined.or(first).map(|(_, snapshot)| snapshot.display_size),
            "format": refined.or(first).map(|(_, snapshot)| &snapshot.format),
            "decode_ms": refined.or(first).map(|(_, snapshot)| snapshot.decode_ms),
            "method": "Windows QPC; eframe framebuffer screenshot-completion event; includes readback/event-loop delay"
        });
        if let Some(parent) = self.output.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&self.output, serde_json::to_vec_pretty(&record).unwrap());
        self.done = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

/// What the app is to do next in a timed run of the thumbnail grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridAction {
    Wait,
    /// One row down.
    Row,
    /// To the last photo.
    End,
    Close,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum GridPhase {
    Listing,
    FirstScreen,
    Scrolling,
    LastScreen,
}
/// An opt-in timed run of the thumbnail grid (`--measure-grid`): how long a
/// folder takes to list and to show its first screen of thumbnails, what a
/// frame costs while the grid scrolls and thumbnails come in, and how long a
/// jump to the end takes to fill. Isolated settings; no file is changed.
pub struct GridTiming {
    output: PathBuf,
    started: Instant,
    phase: GridPhase,
    since: Instant,
    last_frame: Option<Instant>,
    waited: usize,
    listed_ms: f64,
    first_ms: f64,
    first_tiles: usize,
    work: Vec<f64>,
    interval: Vec<f64>,
    /// When the passes that read every photo's header (keywords and
    /// ratings, the metadata index) were last seen finished.
    background_ms: Option<f64>,
    /// When the first and the last screen first had a picture in every
    /// tile, quick ones (a photo's embedded picture) included.
    first_shown_ms: Option<f64>,
    last_shown_ms: Option<f64>,
}
/// Frames of scrolling, a row every fourth frame.
const GRID_SCROLL_FRAMES: usize = 240;

impl GridTiming {
    pub fn new(output: PathBuf) -> Self {
        Self {
            output,
            started: Instant::now(),
            phase: GridPhase::Listing,
            since: Instant::now(),
            last_frame: None,
            waited: 0,
            listed_ms: 0.,
            first_ms: 0.,
            first_tiles: 0,
            work: Vec::new(),
            interval: Vec::new(),
            background_ms: None,
            first_shown_ms: None,
            last_shown_ms: None,
        }
    }
    /// Once a frame, before [`Self::frame`]: how many of the `asked`
    /// thumbnails have a picture, quick or real.
    pub fn shown(&mut self, asked: usize, shown: usize) {
        if self.waited < 3 || asked == 0 || shown < asked {
            return;
        }
        let ms = |from: Instant| from.elapsed().as_secs_f64() * 1000.;
        match self.phase {
            GridPhase::FirstScreen if self.first_shown_ms.is_none() => self.first_shown_ms = Some(ms(self.started)),
            GridPhase::LastScreen if self.last_shown_ms.is_none() => self.last_shown_ms = Some(ms(self.since)),
            _ => (),
        }
    }
    /// Once a frame, before [`Self::frame`]: whether a pass that reads every
    /// photo's header is still running.
    pub fn background(&mut self, busy: bool) {
        if self.phase == GridPhase::Listing {
            return;
        }
        match (busy, self.background_ms) {
            (true, _) => self.background_ms = None,
            (false, None) => self.background_ms = Some(self.started.elapsed().as_secs_f64() * 1000.),
            _ => (),
        }
    }
    /// Once a frame, after it was drawn. `asked` thumbnails are wanted for
    /// the rows in view and `loaded` of them are there; `work_ms` is what
    /// drawing this frame took.
    pub fn frame(&mut self, photos: usize, asked: usize, loaded: usize, work_ms: f64) -> GridAction {
        let now = Instant::now();
        let ms = |from: Instant| now.duration_since(from).as_secs_f64() * 1000.;
        let between = self.last_frame.replace(now).map(ms);
        if self.started.elapsed() > Duration::from_secs(120) {
            self.finish(photos, None, Some("not finished within 120 seconds"));
            return GridAction::Close;
        }
        // What is asked for follows the view a frame later.
        self.waited += 1;
        let filled = self.waited > 3 && asked > 0 && loaded == asked;
        match self.phase {
            GridPhase::Listing if photos > 0 => {
                self.listed_ms = ms(self.started);
                (self.phase, self.waited) = (GridPhase::FirstScreen, 0);
            }
            GridPhase::FirstScreen if filled => {
                (self.first_ms, self.first_tiles) = (ms(self.started), asked);
                (self.phase, self.waited) = (GridPhase::Scrolling, 0);
            }
            GridPhase::Scrolling => {
                self.work.push(work_ms);
                self.interval.extend(between);
                if self.work.len() >= GRID_SCROLL_FRAMES {
                    (self.phase, self.waited, self.since) = (GridPhase::LastScreen, 0, now);
                    return GridAction::End;
                }
                if self.work.len() % 4 == 0 {
                    return GridAction::Row;
                }
            }
            GridPhase::LastScreen if filled => {
                self.finish(photos, Some(ms(self.since)), None);
                return GridAction::Close;
            }
            _ => (),
        }
        GridAction::Wait
    }
    fn finish(&mut self, photos: usize, last_ms: Option<f64>, error: Option<&str>) {
        let spread = |values: &[f64]| {
            let mut sorted = values.to_vec();
            sorted.sort_by(f64::total_cmp);
            let at = |share: f64| sorted.get(((sorted.len() as f64 - 1.) * share).round() as usize).copied();
            serde_json::json!({"median": at(0.5), "p95": at(0.95), "max": at(1.)})
        };
        let record = serde_json::json!({
            "ok": error.is_none(),
            "error": error,
            "photos": photos,
            "listed_ms": self.listed_ms,
            "first_screen_ms": self.first_ms,
            "first_screen_shown_ms": self.first_shown_ms.unwrap_or(self.first_ms),
            "first_screen_thumbnails": self.first_tiles,
            "scroll_frames": self.work.len(),
            "scroll_work_ms": spread(&self.work),
            "scroll_interval_ms": spread(&self.interval),
            "last_screen_ms": last_ms,
            "last_screen_shown_ms": self.last_shown_ms.or(last_ms),
            "background_done_ms": self.background_ms,
            "method": "from the app's start; a screen counts as shown once every thumbnail asked for its rows is a texture; work is the time spent building a frame, interval the time between frames (drawing, texture upload and the display's refresh included)"
        });
        if let Some(parent) = self.output.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&self.output, serde_json::to_vec_pretty(&record).unwrap());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grid_run_goes_through_its_phases_and_writes_its_record() {
        let output = std::env::temp_dir().join(format!("photo-viewer-grid-timing-{}.json", std::process::id()));
        let mut run = GridTiming::new(output.clone());
        assert_eq!(run.frame(0, 0, 0, 1.), GridAction::Wait);
        assert_eq!(run.frame(50, 0, 0, 1.), GridAction::Wait, "listed");
        // The first screen: not before every thumbnail asked for is there.
        for loaded in [0, 6, 12, 12] {
            assert_eq!(run.frame(50, 12, loaded, 1.), GridAction::Wait);
        }
        let actions: Vec<GridAction> = (0..GRID_SCROLL_FRAMES).map(|_| run.frame(50, 12, 6, 2.)).collect();
        assert_eq!(actions.iter().filter(|action| **action == GridAction::Row).count(), GRID_SCROLL_FRAMES / 4 - 1);
        assert_eq!(actions.last(), Some(&GridAction::End));
        for _ in 0..3 {
            assert_eq!(run.frame(50, 12, 12, 1.), GridAction::Wait, "what is asked for follows a frame later");
        }
        assert_eq!(run.frame(50, 12, 12, 1.), GridAction::Close);
        let record: serde_json::Value = serde_json::from_slice(&std::fs::read(&output).unwrap()).unwrap();
        assert_eq!(record["ok"], true);
        assert_eq!((record["photos"].as_u64(), record["first_screen_thumbnails"].as_u64()), (Some(50), Some(12)));
        assert_eq!(record["scroll_work_ms"]["median"], 2.);
        let _ = std::fs::remove_file(output);
    }
}
