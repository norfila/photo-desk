//! The guide lines of a tree: one thin upright line for each level a row is
//! inside of, under the icon of the folder or keyword it belongs to. They run
//! through without a break, because nothing else sits on them: what opens a
//! row is at its right edge. The folder tree and the keyword tree draw them
//! the same way.

use crate::theme::pal;
use eframe::egui::{self, Rect, Stroke, emath::GuiRounding as _};

/// How far each level is indented.
pub const INDENT: f32 = 18.;
/// The room for a row's arrow, at its right edge.
pub const ARROW: f32 = 24.;

/// Draws one row's lines: `depth` of them, the first at `x` and each next one
/// an indent further.
pub fn paint(painter: &egui::Painter, row: Rect, x: f32, depth: usize) {
    let stroke = Stroke::new(1.0_f32, pal().tint(26));
    // From pixel to pixel, so that the lines of two rows meet without lying
    // over each other when a row's height is no whole number of them.
    let scale = painter.pixels_per_point();
    let height = row.top().round_to_pixels(scale)..=row.bottom().round_to_pixels(scale);
    for level in 0..depth {
        painter.vline(painter.round_to_pixel_center(x + level as f32 * INDENT), height.clone(), stroke);
    }
}

/// Where a row's arrow is: at the right edge, as high as the row.
pub fn arrow(row: Rect) -> Rect {
    Rect::from_min_max(egui::pos2(row.right() - ARROW, row.top()), row.max)
}
