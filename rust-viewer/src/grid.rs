//! The thumbnail grid: the folder's photos as rows of tiles, in place of
//! the one large photo. A tile is the filmstrip's tile (`tile.rs`), so
//! selecting, rating, the badges and the right-click menu are the same.
//!
//! Only the rows in view are laid out, and only their thumbnails are
//! loaded: each time other rows come into view the loader is told the whole
//! range again, which drops what scrolled away. The tiles themselves never
//! ask the loader anything, so a frame costs the same for 50 photos and for
//! 50,000.

use super::*;
use crate::persistence::GRID_TILE;

/// The strip above the tiles: the order and the tile size.
const HEADER: f32 = 40.;
/// Thumbnails kept as textures when the grid is not showing: the filmstrip's
/// tiles and the map's markers.
pub(super) const THUMB_ROOM: usize = 192;

#[derive(Default)]
pub(super) struct GridUi {
    /// The grid was drawn last frame.
    showing: bool,
    /// Tiles in a row, and whole rows in view: what the arrow and page keys
    /// step by.
    columns: usize,
    rows: usize,
    /// The photos whose thumbnails the loader was last asked for: the rows
    /// in view and one more above and below.
    asked: Vec<PathBuf>,
    /// Frames still to draw after a jump: the scroll area moves one frame
    /// after it is told to.
    settling: u8,
}

