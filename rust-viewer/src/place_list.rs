//! The location editor, in a window of its own: a map with, below it, a
//! list of the photos it was opened for and, beside it, the position of
//! the rows that are picked. The main window goes on as without it, so
//! photos can be looked through there and dragged over (asked for on
//! 2026-12-13). Where no second window can be had (tests, verification
//! runs) it takes the main window's place under the top bar instead.
//!
//! The list says of each photo whether it has a position. A click on a row
//! takes the map to the photo's place; rows are dragged onto the map to
//! give them one. As everywhere, nothing is written before Apply (see
//! `place.rs`, which keeps what waits).
//!
//! The editor has rows of its own to pick, apart from the selection of the
//! filmstrip and the grid: its list stays as it was opened, whatever the
//! filter shows by now.

use super::caption_bar::{OWN_FRAME, STRIP};
use super::*;
use crate::dialogs::{button, primary};
use crate::gps::Position;

const ROW: f32 = 34.;
const LIST_HEIGHT: (f32, f32) = (150., 560.);
/// The height the map keeps, however far the list is pulled up: its buttons
/// fit there and, under them, two lines that say whose map it is, also in a
/// font with tall letters such as Windows'.
pub(super) const MAP_LOWEST: f32 = 200.;
const DETAILS_WIDTH: f32 = 316.;
/// The bar above the map (what can be done) and the one under the list
/// (Discard, Apply, Close).
const BAR: f32 = 48.;
/// Between the counts in a bar.
const BAR_GAP: f32 = 14.;
/// The editor's window as it opens, and at its smallest.
const WINDOW: Vec2 = egui::vec2(1180., 780.);
const WINDOW_SMALLEST: Vec2 = egui::vec2(860., 560.);

/// When a photo was taken, with the time of day: photos that a position
/// is passed between lie minutes apart ("2026:11:06 13:23:05" in the
/// photos' details, also with dashes in the date).
pub(super) fn taken_label(taken: &str) -> String {
    let date = crate::filters::value_label("captured_at", taken);
    let digits = |from: usize| taken.get(from..from + 2).filter(|part| part.bytes().all(|byte| byte.is_ascii_digit()));
    match (digits(11), taken.get(13..14), digits(14)) {
        (Some(hour), Some(":"), Some(minute)) => format!("{date}  {hour}:{minute}"),
        _ => date,
    }
}
pub(super) fn editor_viewport() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("location-editor")
}
/// A square button with an icon, for the bar above the map.
fn icon_button(ui: &mut egui::Ui, icon: char, hint: &str, enabled: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(34., 30.), if enabled { Sense::click() } else { Sense::hover() });
    let look = if enabled && response.hovered() { ui.visuals().widgets.hovered } else { ui.visuals().widgets.inactive };
    ui.painter().rect_filled(rect, look.corner_radius, look.weak_bg_fill);
    ui.painter().rect_stroke(rect, look.corner_radius, look.bg_stroke, egui::StrokeKind::Inside);
    icons::paint(ui.painter(), rect.center(), icon, 16., if enabled { pal().text } else { pal().disabled });
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, hint));
    response.on_hover_text(hint).on_disabled_hover_text(hint).clicked()
}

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
    /// The button at the end of a row with a proposal was pressed; `true`:
    /// the proposal was left out and is taken after all.
    judged: Option<(PathBuf, bool)>,
}

