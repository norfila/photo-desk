//! The location editor: the map with, below it, a list of the photos it was
//! opened for and, beside it, the position of the rows that are picked.
//!
//! The list says of each photo whether it has a position. A click on a row
//! takes the map to the photo's place; rows are dragged onto the map to
//! give them one. As everywhere, nothing is written before Apply (see
//! `place.rs`, which keeps what waits).
//!
//! The editor has rows of its own to pick, apart from the selection of the
//! filmstrip and the grid: its list stays as it was opened, whatever the
//! filter shows by now.

use super::*;
use crate::dialogs::{button, primary};
use crate::gps::Position;

const ROW: f32 = 34.;
const LIST_HEIGHT: (f32, f32) = (170., 560.);
const DETAILS_WIDTH: f32 = 316.;
const BUTTONS: f32 = 46.;

pub(super) struct Editor {
    /// The photos the editor was opened for, in the order of the list.
    pub photos: Vec<PathBuf>,
    /// The row that was picked last, and the rows picked beside it.
    pub active: Option<PathBuf>,
    pub picked: Selection,
    /// The active row is to be scrolled into view.
    reveal: bool,
    /// The map is to go to the active row's place; `true`: close up.
    pub go: Option<bool>,
    /// The rows a right-click menu is for.
    menu_targets: Vec<PathBuf>,
    /// Opened from the map (Place… there): closing it goes back to the map.
    from_map: bool,
}

/// What the list says of a photo's position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum RowState {
    /// Its file has not been read yet.
    Reading,
    /// Its file format has no place for a position.
    Format,
    None,
    Has(Position),
    /// A new position that waits for Apply.
    Changed(Position),
    /// Its position is taken away on Apply.
    Removed,
}
impl RowState {
    pub fn position(self) -> Option<Position> {
        match self {
            Self::Has(position) | Self::Changed(position) => Some(position),
            _ => None,
        }
    }
    fn waits(self) -> bool {
        matches!(self, Self::Changed(_) | Self::Removed)
    }
}

/// What was done to the rows of one frame.
#[derive(Default)]
struct RowEvents {
    clicked: Option<(PathBuf, Click)>,
    close_up: bool,
    secondary: Option<PathBuf>,
    drag_from: Option<PathBuf>,
    ask: Option<place::Ask>,
}

impl PhotoApp {
    /// The editor is open and on screen.
    pub(super) fn location_editing(&self) -> bool {
        self.place.editor.is_some() && self.map_showing()
    }
    /// The row the editor's keyboard and map are on.
    pub(super) fn location_active(&self) -> Option<&PathBuf> {
        self.place.editor.as_ref().filter(|_| self.map_showing())?.active.as_ref()
    }
    /// The rows a position goes to.
    pub(super) fn location_targets(&self) -> Vec<PathBuf> {
        self.place.editor.as_ref().map_or_else(Vec::new, |editor| editor.picked.selected(&editor.photos, editor.active.as_ref()))
    }
    pub(super) fn row_state(&self, path: &Path) -> RowState {
        match self.place.pending.get(path) {
            Some(Some(position)) => RowState::Changed(*position),
            Some(None) => RowState::Removed,
            None if review_xmp::storage(path) == Storage::LibraryOnly => RowState::Format,
            None => match self.metadata.get(path) {
                None => RowState::Reading,
                Some(metadata) => place::position_in(metadata).map_or(RowState::None, RowState::Has),
            },
        }
    }

