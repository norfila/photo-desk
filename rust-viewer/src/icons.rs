//! The app's icons: Tabler icons (MIT licence) as a small font compiled into
//! the program. `assets/icons/icons.txt` lists the icons the font holds, and
//! `scripts/subset-icons.py` builds it and prints these code points.
use std::sync::Arc;

use eframe::egui::{self, Color32, FontFamily, FontId, Pos2};

const FAMILY: &str = "icons";
static FONT: &[u8] = include_bytes!("../assets/icons/tabler-icons-subset.ttf");

pub const ARROW_LEFT: char = '\u{ea19}';
pub const CHEVRON_LEFT: char = '\u{ea60}';
pub const CHEVRON_RIGHT: char = '\u{ea61}';
pub const CHEVRON_DOWN: char = '\u{ea5f}';
pub const MINUS: char = '\u{eaf2}';
pub const PLUS: char = '\u{eb0b}';
pub const ROTATE_CLOCKWISE: char = '\u{eb15}';
pub const INFO_CIRCLE: char = '\u{eac5}';
pub const MAXIMIZE: char = '\u{eaea}';
pub const MINIMIZE: char = '\u{eaf1}';
pub const PINNED: char = '\u{ed60}';
pub const PLAYER_PLAY: char = '\u{ed46}';
pub const PLAYER_PAUSE: char = '\u{ed45}';
pub const FILTER: char = '\u{eaa5}';
pub const CHECK: char = '\u{ea5e}';
pub const TRASH: char = '\u{eb41}';
pub const PENCIL: char = '\u{eb04}';
pub const COLUMNS_2: char = '\u{f6d5}';
pub const ARROWS_EXCHANGE: char = '\u{f1f4}';
pub const ARROW_BAR_TO_LEFT: char = '\u{ec89}';
pub const LOCK: char = '\u{eae2}';
pub const LOCK_OPEN: char = '\u{eae1}';
pub const CHART_BAR: char = '\u{ea59}';
pub const MAP_PIN: char = '\u{eae8}';
pub const PHOTO: char = '\u{eb0a}';
pub const LAYOUT_GRID: char = '\u{edba}';
pub const FOLDER: char = '\u{eaad}';
pub const FOLDER_PLUS: char = '\u{eaab}';
pub const SORT_ASCENDING: char = '\u{eb26}';
pub const SORT_DESCENDING: char = '\u{eb27}';
pub const LAYOUT_SIDEBAR: char = '\u{eada}';
pub const SUBTASK: char = '\u{ec9f}';
pub const TAG_PLUS: char = '\u{10097}';
pub const SETTINGS: char = '\u{eb20}';
pub const HISTORY: char = '\u{ebea}';
pub const FILE_EXPORT: char = '\u{ede9}';
pub const ARROW_BACK_UP: char = '\u{eb77}';
pub const SELECT_ALL: char = '\u{f9f7}';
pub const DESELECT: char = '\u{f9f3}';
pub const COPY: char = '\u{ea7a}';
pub const FOLDER_SYMLINK: char = '\u{f91b}';
pub const EXTERNAL_LINK: char = '\u{ea99}';
pub const KEYBOARD: char = '\u{ebd6}';
pub const ROTATE: char = '\u{eb16}';
pub const CURRENT_LOCATION: char = '\u{ecef}';
pub const LIST_DETAILS: char = '\u{ef40}';
pub const CLIPBOARD: char = '\u{ea6f}';
pub const STACK_2: char = '\u{eef7}';
pub const ZOOM_SCAN: char = '\u{fcb0}';
pub const X: char = '\u{eb55}';