impl PhotoApp {
    /// The editor is open and it is the editor that is being drawn or asked.
    /// In its own window that is only inside `as_editor`: the main window
    /// goes on as without it.
    pub(super) fn location_editing(&self) -> bool {
        self.place.editor.is_some() && (self.place.drawing || self.place.embedded)
    }
    /// The editor takes the main window's place (see `PlaceUi::embedded`).
    pub(super) fn location_embedded(&self) -> bool {
        self.place.editor.is_some() && self.place.embedded
    }
    /// The editor's own window is the one in front.
    #[cfg(target_os = "macos")]
    pub(super) fn editor_in_front(&self) -> bool {
        self.place.editor.is_some() && !self.place.embedded && self.ctx.input_for(editor_viewport(), |input| input.viewport().focused) == Some(true)
    }
    /// Runs `work` as the editor: with the editor's own map in place of
    /// the Map view's, and with `location_editing` saying so.
    pub(super) fn as_editor<R>(&mut self, work: impl FnOnce(&mut Self) -> R) -> R {
        if self.place.drawing {
            return work(self);
        }
        std::mem::swap(&mut self.map, &mut self.place.map);
        self.place.drawing = true;
        let result = work(self);
        self.place.drawing = false;
        std::mem::swap(&mut self.map, &mut self.place.map);
        result
    }
    /// The row the editor's keyboard and map are on.
    pub(super) fn location_active(&self) -> Option<&PathBuf> {
        self.place.editor.as_ref().filter(|_| self.place.drawing || self.place.embedded)?.active.as_ref()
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

    /// Open the editor for `asked`, or for the selection: these photos are
    /// its list, also when it is one (asked for on 2026-12-13: one marked
    /// photo is listed alone; for a whole folder, select all first). The
    /// map goes to a single photo.
    pub(super) fn open_location_editor(&mut self, asked: Vec<PathBuf>) {
        let asked = if asked.is_empty() { self.keyword_targets() } else { asked };
        match asked.as_slice() {
            // No photo is marked: all that are shown.
            [] => self.start_location_editor(self.visible.clone(), self.visible.first().cloned(), Some(true)),
            // One photo: the list holds it alone, and the map goes to it.
            [one] => self.start_location_editor(asked.clone(), Some(one.clone()), Some(true)),
            _ => self.edit_locations_of(asked),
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
        self.place.front = true;
        if let Some(editor) = &mut self.place.editor {
            // Open already: the photos join its list, which stays in the
            // folder's order, and the first of them is the picked row.
            let order: HashMap<&PathBuf, usize> = self.paths.iter().enumerate().map(|(index, path)| (path, index)).collect();
            for photo in &photos {
                if !editor.photos.contains(photo) {
                    editor.photos.push(photo.clone());
                }
            }
            editor.photos.sort_by_key(|photo| order.get(photo).copied().unwrap_or(usize::MAX));
            editor.picked.clear();
            editor.active = active;
            editor.reveal = true;
            editor.go = go.or(Some(false));
            self.positions_rev += 1;
            return;
        }
        self.place.editor = Some(Editor { photos, active, picked: Selection::default(), reveal: true, go, menu_targets: Vec::new() });
        self.place.map = map::MapUi::default();
        // Where it was, if that place is still on a connected monitor.
        let scale = self.settings.editor_scale.clamp(0.5, 4.);
        self.place.opened_at = self.settings.editor_position.filter(|[x, y]| crate::platform::point_on_monitor(x + 40., y + 20., scale)).map(|[x, y]| egui::pos2(x / scale, y / scale));
        self.place.opened_size = self.settings.editor_size.map(|[width, height]| egui::vec2(width, height));
        self.place.tinted = None;
        self.as_editor(|app| app.map_refit());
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
        if self.place.editor.take().is_some() {
            // The editor's map is in `self.map` while the editor is drawn.
            if self.place.drawing {
                self.map = map::MapUi::default();
            } else {
                self.place.map = map::MapUi::default();
            }
            self.place.dragged = None;
            self.place.tinted = None;
            self.positions_rev += 1;
        }
    }
    /// Each frame: whether the editor can have a window of its own.
    /// Verification runs take their pictures of the main window.
    pub(super) fn location_editor_frame(&mut self, ctx: &Context) {
        if self.capture.is_some() && !ctx.embed_viewports() {
            ctx.set_embed_viewports(true);
        }
        self.place.embedded = ctx.embed_viewports();
    }

    /// The editor's window, while the editor is open. Its close button
    /// leaves the editor (what waits is asked about first); minimised, the
    /// editor stays open with what waits.
    pub(super) fn editor_window(&mut self, ctx: &Context) {
        if self.place.editor.is_none() || self.place.embedded {
            return;
        }
        let id = editor_viewport();
        let mut builder = egui::ViewportBuilder::default()
            .with_title(t("position.window_title"))
            .with_inner_size(self.place.opened_size.unwrap_or(WINDOW))
            .with_min_inner_size(WINDOW_SMALLEST + egui::vec2(0., if OWN_FRAME { STRIP } else { 0. }))
            .with_decorations(!OWN_FRAME);
        if let Some(at) = self.place.opened_at {
            builder = builder.with_position(at);
        }
        let front = std::mem::take(&mut self.place.front);
        ctx.show_viewport_immediate(id, builder, |ui, _| {
            self.as_editor(|app| {
                let ctx = ui.ctx().clone();
                let (close, inner, outer, away) = ctx.input(|input| {
                    let window = input.viewport();
                    (window.close_requested(), window.inner_rect, window.outer_rect, window.minimized == Some(true) || window.maximized == Some(true))
                });
                // Its place and size are kept for the next time, also over
                // a restart. Minimised a window is nowhere, and maximised
                // it has no place of its own: those are not kept.
                if let (Some(inner), Some(outer)) = (inner.filter(|inner| !away && inner.width() >= 100. && inner.height() >= 100.), outer) {
                    let scale = ctx.pixels_per_point();
                    app.settings.editor_position = Some([outer.min.x * scale, outer.min.y * scale]);
                    app.settings.editor_scale = scale;
                    app.settings.editor_size = Some([inner.width(), inner.height()]);
                }
                #[cfg(target_os = "macos")]
                app.end_typing(true);
                app.escape_from_typing();
                app.editor_keyboard();
                if OWN_FRAME {
                    app.title_strip(ui, t("position.window_title").to_owned());
                }
                app.editor_ui(ui);
                if app.place.ask == Some(place::After::Leave) {
                    app.positions_dialog(&ctx);
                }
                app.notice_area(&ctx);
                if close {
                    app.close_location_editor();
                }
            });
        });
        if front {
            ctx.send_viewport_cmd_to(id, egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd_to(id, egui::ViewportCommand::Focus);
        }
        // Its title bar takes the app's colours, like the main window's:
        // asked once per appearance, and again while the window is not
        // there yet.
        if self.place.tinted != Some(pal().dark) {
            let (bar, text) = (pal().raised, pal().text);
            if crate::platform::tint_other_title_bars([bar.r(), bar.g(), bar.b()], [text.r(), text.g(), text.b()]).is_some() {
                self.place.tinted = Some(pal().dark);
            }
        }
    }
    /// The keys of the editor's own window: they walk and judge its rows.
    fn editor_keyboard(&mut self) {
        if self.place.ask.is_some() || self.ctx.egui_wants_keyboard_input() || egui::Popup::is_any_open(&self.ctx) {
            #[cfg(target_os = "macos")]
            if self.place.ask.is_none() {
                self.command_keys(true);
            }
            return;
        }
        self.location_keys();
        for command in self.pressed_commands(|_, _| true) {
            self.run_command(command);
        }
    }
    /// All of the editor, into its window or into the main window's room
    /// under the top bar.
    pub(super) fn editor_ui(&mut self, root: &mut egui::Ui) {
        self.ensure_index();
        self.location_bar(root);
        self.location_foot(root);
        self.location_details(root);
        self.location_list(root);
        let background = self.photo_background();
        egui::CentralPanel::default().frame(egui::Frame::new().fill(background).inner_margin(0)).show(root, |ui| {
            let (area, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
            if self.place.embedded {
                self.canvas_rect = area;
            }
            self.map_canvas(ui, area);
        });
        // Rows dragged from the list are dropped, on the map or not, when
        // the button is let go.
        if !root.ctx().input(|input| input.pointer.any_down()) {
            self.place.dragged = None;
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
    /// Up and Down walk the list. Backspace leaves the picked row's
    /// proposal out and Enter takes it after all; both go on to the next
    /// row that has one, so a folder is judged without the mouse.
    pub(super) fn location_keys(&mut self) {
        if !self.location_editing() {
            return;
        }
        let (up, down, take, leave) = self.ctx.input_mut(|input| {
            (
                input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                input.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
                input.consume_key(egui::Modifiers::NONE, egui::Key::Backspace),
            )
        });
        if up {
            self.location_step(|at, _| at.saturating_sub(1));
        }
        if down {
            self.location_step(|at, last| (at + 1).min(last));
        }
        if take || leave {
            self.judge_active(take);
        }
    }
    /// Take (`true`) or leave out the picked row's proposal, and go on to
    /// the next row that has one.
    fn judge_active(&mut self, take: bool) {
        let Some(active) = self.place.editor.as_ref().and_then(|editor| editor.active.clone()) else {
            return;
        };
        if take {
            self.take_proposal(&active);
        } else {
            self.leave_proposal(&active);
        }
        let next = self.place.editor.as_ref().and_then(|editor| {
            let at = editor.photos.iter().position(|photo| *photo == active)?;
            editor.photos[at + 1..].iter().position(|photo| self.proposal_of(photo).is_some()).map(|further| at + 1 + further)
        });
        if let Some(next) = next {
            self.location_step(|_, _| next);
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

    /// How many of the editor's photos have no position.
    fn location_unplaced(&self) -> usize {
        self.place.editor.as_ref().map_or(0, |editor| {
            editor.photos.iter().filter(|photo| matches!(self.row_state(photo), RowState::None | RowState::Removed)).count()
        })
    }
    /// The bar above the map: what can be done to the picked rows, and to
    /// all of the list. One place for it, always the same (2026-12-13).
    fn location_bar(&mut self, root: &mut egui::Ui) {
        let Some(listed) = self.place.editor.as_ref().map(|editor| editor.photos.len()) else {
            return;
        };
        let targets = self.location_targets();
        let unplaced = self.location_unplaced();
        let editable = self.place_editable(&targets);
        let shown: Vec<Option<Position>> = targets.iter().map(|path| self.position_of(path)).collect();
        let one = shown.first().is_some_and(|first| first.is_some() && shown.iter().all(|other| other == first));
        let (any, missing) = (shown.iter().any(Option::is_some), shown.iter().any(Option::is_none));
        let writable = self.settings.preferences.write_xmp;
        let (mut ask, mut all) = (None, false);
        egui::Panel::top("location-bar")
            .exact_size(BAR)
            .resizable(false)
            .frame(egui::Frame::new().fill(pal().raised).inner_margin(egui::Margin::symmetric(12, 0)))
            .show(root, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.;
                    if ui.add_enabled(editable && missing, button(t("nearby.propose_short"))).on_hover_text(t("nearby.propose_one_hint")).clicked() {
                        ask = Some(place::Ask::Propose);
                    }
                    // For all photos of the list that have no position: the
                    // button says so with their number.
                    let limit = lang::count(self.settings.preferences.nearby_minutes as usize);
                    let hint = tf("nearby.propose_all_hint", &[("minutes", &limit)]);
                    if unplaced > 0 && ui.add_enabled(writable, button(&tn("nearby.propose_all", unplaced))).on_hover_text(hint).clicked() {
                        all = true;
                    }
                    ui.add_space(8.);
                    if icon_button(ui, icons::COPY, t("position.copy"), one) {
                        ask = Some(place::Ask::Copy);
                    }
                    if icon_button(ui, icons::CLIPBOARD, t("position.paste"), editable) {
                        ask = Some(place::Ask::Paste);
                    }
                    if icon_button(ui, icons::TRASH, t("position.remove"), editable && any) {
                        ask = Some(place::Ask::Remove);
                    }
                    // What the list holds, as far as there is room for it.
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = BAR_GAP;
                        let small = FontId::proportional(12.);
                        let wide = |text: &str| ui.painter().layout_no_wrap(text.to_owned(), small.clone(), pal().text).size().x;
                        let mut room = ui.available_width() - BAR_GAP;
                        let without = (unplaced > 0).then(|| tn("position.unplaced", unplaced)).filter(|text| {
                            let fits = wide(text) <= room;
                            if fits {
                                room -= wide(text) + BAR_GAP;
                            }
                            fits
                        });
                        let photos = tn("position.listed", listed);
                        let photos = (wide(&photos) <= room).then_some(photos);
                        if let Some(without) = without {
                            ui.label(RichText::new(without).size(12.).color(pal().muted));
                        }
                        if let Some(photos) = photos {
                            ui.label(RichText::new(photos).size(12.));
                        }
                    });
                });
            });
        if let Some(ask) = ask {
            self.coordinates_asked(ask, &targets);
        }
        if all {
            let listed = self.place.editor.as_ref().map(|editor| editor.photos.clone()).unwrap_or_default();
            self.propose_nearby(listed);
        }
    }
    /// The bar under the list: what waits, and Discard, Apply and Close.
    fn location_foot(&mut self, root: &mut egui::Ui) {
        let waiting = self.place.pending.len();
        let (mut apply, mut discard, mut close) = (false, false, false);
        egui::Panel::bottom("location-foot")
            .exact_size(BAR)
            .resizable(false)
            .frame(egui::Frame::new().fill(pal().raised).inner_margin(egui::Margin::symmetric(12, 0)))
            .show(root, |ui| {
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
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
                        if waiting > 0 {
                            ui.add(egui::Label::new(RichText::new(tn("position.pending", waiting)).size(12.).color(theme::pending())).truncate());
                        }
                    });
                });
            });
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