    /// Open the editor for `asked`, or for the selection. Several photos
    /// are the list. One photo comes with all the photos shown, so that the
    /// next one is a click away; the map goes to it.
    pub(super) fn open_location_editor(&mut self, asked: Vec<PathBuf>) {
        let asked = if asked.is_empty() { self.keyword_targets() } else { asked };
        if asked.len() > 1 {
            self.edit_locations_of(asked);
        } else {
            let active = asked.first().cloned().or_else(|| self.current.clone()).or_else(|| self.visible.first().cloned());
            self.start_location_editor(self.visible.clone(), active, Some(true));
        }
    }
    /// The location editor with just these photos, also with one: Place…
    /// on the map opens it with the photos that have no position.
    pub(super) fn edit_locations_of(&mut self, photos: Vec<PathBuf>) {
        let active = self.current.clone().filter(|current| photos.contains(current)).or_else(|| photos.first().cloned());
        self.start_location_editor(photos, active, None);
    }
    fn start_location_editor(&mut self, photos: Vec<PathBuf>, active: Option<PathBuf>, go: Option<bool>) {
        if photos.is_empty() {
            self.notice(t("keywords.no_photo"));
            return;
        }
        let from_map = self.map_showing();
        self.show_folder_view(FolderView::Map);
        self.place.editor = Some(Editor { photos, active, picked: Selection::default(), reveal: true, go, menu_targets: Vec::new(), from_map });
        self.map_refit();
    }
    /// Close, as the button and Escape do: what waits is asked about first.
    pub(super) fn close_location_editor(&mut self) {
        if self.positions_wait() {
            self.place.ask = Some(place::After::Leave);
        } else {
            self.leave_location_editor();
        }
    }
    pub(super) fn leave_location_editor(&mut self) {
        if let Some(editor) = self.place.editor.take() {
            self.map_refit();
            if self.folder_view == FolderView::Map && !editor.from_map {
                self.folder_view = self.home;
                self.scroll_to_current = true;
            }
        }
    }
    /// Each frame: another view was chosen, so the editor is over. What
    /// waits keeps waiting, as it does on the map.
    pub(super) fn location_editor_frame(&mut self) {
        if self.place.editor.is_some() && !self.map_showing() {
            self.place.editor = None;
            self.map_refit();
        }
    }
    /// Photos that left the folder leave the list.
    pub(super) fn location_rows_gone(&mut self, gone: &HashSet<PathBuf>) {
        if let Some(editor) = &mut self.place.editor {
            editor.photos.retain(|photo| !gone.contains(photo));
            editor.picked.retain(&editor.photos);
            if editor.active.as_ref().is_some_and(|active| gone.contains(active)) {
                editor.active = editor.photos.first().cloned();
            }
        }
    }
    /// A marker was clicked on the map: its photo's row is the picked one.
    pub(super) fn location_pick(&mut self, path: PathBuf) {
        if let Some(editor) = &mut self.place.editor {
            editor.picked.clear();
            editor.active = Some(path);
            editor.reveal = true;
        }
    }
    fn location_step(&mut self, to: impl Fn(usize, usize) -> usize) {
        let Some(editor) = &mut self.place.editor else {
            return;
        };
        if editor.photos.is_empty() {
            return;
        }
        let at = editor.active.as_ref().and_then(|active| editor.photos.iter().position(|photo| photo == active));
        let next = at.map_or(0, |at| to(at, editor.photos.len() - 1));
        editor.picked.clear();
        editor.active = Some(editor.photos[next].clone());
        editor.reveal = true;
        editor.go = Some(false);
    }
    /// Up and Down walk the list.
    pub(super) fn location_keys(&mut self) {
        if !self.location_editing() {
            return;
        }
        let (up, down) = self.ctx.input_mut(|input| {
            (
                input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
            )
        });
        if up {
            self.location_step(|at, _| at.saturating_sub(1));
        }
        if down {
            self.location_step(|at, last| (at + 1).min(last));
        }
    }
    /// A command while the editor is open. `true`: it runs as always. The
    /// editor answers the keys that walk and select with its own rows, and
    /// leaves alone what belongs to a photo that is not on screen.
    pub(super) fn location_command(&mut self, command: Command) -> bool {
        match command {
            Command::NextPhoto => self.location_step(|at, last| (at + 1).min(last)),
            Command::PreviousPhoto => self.location_step(|at, _| at.saturating_sub(1)),
            Command::FirstPhoto => self.location_step(|_, _| 0),
            Command::LastPhoto => self.location_step(|_, last| last),
            Command::SelectAll => {
                if let Some(editor) = &mut self.place.editor {
                    editor.picked.select_all(&editor.photos);
                }
            }
            Command::SelectNone => {
                if let Some(editor) = &mut self.place.editor {
                    editor.picked.clear();
                }
            }
            Command::Exit | Command::Location => self.close_location_editor(),
            Command::Grid
            | Command::Photo
            | Command::Statistics
            | Command::Map
            | Command::WindowFullscreen
            | Command::OpenImages
            | Command::OpenFolder
            | Command::Export
            | Command::Preferences
            | Command::Help => return true,
            _ => {}
        }
        false
    }