impl PhotoApp {
    pub(super) fn grid_showing(&self) -> bool {
        self.folder_view == FolderView::Grid && !self.focused && !self.fullscreen
    }
    pub(super) fn grid_canvas(&mut self, ui: &mut egui::Ui, area: Rect) {
        let appeared = !std::mem::replace(&mut self.grid.showing, true);
        let header = Rect::from_min_size(area.min, egui::vec2(area.width(), HEADER));
        ui.scope_builder(egui::UiBuilder::new().max_rect(header.shrink2(egui::vec2(14., 6.))), |ui| self.grid_header(ui));
        let body = Rect::from_min_max(egui::pos2(area.left() + 10., header.bottom()), area.max);
        let count = self.visible.len();
        if count == 0 {
            // No photos here, or none the filter lets through (the filter's
            // own message says so).
            let text = if self.paths.is_empty() { t("grid.empty").to_owned() } else { self.error.clone() };
            ui.painter().text(body.center(), egui::Align2::CENTER_CENTER, text, FontId::proportional(14.), pal().muted);
            self.grid_ask(0..0);
            return;
        }
        let width = self.settings.browsing.tile.clamp(GRID_TILE.0, GRID_TILE.1);
        let tiles = tile::Tiles {
            image: egui::vec2(width, (width / 1.625).round()),
            draggable: false,
            request: false,
            keywords: self.settings.preferences.tile_keywords,
        };
        let tile = tiles.size();
        let scroll_to = std::mem::take(&mut self.scroll_to_current);
        if scroll_to {
            self.grid.settling = 2;
        }
        if self.grid.settling > 0 {
            self.grid.settling -= 1;
            ui.ctx().request_repaint();
        }
        let mut events = tile::TileEvents::default();
        let mut wanted = 0..0;
        ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
            egui::ScrollArea::vertical().id_salt("grid-scroll").auto_shrink(false).show_viewport(ui, |ui, viewport| {
                let room = ui.available_width();
                let columns = ((room / tile.x).floor() as usize).max(1);
                let rows = count.div_ceil(columns);
                // The tiles sit in the middle of the room they have.
                let origin = ui.min_rect().min + egui::vec2(((room - columns as f32 * tile.x) / 2.).floor().max(0.), 4.);
                ui.set_min_size(egui::vec2(room, rows as f32 * tile.y + 8.));
                let place = |index: usize| {
                    Rect::from_min_size(
                        origin + egui::vec2((index % columns) as f32 * tile.x, (index / columns) as f32 * tile.y),
                        tile,
                    )
                };
                if scroll_to {
                    if let Some(index) = self.current.as_ref().and_then(|current| self.visible.iter().position(|path| path == current)) {
                        // Coming to the grid, the shown photo is in the middle;
                        // stepping only scrolls as far as it must. At once:
                        // gliding there would pass, and load, every row on
                        // the way.
                        ui.scroll_to_rect_animation(
                            place(index),
                            appeared.then_some(Align::Center),
                            egui::style::ScrollAnimation::none(),
                        );
                    }
                }
                let top = ((viewport.min.y - 4.) / tile.y).floor().max(0.) as usize;
                let bottom = (((viewport.max.y - 4.) / tile.y).ceil().max(0.) as usize).min(rows);
                let (first, end) = ((top * columns).min(count), (bottom * columns).min(count));
                let shown = self.visible[first..end].to_vec();
                for (index, path) in (first..).zip(&shown) {
                    self.photo_tile(ui, place(index).shrink(3.), path, &tiles, &mut events);
                }
                self.grid.columns = columns;
                self.grid.rows = ((viewport.height() / tile.y).floor() as usize).max(1);
                wanted = first.saturating_sub(columns)..(end + columns).min(count);
            });
        });
        self.grid_ask(wanted);
        self.tile_events(events);
    }
    /// Tells the loader which thumbnails the grid needs now, if they are
    /// not the ones it was told last.
    fn grid_ask(&mut self, wanted: std::ops::Range<usize>) {
        let wanted = &self.visible[wanted];
        if wanted == self.grid.asked.as_slice() {
            return;
        }
        // Those in view are kept, with as many again on either side, so
        // scrolling back a little shows them at once.
        self.thumb_keep = wanted.iter().cloned().collect();
        self.thumb_room = (wanted.len() * 3).max(THUMB_ROOM);
        // The middle of the view first.
        let middle = wanted.len() / 2;
        // Missing too: those that only show the photo's embedded picture.
        let mut missing: Vec<(usize, PathBuf, bool)> = wanted
            .iter()
            .enumerate()
            .filter(|(_, path)| !self.thumbs.contains_key(*path) || self.thumb_quick.contains(*path))
            .map(|(index, path)| (index.abs_diff(middle), path.clone(), !self.thumbs.contains_key(path)))
            .collect();
        missing.sort_by_key(|(distance, ..)| *distance);
        self.loader.request_range(missing.into_iter().map(|(_, path, nothing)| (path, nothing)));
        self.grid.asked = wanted.to_vec();
    }
    /// Each frame the grid is not drawn: its thumbnails are let go.
    pub(super) fn grid_hidden(&mut self) {
        if std::mem::take(&mut self.grid.showing) {
            self.grid.asked.clear();
            self.thumb_keep.clear();
            self.thumb_room = THUMB_ROOM;
            self.loader.request_range([]);
        }
    }
    /// The thumbnails are asked for again (after the loader dropped its work).
    pub(super) fn grid_ask_again(&mut self) {
        self.grid.asked.clear();
    }
    fn grid_header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 6.;
            ui.label(RichText::new(t("sort.title")).size(12.).color(pal().muted));
            let id = Id::unique("grid-sort-menu");
            let open = egui::Popup::is_id_open(ui.ctx(), id);
            let response = bar_chip(ui, "grid-sort", None, self.sort_key().label(), true, open, 160.);
            if response.clicked() {
                egui::Popup::toggle_id(ui.ctx(), id);
            }
            popup_below(id, &response, |ui| {
                popup_style(ui, 200.);
                self.sort_entries(ui);
            });
            let descending = self.settings.browsing.descending;
            let hint = t(if descending { "sort.descending" } else { "sort.ascending" });
            if island_icon(ui, "grid-direction", IslandIcon::Sort(descending), hint, true, false).clicked() {
                self.sort_by(self.sort_key(), !descending);
            }
            if self.sorting.waiting {
                ui.label(RichText::new(t("sort.reading")).size(theme::SMALL).color(pal().muted));
            }
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                let mut width = self.settings.browsing.tile;
                let response = size_slider(ui, &mut width, GRID_TILE).on_hover_text(t("grid.size"));
                if response.changed() {
                    self.settings.browsing.tile = width;
                    self.scroll_to_current = true;
                }
                // Saved once the handle is let go, not at every step of the way.
                if response.drag_stopped() || (response.changed() && !response.dragged()) {
                    self.save_settings();
                }
            });
        });
    }
    /// Up, Down, Page Up and Page Down step by rows while the grid shows.
    /// (Left, Right, Home and End are the commands they always are.)
    pub(super) fn grid_keys(&mut self) {
        if !self.grid_showing() || self.comparing() || self.grid.columns == 0 {
            return;
        }
        let (columns, page) = (self.grid.columns as isize, (self.grid.columns * self.grid.rows) as isize);
        let steps = [
            (egui::Key::ArrowUp, -columns),
            (egui::Key::ArrowDown, columns),
            (egui::Key::PageUp, -page),
            (egui::Key::PageDown, page),
        ];
        for (key, step) in steps {
            let presses = self.ctx.input_mut(|input| input.count_and_consume_key(egui::Modifiers::NONE, key));
            for _ in 0..presses {
                self.grid_step(step);
            }
        }
    }
    /// Moves the selection by `step` tiles, staying in its column at the
    /// first and the last row.
    fn grid_step(&mut self, step: isize) {
        let Some(index) = self.current.as_ref().and_then(|current| self.visible.iter().position(|path| path == current)) else {
            return;
        };
        let (columns, last) = (self.grid.columns.max(1) as isize, self.visible.len() as isize - 1);
        let mut target = index as isize + step;
        while target < 0 {
            target += columns;
        }
        while target > last {
            target -= columns;
        }
        // The last row may be shorter than the column asked for.
        if step > 0 && target <= index as isize && index as isize / columns < last / columns {
            target = last;
        }
        if target != index as isize {
            self.navigate(target - index as isize);
        }
    }
    /// A timed run of the grid (`--measure-grid`): reports this frame and
    /// does what the run asks for next.
    pub(super) fn grid_timing_frame(&mut self, ctx: &Context, work_ms: f64) {
        let Some(timing) = self.grid_timing.as_mut() else {
            return;
        };
        let shown = self.grid.asked.iter().filter(|path| self.thumbs.contains_key(*path)).count();
        let loaded = self.grid.asked.iter().filter(|path| self.thumbs.contains_key(*path) && !self.thumb_quick.contains(*path)).count();
        timing.background(self.review_import_running || self.meta_done < self.meta_total);
        timing.shown(self.grid.asked.len(), shown);
        match timing.frame(self.visible.len(), self.grid.asked.len(), loaded, work_ms) {
            crate::measurement::GridAction::Wait => (),
            crate::measurement::GridAction::Row => self.grid_step(self.grid.columns.max(1) as isize),
            crate::measurement::GridAction::End => {
                let last = self.visible.len() as isize - 1;
                let index = self.current.as_ref().and_then(|current| self.visible.iter().position(|path| path == current)).unwrap_or(0) as isize;
                self.navigate(last - index);
            }
            crate::measurement::GridAction::Close => {
                self.grid_timing = None;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }
    #[cfg(test)]
    pub(super) fn grid_asked(&self) -> &[PathBuf] {
        &self.grid.asked
    }
    #[cfg(test)]
    pub(super) fn grid_columns(&self) -> usize {
        self.grid.columns
    }
}

/// A slider for one value, in the app's colours: a thin track, filled up to
/// a round handle. Dragged or clicked with the mouse, moved with the arrow
/// keys when it has the keyboard.
pub(super) fn size_slider(ui: &mut egui::Ui, value: &mut f32, (low, high): (f32, f32)) -> egui::Response {
    let (rect, mut response) = ui.allocate_exact_size(egui::vec2(140., 28.), Sense::click_and_drag());
    let track = Rect::from_center_size(rect.center(), egui::vec2(rect.width() - 16., 4.));
    let before = *value;
    if let Some(pointer) = response.interact_pointer_pos() {
        let part = ((pointer.x - track.left()) / track.width()).clamp(0., 1.);
        // Steps of 8 points: every step changes how many tiles fit a row
        // only now and then, and the same sizes come back.
        *value = low + ((part * (high - low)) / 8.).round() * 8.;
    }
    if response.has_focus() {
        let step = ui.input(|input| {
            input.num_presses(egui::Key::ArrowRight) as f32 - input.num_presses(egui::Key::ArrowLeft) as f32
        });
        *value += step * 8.;
    }
    *value = value.clamp(low, high);
    if *value != before {
        response.mark_changed();
    }
    let at = egui::pos2(track.left() + (*value - low) / (high - low) * track.width(), track.center().y);
    let painter = ui.painter();
    painter.rect_filled(track, 2., pal().faint);
    painter.rect_filled(Rect::from_min_max(track.min, egui::pos2(at.x, track.max.y)), 2., pal().accent);
    let handle = if response.dragged() || response.hovered() { pal().text_strong } else { pal().text };
    painter.circle_filled(at, 7., handle);
    painter.circle_stroke(at, 7., Stroke::new(1.0_f32, pal().window));
    if response.has_focus() {
        painter.circle_stroke(at, 9.5, Stroke::new(1.0_f32, pal().accent));
    }
    let (shown, label) = (*value as f64, t("grid.size"));
    response.widget_info(|| egui::WidgetInfo::slider(true, shown, label));
    response
}
