//! When the window draws again without being asked to.
//!
//! A drawing shows what has changed, and there is none while nothing does.
//! Input asks for one, and so do other threads that have a result. What is
//! left is time: a notice that goes away, the next photo of a slideshow. This
//! says when the next of these is due, and that nothing is while the window
//! rests.

use super::*;
use std::sync::Mutex;

/// The Windows version has drawn ten times a second from the start, and
/// photos that Explorer hands over are only found that way.
pub(super) const RESTS: bool = !cfg!(windows);
/// How long the window goes on looking after the last thing that happened.
/// Some parts show it a moment later: the charts are counted at most twice a
/// second, and the filter's suggestions while photos are read.
pub(super) const SETTLES_IN: Duration = Duration::from_secs(1);
/// How often it looks until then, and while something is typed.
const LOOKS_EVERY: Duration = Duration::from_millis(100);
/// How long the pointer stays over a fullscreen photo once it is still.
pub(super) const POINTER_STAYS: Duration = Duration::from_secs(2);

/// When something last asked for a drawing at once: input, a movement on
/// screen, or another thread with a result. A request for later does not
/// count, such as the one of a text cursor that blinks.
#[derive(Clone)]
pub(super) struct Stirred(Arc<Mutex<Instant>>);
impl Stirred {
    pub(super) fn watch(ctx: &Context) -> Self {
        let stirred = Self(Arc::new(Mutex::new(Instant::now())));
        if RESTS {
            let seen = stirred.clone();
            ctx.set_repaint_observer(move |request| {
                if request.delay.is_zero() {
                    seen.set(Instant::now());
                }
            });
        }
        stirred
    }
    pub(super) fn set(&self, at: Instant) {
        *self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = at;
    }
    pub(super) fn at(&self) -> Instant {
        *self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl PhotoApp {
    /// How long from now the window is to be drawn again by itself, or
    /// `None`: it rests until something happens.
    pub(super) fn next_look(&self, ctx: &Context) -> Option<Duration> {
        let moves = !self.movie_paused && self.image.as_ref().is_some_and(|image| image.frames.len() > 1);
        // The app's own checks and timed runs go from drawing to drawing.
        let timed = self.capture.is_some() || self.measurement.is_some();
        if !RESTS || timed || self.grid_timing.is_some() {
            return Some(if moves {
                Duration::from_millis(10)
            } else if timed || self.preview_due.is_some() || self.current.is_some() && self.image.is_none() {
                Duration::from_millis(8)
            } else if self.grid_timing.is_some() {
                Duration::ZERO
            } else {
                LOOKS_EVERY
            });
        }
        let now = Instant::now();
        let left = |until: Instant| Some(until.saturating_duration_since(now)).filter(|left| !left.is_zero());
        // What became due during this drawing is seen to in the next one.
        let due = |at: Instant| Some(left(at).unwrap_or(Duration::from_millis(1)));
        // What was typed for a position counts only when its field was seen
        // just before.
        let going_on = self.typing_position() || left(self.stirred.at() + SETTLES_IN).is_some();
        [
            going_on.then_some(LOOKS_EVERY),
            (moves && self.photo_in_sight()).then_some(self.movie_due).and_then(due),
            self.preview_due.and_then(due),
            // A photo still being loaded asks for a drawing when it is there.
            (self.slideshow && self.image.is_some()).then_some(self.slide_due).and_then(due),
            left(self.message_until),
            self.fullscreen.then_some(self.pointer_at + POINTER_STAYS).and_then(left),
            self.chrome.hides_in(ctx.input(|input| input.time)).map(Duration::from_secs_f64),
        ]
        .into_iter()
        .flatten()
        .min()
    }
    /// The shown photo is on the screen as a picture, not only as a tile.
    fn photo_in_sight(&self) -> bool {
        !self.location_embedded()
            && match self.folder_view {
                _ if self.focused => true,
                FolderView::Photo => true,
                // Large in the panel of a place that is open.
                FolderView::Map => self.place_position().is_some(),
                FolderView::Grid | FolderView::Statistics => false,
            }
    }
}