    /// The list of photos, below the map, with Apply and Close under it.
    pub(super) fn location_list(&mut self, root: &mut egui::Ui) {
        // Taken out while it is drawn, so that the rows can ask the rest of
        // the program for thumbnails and positions.
        let Some(mut editor) = self.place.editor.take() else {
            return;
        };
        self.ensure_index();
        let tallest = LIST_HEIGHT.1.min(root.ctx().content_rect().height() * 0.5).max(LIST_HEIGHT.0);
        let mut events = RowEvents::default();
        let (mut apply, mut discard, mut close) = (false, false, false);
        egui::Panel::bottom("location-list")
            .default_size(270.)
            .size_range(LIST_HEIGHT.0..=tallest)
            .resizable(true)
            .frame(egui::Frame::new().fill(pal().window).inner_margin(panel_padding(12, 8, PanelEdge::Top)))
            .show(root, |ui| {
                let all = ui.available_rect_before_wrap();
                let below = Rect::from_min_max(egui::pos2(all.left(), all.bottom() - BUTTONS), all.max);
                let list = Rect::from_min_max(all.min, egui::pos2(all.right(), below.top()));
                ui.scope_builder(egui::UiBuilder::new().max_rect(list), |ui| self.location_rows(ui, &mut editor, &mut events));

                let states: Vec<RowState> = editor.photos.iter().map(|photo| self.row_state(photo)).collect();
                let unplaced = states.iter().filter(|state| matches!(state, RowState::None | RowState::Removed)).count();
                let waiting = self.place.pending.len();
                ui.scope_builder(egui::UiBuilder::new().max_rect(below.shrink2(egui::vec2(4., 0.))).layout(egui::Layout::right_to_left(Align::Center)), |ui| {
                    if ui.add(button(t("position.close"))).on_hover_text(t("position.close_hint")).clicked() {
                        close = true;
                    }
                    if ui.add_enabled(waiting > 0, primary(ui, t("position.apply"))).on_hover_text(t("position.apply_hint")).clicked() {
                        apply = true;
                    }
                    if ui.add_enabled(waiting > 0, button(t("position.discard"))).on_hover_text(t("position.discard_hint")).clicked() {
                        discard = true;
                    }
                    ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 14.;
                        ui.label(RichText::new(tn("position.listed", editor.photos.len())).size(12.));
                        if unplaced > 0 {
                            ui.label(RichText::new(tn("position.unplaced", unplaced)).size(12.).color(pal().muted));
                        }
                        if waiting > 0 {
                            ui.label(RichText::new(tn("position.pending", waiting)).size(12.).color(theme::pending()));
                        }
                    });
                });
            });

        if let Some((path, click)) = events.clicked {
            let active = editor.picked.click(&editor.photos, editor.active.as_ref(), &path, click);
            editor.active = Some(active);
            editor.go = Some(events.close_up);
        }
        if let Some(path) = events.secondary {
            let active = editor.picked.secondary_click(editor.active.as_ref(), &path);
            editor.menu_targets = editor.picked.selected(&editor.photos, Some(&active));
            editor.active = Some(active);
        }
        if let Some(path) = events.drag_from {
            // A picked row takes the other picked rows along.
            let picked = editor.picked.selected(&editor.photos, editor.active.as_ref());
            self.place.dragged = Some(if picked.contains(&path) { picked } else { vec![path] });
        }
        let menu_targets = editor.menu_targets.clone();
        self.place.editor = Some(editor);
        if let Some(ask) = events.ask {
            self.coordinates_asked(ask, &menu_targets);
        }
        if apply {
            self.apply_positions();
        }
        if discard {
            self.discard_positions();
        }
        if close {
            self.close_location_editor();
        }
    }

    /// The column titles and the rows.
    fn location_rows(&mut self, ui: &mut egui::Ui, editor: &mut Editor, events: &mut RowEvents) {
        // Thumbnail, pin, name (what is left), date, latitude, longitude, altitude, state.
        let fixed = [56., 0., 150., 104., 104., 76., 190.];
        let name = (ui.available_width() - fixed.iter().sum::<f32>() - 16.).max(120.);
        let widths = [fixed[0], name, fixed[2], fixed[3], fixed[4], fixed[5], fixed[6]];
        let lefts: Vec<f32> = widths.iter().scan(8., |left, width| {
            let at = *left;
            *left += width;
            Some(at)
        }).collect();
        let (header, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 22.), Sense::hover());
        let titles = ["", t("position.list_name"), t("position.list_date"), t("position.latitude"), t("position.longitude"), t("position.altitude"), t("position.list_state")];
        for (title, left) in titles.iter().zip(&lefts) {
            ui.painter().text(egui::pos2(header.left() + left, header.center().y), egui::Align2::LEFT_CENTER, *title, FontId::proportional(theme::TINY), pal().muted);
        }
        ui.painter().hline(header.x_range(), header.bottom(), Stroke::new(1.0_f32, pal().faint));
        ui.spacing_mut().item_spacing.y = 0.;
        let count = editor.photos.len();
        let reveal = std::mem::take(&mut editor.reveal);
        egui::ScrollArea::vertical().id_salt("location-rows").auto_shrink(false).show_viewport(ui, |ui, viewport| {
            let origin = ui.min_rect().min;
            let width = ui.available_width();
            ui.set_min_size(egui::vec2(width, count as f32 * ROW));
            let row_rect = |index: usize| Rect::from_min_size(origin + egui::vec2(0., index as f32 * ROW), egui::vec2(width, ROW));
            if reveal {
                if let Some(index) = editor.active.as_ref().and_then(|active| editor.photos.iter().position(|photo| photo == active)) {
                    ui.scroll_to_rect(row_rect(index), None);
                }
            }
            let first = (viewport.min.y / ROW).floor().max(0.) as usize;
            let end = ((viewport.max.y / ROW).ceil() as usize + 1).min(count);
            for index in first..end {
                let path = editor.photos[index].clone();
                self.location_row(ui, row_rect(index), &path, editor, &lefts, &widths, events);
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn location_row(&mut self, ui: &mut egui::Ui, rect: Rect, path: &Path, editor: &Editor, lefts: &[f32], widths: &[f32], events: &mut RowEvents) {
        let response = ui.interact(rect, Id::unique(("location-row", path)), Sense::click_and_drag());
        let active = editor.active.as_deref() == Some(path);
        let picked = active || editor.picked.contains(path);
        let fill = if picked {
            pal().accent_tint(if active { 46 } else { 30 })
        } else if response.hovered() {
            pal().tint(16)
        } else {
            Color32::TRANSPARENT
        };
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect.shrink2(egui::vec2(0., 1.)), 5., fill);
        let state = self.row_state(path);
        let column = |index: usize| Rect::from_min_size(egui::pos2(rect.left() + lefts[index], rect.top()), egui::vec2(widths[index] - 8., ROW));

        // The photo, small, and a pin when it has a position.
        let thumb = Rect::from_center_size(egui::pos2(column(0).left() + 16., rect.center().y), egui::vec2(34., 26.));
        painter.rect_filled(thumb, 2., pal().well);
        if let Some((texture, size)) = self.ensure_thumb(path) {
            let scale = (thumb.width() / size.x).min(thumb.height() / size.y);
            painter.image(texture, Rect::from_center_size(thumb.center(), size * scale), Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.)), theme::NO_TINT);
        }
        if state.position().is_some() {
            let pin = Rect::from_center_size(egui::pos2(thumb.right() + 11., rect.center().y), Vec2::splat(GPS_BADGE_SIZE));
            paint_gps_badge(&painter, pin, if state.waits() { theme::MARKER_PENDING } else { theme::BADGE_PIN });
        }
        let text = |index: usize, value: String, color: Color32| {
            let room = column(index);
            let mut job = egui::text::LayoutJob::simple_singleline(value, FontId::proportional(12.5), color);
            job.wrap = egui::text::TextWrapping::truncate_at_width(room.width().max(10.));
            let galley = painter.layout_job(job);
            painter.galley(egui::pos2(room.left(), rect.center().y - galley.size().y / 2.), galley, color);
        };
        text(1, file_name(path), pal().text);
        let taken = self.metadata.get(path).and_then(|metadata| metadata.get("captured_at"));
        if let Some(taken) = taken {
            text(2, crate::filters::value_label("captured_at", taken), pal().text_soft);
        }
        let place = if state.waits() { theme::pending() } else { pal().text };
        match state.position() {
            Some(position) => {
                text(3, format!("{:.6}", position.latitude()), place);
                text(4, format!("{:.6}", position.longitude()), place);
                if let Some(metres) = position.altitude() {
                    text(5, crate::gps::altitude_text(metres), place);
                }
            }
            None => {
                text(3, "–".into(), pal().disabled);
                text(4, "–".into(), pal().disabled);
            }
        }
        let (label, color) = match state {
            RowState::Reading => (t("position.state_reading"), pal().muted),
            RowState::Format => (t("position.state_format"), pal().muted),
            RowState::None => (t("position.none"), pal().muted),
            RowState::Has(_) => ("", pal().muted),
            RowState::Changed(_) => (t("position.state_changed"), theme::pending()),
            RowState::Removed => (t("position.state_removed"), theme::pending()),
        };
        text(6, label.to_owned(), color);

        let held = ui.input(|input| input.modifiers);
        let click = Click { ctrl: held.ctrl || held.command, shift: held.shift };
        if response.double_clicked() && click == Click::default() {
            events.close_up = true;
        }
        if response.clicked() || response.double_clicked() {
            events.clicked = Some((path.to_path_buf(), click));
        }
        if response.drag_started() {
            events.drag_from = Some(path.to_path_buf());
        }
        if response.secondary_clicked() {
            events.secondary = Some(path.to_path_buf());
        }
        let name = file_name(path);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
        response.context_menu(|ui| {
            ui.set_min_width(220.);
            let targets = if editor.menu_targets.is_empty() { vec![path.to_path_buf()] } else { editor.menu_targets.clone() };
            if let Some(clicked) = targets.iter().find(|photo| photo.as_path() == path).or(targets.first()) {
                events.ask = self.coordinates_menu(ui, clicked, &targets).or(events.ask.take());
            }
        });
    }

    /// Beside the map: the active row's photo, and the position of the
    /// picked rows to read and to type.
    pub(super) fn location_details(&mut self, root: &mut egui::Ui) {
        let active = self.location_active().cloned();
        egui::Panel::right("location-details")
            .exact_size(DETAILS_WIDTH)
            .resizable(false)
            .frame(egui::Frame::new().fill(pal().raised).inner_margin(panel_padding(16, 14, PanelEdge::Left)))
            .show(root, |ui| {
                ui.label(RichText::new(t("position.editor_title")).size(14.).strong());
                ui.add_space(8.);
                let (frame, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 172.), Sense::hover());
                ui.painter().rect_filled(frame, 4., pal().well);
                if let Some(path) = &active {
                    if let Some((texture, size)) = self.ensure_thumb(path) {
                        let room = frame.shrink(4.);
                        let scale = (room.width() / size.x).min(room.height() / size.y);
                        ui.painter().image(texture, Rect::from_center_size(room.center(), size * scale), Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.)), theme::NO_TINT);
                    }
                    ui.add_space(6.);
                    ui.add(egui::Label::new(RichText::new(file_name(path)).size(12.).strong()).truncate());
                    if let Some(taken) = self.metadata.get(path).and_then(|metadata| metadata.get("captured_at")) {
                        ui.label(RichText::new(crate::filters::value_label("captured_at", taken)).size(theme::SMALL).color(pal().muted));
                    }
                }
                ui.add_space(10.);
                egui::ScrollArea::vertical().id_salt("location-details-scroll").auto_shrink(false).show(ui, |ui| self.location_tab(ui));
            });
    }

    #[cfg(test)]
    pub(super) fn location_rows_listed(&self) -> Vec<String> {
        self.place.editor.as_ref().map_or_else(Vec::new, |editor| editor.photos.iter().map(|photo| file_name(photo)).collect())
    }
}