    /// The list of photos, below the map.
    pub(super) fn location_list(&mut self, root: &mut egui::Ui) {
        // Taken out while it is drawn, so that the rows can ask the rest of
        // the program for thumbnails and positions.
        let Some(mut editor) = self.place.editor.take() else {
            return;
        };
        let room = root.available_height() - MAP_LOWEST;
        let tallest = LIST_HEIGHT.1.min(root.ctx().content_rect().height() * 0.5).min(room).max(LIST_HEIGHT.0);
        let mut events = RowEvents::default();
        egui::Panel::bottom("location-list")
            .default_size(226.)
            .size_range(LIST_HEIGHT.0..=tallest)
            .resizable(true)
            .frame(egui::Frame::new().fill(pal().window).inner_margin(panel_padding(12, 8, PanelEdge::Top)))
            .show(root, |ui| self.location_rows(ui, &mut editor, &mut events));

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
        match events.judged {
            Some((photo, true)) => self.take_proposal(&photo),
            Some((photo, false)) => self.leave_proposal(&photo),
            None => {}
        }
    }

    /// The column titles and the rows.
    fn location_rows(&mut self, ui: &mut egui::Ui, editor: &mut Editor, events: &mut RowEvents) {
        // Thumbnail and pin, name, date, latitude, longitude, altitude,
        // state, and the button of a proposal. A narrow list gives up the
        // altitude, then the date; name and state share what is left.
        let room = ui.available_width();
        let (date, altitude) = (if room >= 800. { 150. } else { 0. }, if room >= 960. { 76. } else { 0. });
        let rest = room - 16. - 56. - date - 2. * 104. - altitude - 44.;
        let state = (rest * 0.5).clamp(150., 250.);
        let widths = [56., (rest - state).max(110.), date, 104., 104., altitude, state, 44.];
        let lefts: Vec<f32> = widths.iter().scan(8., |left, width| {
            let at = *left;
            *left += width;
            Some(at)
        }).collect();
        let (header, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 22.), Sense::hover());
        let titles = ["", t("position.list_name"), t("position.list_date"), t("position.latitude"), t("position.longitude"), t("position.altitude"), t("position.list_state"), ""];
        for ((title, left), _) in titles.iter().zip(&lefts).zip(&widths).filter(|(_, width)| **width > 0.) {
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
            // A column the list has no room for.
            if widths[index] <= 0. {
                return;
            }
            let room = column(index);
            let mut job = egui::text::LayoutJob::simple_singleline(value, FontId::proportional(12.5), color);
            job.wrap = egui::text::TextWrapping::truncate_at_width(room.width().max(10.));
            let galley = painter.layout_job(job);
            painter.galley(egui::pos2(room.left(), rect.center().y - galley.size().y / 2.), galley, color);
        };
        text(1, file_name(path), pal().text);
        let taken = self.metadata.get(path).and_then(|metadata| metadata.get("captured_at"));
        if let Some(taken) = taken {
            text(2, taken_label(taken), pal().text_soft);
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
        // A proposal says which photo it comes from.
        let (label, color) = self.proposal_status(path).unwrap_or((label.to_owned(), color));
        text(6, label, color);
        // A proposal is judged on its row: left out, or taken after all.
        if let Some(left) = self.proposal_of(path).map(|proposed| proposed.left) {
            let at = Rect::from_center_size(column(7).center(), egui::vec2(30., 26.));
            let judge = ui.interact(at, Id::unique(("location-row-judge", path)), Sense::click());
            let look = if judge.hovered() { ui.visuals().widgets.hovered } else { ui.visuals().widgets.inactive };
            painter.rect_filled(at, look.corner_radius, look.weak_bg_fill);
            painter.rect_stroke(at, look.corner_radius, look.bg_stroke, egui::StrokeKind::Inside);
            icons::paint(&painter, at.center(), if left { icons::CHECK } else { icons::ARROW_BACK_UP }, 15., pal().text);
            let (hint, key) = if left { (t("nearby.take_hint"), t("key.enter")) } else { (t("nearby.leave_hint"), t("key.backspace")) };
            let hint = format!("{hint} ({key})");
            judge.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &hint));
            if judge.on_hover_text(&hint).clicked() {
                events.judged = Some((path.to_path_buf(), left));
            }
        }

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
                events.ask = self.coordinates_menu(&mut menus::Menu::Drawn(ui), clicked, &targets).or(events.ask.take());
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
                        ui.label(RichText::new(taken_label(taken)).size(theme::SMALL).color(pal().muted));
                    }
                }
                ui.add_space(10.);
                egui::ScrollArea::vertical().id_salt("location-details-scroll").auto_shrink(false).show(ui, |ui| {
                    // A proposed position: the photo it comes from.
                    if let Some(path) = &active {
                        self.proposal_details(ui, path);
                    }
                    self.location_tab(ui);
                });
            });
    }

    #[cfg(test)]
    pub(super) fn location_rows_listed(&self) -> Vec<String> {
        self.place.editor.as_ref().map_or_else(Vec::new, |editor| editor.photos.iter().map(|photo| file_name(photo)).collect())
    }
}
