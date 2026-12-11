//! The guide lines of a tree, as in digiKam's: siblings hang on one line
//! that runs through their arrows, with a short line to each one's content,
//! and a parent's children hang on a line just under the parent's content.
//! The folder tree and the keyword tree draw them the same way.
//!
//! What a row needs is worked out for the whole list first (`continuing`),
//! because a tree that draws only the rows in view does not see the rows
//! below that decide whether a line runs on.

use crate::theme::pal;
use eframe::egui::{self, Rect, Stroke};

/// The lines' colour: a hairline of the panel.
pub fn stroke() -> Stroke {
    Stroke::new(1.0_f32, pal().tint(40))
}

/// For every row, given each row's depth in tree order (0 for the top):
/// for each level from 1 to the row's depth, whether the line of that level
/// runs on below the row. At the row's own depth that means a sibling
/// follows; at a level above it, a sibling of the row's parent there.
pub fn continuing(depths: &[usize]) -> Vec<Vec<bool>> {
    let mut later: Vec<bool> = Vec::new();
    let mut rows = vec![Vec::new(); depths.len()];
    for (index, &depth) in depths.iter().enumerate().rev() {
        later.resize(depth + 1, false);
        rows[index] = later[1..].to_vec();
        later[depth] = true;
    }
    rows
}

/// Where one tree draws its lines.
pub struct Geometry {
    /// The left edge of the arrows of the rows at depth 0.
    pub left: f32,
    /// How far each level is indented.
    pub indent: f32,
    /// Where, from a row's indented left edge, the middle of its arrow is:
    /// the line of its level runs there.
    pub arrow: f32,
}
impl Geometry {
    /// Where the line of a level runs.
    pub fn line(&self, level: usize) -> f32 {
        self.left + level as f32 * self.indent + self.arrow
    }
}

/// Room left free around a row's arrow where the lines meet it.
const AROUND_ARROW: f32 = 6.;

/// Draws one row's lines. `more` is the row's entry from `continuing`;
/// `branch` says the row has an arrow on its line; `reach` is where the
/// short line to the row's content ends.
pub fn paint(painter: &egui::Painter, row: Rect, geometry: &Geometry, more: &[bool], branch: bool, reach: f32, stroke: Stroke) {
    let depth = more.len();
    let middle = painter.round_to_pixel_center(row.center().y);
    for level in 1..=depth {
        let x = painter.round_to_pixel_center(geometry.line(level));
        let goes_on = more[level - 1];
        if level < depth {
            if goes_on {
                painter.vline(x, row.y_range(), stroke);
            }
        } else if branch {
            // The line stops at the arrow and goes on below it.
            painter.vline(x, row.top()..=middle - AROUND_ARROW, stroke);
            if goes_on {
                painter.vline(x, middle + AROUND_ARROW..=row.bottom(), stroke);
            }
            if reach - (x + AROUND_ARROW) >= 3. {
                painter.hline(x + AROUND_ARROW..=reach, middle, stroke);
            }
        } else {
            let bottom = if goes_on { row.bottom() } else { middle };
            painter.vline(x, row.top()..=bottom, stroke);
            painter.hline(x..=reach, middle, stroke);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_level_has_its_line_one_indent_further() {
        let geometry = Geometry { left: 10., indent: 16., arrow: 8. };
        // Depth 1 runs through the arrows of the rows at depth 1, which
        // sit under the content of their parent at depth 0.
        assert_eq!(geometry.line(1), 34.);
        assert_eq!(geometry.line(2) - geometry.line(1), 16.);
    }

    #[test]
    fn a_line_runs_on_while_more_of_its_level_follows() {
        // A            0
        //   B          1  (C follows)
        //     B1       2  (none follows; B's line goes on for C)
        //   C          1  (last)
        //     C1       2  (C2 follows)
        //     C2       2
        // D            0
        let rows = continuing(&[0, 1, 2, 1, 2, 2, 0]);
        assert_eq!(rows[0], Vec::<bool>::new());
        assert_eq!(rows[1], [true]);
        assert_eq!(rows[2], [true, false]);
        assert_eq!(rows[3], [false]);
        assert_eq!(rows[4], [false, true]);
        assert_eq!(rows[5], [false, false]);
        assert_eq!(rows[6], Vec::<bool>::new());
        // A list that starts deeper than the top, as a search result may.
        assert_eq!(continuing(&[1, 1]), [vec![true], vec![false]]);
        assert!(continuing(&[]).is_empty());
    }
}