/// Every icon above, for the check that the font holds it.
#[cfg(test)]
pub const ALL: &[char] = &[
    ARROW_LEFT, CHEVRON_LEFT, CHEVRON_RIGHT, CHEVRON_DOWN, MINUS, PLUS, ROTATE_CLOCKWISE, INFO_CIRCLE,
    MAXIMIZE, MINIMIZE, PINNED, PLAYER_PLAY, PLAYER_PAUSE, FILTER, CHECK, TRASH, PENCIL,
    COLUMNS_2, ARROWS_EXCHANGE, ARROW_BAR_TO_LEFT, LOCK, LOCK_OPEN, CHART_BAR, MAP_PIN, PHOTO,
    LAYOUT_GRID, FOLDER, FOLDER_PLUS, SORT_ASCENDING, SORT_DESCENDING, LAYOUT_SIDEBAR, SUBTASK, TAG_PLUS,
    SETTINGS, HISTORY, FILE_EXPORT, ARROW_BACK_UP, SELECT_ALL, DESELECT, COPY, FOLDER_SYMLINK, EXTERNAL_LINK,
    KEYBOARD, ROTATE, CURRENT_LOCATION, LIST_DETAILS, CLIPBOARD, STACK_2, ZOOM_SCAN, X,
];

/// Make the icon font known to egui under its own family.
pub fn install(fonts: &mut egui::FontDefinitions) {
    fonts.font_data.insert(FAMILY.into(), Arc::new(egui::FontData::from_static(FONT)));
    fonts.families.insert(FontFamily::Name(FAMILY.into()), vec![FAMILY.into()]);
}

/// The size icons are drawn at, in points. The icons are designed on a grid
/// of 24, so at 150 % scaling every line of them falls on whole pixels.
pub const SIZE: f32 = 16.;

/// The icon font at `size` points. An icon's drawing is about three quarters
/// of that across, with a line a twelfth of it wide.
pub fn font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(FAMILY.into()))
}

/// Draw `icon` with the middle of its design square on `center`.
pub fn paint(painter: &egui::Painter, center: Pos2, icon: char, size: f32, color: Color32) {
    // A row of text is taller than the icons' square and does not hold it in
    // its middle. A circle that fills the square shows where the middle is.
    // Across, egui starts every outline at the left edge of its glyph, so a
    // narrow icon (an arrow) is centred on its own width.
    let reference = painter.layout_no_wrap(INFO_CIRCLE.to_string(), font(size), color);
    let galley = painter.layout_no_wrap(icon.to_string(), font(size), color);
    let middle = egui::vec2(galley.mesh_bounds.center().x, reference.mesh_bounds.center().y);
    painter.galley(center - middle, galley, color);
}

/// An open folder, in the shape and line of the font's `FOLDER`. It is drawn
/// here because the font does not hold it.
pub fn paint_open_folder(painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let scale = size / 24.;
    let at = |&(x, y): &(f32, f32)| center + egui::vec2(x - 12., y - 12.) * scale;
    let stroke = egui::Stroke::new(2. * scale, color);
    let back = [(19., 8.5), (19., 8.), (18.4, 6.6), (17., 6.), (10., 6.), (7., 3.), (4.9, 3.), (3.6, 3.6), (3., 5.), (3., 16.5), (3.6, 18.4), (5., 19.)];
    let front = [(5., 19.), (7.8, 11.6), (8.7, 11.), (21., 11.), (21.8, 11.4), (22., 12.2), (21., 17.4), (20.3, 18.6), (19., 19.)];
    painter.add(egui::Shape::line(back.iter().map(at).collect(), stroke));
    painter.add(egui::Shape::closed_line(front.iter().map(at).collect(), stroke));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_font_holds_every_icon_the_program_names() {
        let ctx = egui::Context::default();
        let mut fonts = egui::FontDefinitions::default();
        install(&mut fonts);
        ctx.set_fonts(fonts);
        let _ = ctx.run_ui(egui::RawInput::default(), |_| {});
        for &icon in ALL {
            assert!(
                ctx.fonts_mut(|f| f.has_glyph(&font(18.), icon)),
                "U+{:04X} is not in assets/icons/tabler-icons-subset.ttf",
                icon as u32
            );
        }
        let listed = include_str!("../assets/icons/icons.txt")
            .lines()
            .filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
            .count();
        assert_eq!(listed, ALL.len(), "icons.txt and icons.rs name the same number of icons");
    }
}
