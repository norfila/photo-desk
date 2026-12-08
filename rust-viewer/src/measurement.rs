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
