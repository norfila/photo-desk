//! Placing photos: giving them a position, moving it, taking it away.
//!
//! As in digiKam's editor, nothing is written while photos are moved about.
//! A change waits in `pending`, shown in another colour on the map, in the
//! filmstrip and in the Location tab, until Apply writes it into the photos
//! (through the queue that writes ratings and keywords) or Discard drops it.
//! Changes that wait belong to the open folder: opening another one, or
//! closing the window, asks about them first.
//!
//! The photos are the truth: the folder's index is what was read from them,
//! and a photo that was to be written is read again, whether that worked or
//! not.

use super::*;
use crate::dialogs::{button, button_row, primary};
use crate::gps::{self, Change, Position};
use crate::review_xmp::Refusal;

/// What the right panel shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum SideTab {
    #[default]
    Information,
    Keywords,
    Location,
}

/// How many photos that could not be written the tab lists by name.
const FAILED_SHOWN: usize = 5;
/// How long the window waits for the writer when it is asked to close and
/// nothing comes back.
const WRITER_PATIENCE: Duration = Duration::from_secs(30);
/// Values typed for a position count while their field was seen with the
/// keyboard this shortly before.
const TYPED_JUST_NOW: Duration = Duration::from_millis(500);
/// How long the clipboard is given to answer a paste.
const PASTE_PATIENCE: Duration = Duration::from_millis(700);
const FIELDS: [&str; 3] = ["position-latitude", "position-longitude", "position-altitude"];

#[derive(Default)]
pub(super) struct PlaceUi {
    /// Positions changed but not written yet: the new one, or `None` for a
    /// position that is taken away.
    pub pending: HashMap<PathBuf, Option<Position>>,
    /// The Location tab's three fields as typed, as they were filled, and
    /// what they were filled for.
    fields: [String; 3],
    filled: [String; 3],
    filled_for: Option<(Vec<PathBuf>, Shown)>,
    /// The photos the fields are being typed for, when a field last had the
    /// keyboard, and whether Escape was pressed: the typed values go to
    /// these photos, whatever is selected by the time the keyboard leaves.
    typing: Option<(Vec<PathBuf>, Instant, bool)>,
    /// The typed values are no position.
    invalid: bool,
    /// Photos whose position could not be written: file name and reason.
    failed: Vec<(String, String)>,
    /// The photos a paste from the clipboard goes to, and since when it is
    /// awaited.
    paste_to: Option<(Vec<PathBuf>, Instant)>,
    /// What was asked for while changes wait: they are asked about first.
    pub ask: Option<After>,
    /// The photos being dragged from the filmstrip, or from the editor's list.
    pub dragged: Option<Vec<PathBuf>>,
    /// The location editor, while it is open (see `place_list.rs`).
    pub editor: Option<place_list::Editor>,
    /// The editor's own map: where it looks is its own, apart from the
    /// Map view's. Swapped in for `PhotoApp::map` while the editor is drawn.
    pub map: map::MapUi,
    /// The editor is being drawn or asked right now (`as_editor`).
    pub drawing: bool,
    /// No second window can be had (tests and verification runs draw one
    /// screen): the editor takes the main window's place under the top bar.
    pub embedded: bool,
    /// The editor's window is to come to the front.
    pub front: bool,
    /// Where the editor's window was put when it opened (screen, points)
    /// and how large: where it was the last time, from the settings.
    pub opened_at: Option<Pos2>,
    pub opened_size: Option<Vec2>,
    /// The appearance (dark or not) its title bar was last coloured for.
    pub tinted: Option<bool>,
    /// Positions proposed from nearby photos (see `place_nearby.rs`).
    pub nearby: place_nearby::Nearby,
}

/// What goes on once the waiting changes are applied or discarded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum After {
    Close,
    /// Leave the location editor.
    Leave,
    /// Open these paths (`open_paths`); the last says that the folder was
    /// clicked in the folder tree.
    Open(Vec<PathBuf>, bool, bool),
}

/// An entry of a photo's right-click menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ask {
    Copy,
    Paste,
    Remove,
    /// Positions proposed from nearby photos.
    Propose,
}

/// The position several photos have between them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shown {
    None,
    One(Position),
    Different,
}

/// Why the selected photos cannot be given a position.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Blocked {
    No,
    NoPhoto,
    /// The photos' positions have not been read yet.
    Reading,
    /// Writing to the photo files is switched off.
    WritingOff,
    /// None of the selected files has a place for a position.
    Format,
}

/// The fields' text for a position: six decimals are about a decimetre.
fn field_texts(position: Option<Position>) -> [String; 3] {
    match position {
        Some(position) => [
            format!("{:.6}", position.latitude()),
            format!("{:.6}", position.longitude()),
            position.altitude().map(|metres| format!("{metres:.1}")).unwrap_or_default(),
        ],
        None => Default::default(),
    }
}

impl PhotoApp {
    /// The position the photo's file holds, as the folder's index read it.
    pub(super) fn stored_position(&self, path: &Path) -> Option<Position> {
        position_in(self.metadata.get(path)?)
    }
    /// The photo's position with a change that waits for Apply.
    pub(super) fn position_of(&self, path: &Path) -> Option<Position> {
        match self.place.pending.get(path) {
            Some(changed) => *changed,
            None => self.stored_position(path),
        }
    }
    pub(super) fn positions_wait(&self) -> bool {
        !self.place.pending.is_empty()
    }
    /// The photos a position goes to: the selection, or the photo the
    /// panel describes.
    pub(super) fn place_targets(&self) -> Vec<PathBuf> {
        if self.location_editing() {
            self.location_targets()
        } else {
            self.keyword_targets()
        }
    }
    /// A position can be given to these photos.
    pub(super) fn place_editable(&self, targets: &[PathBuf]) -> bool {
        self.place_blocked(targets) == Blocked::No
    }
    fn place_blocked(&self, targets: &[PathBuf]) -> Blocked {
        if targets.is_empty() {
            Blocked::NoPhoto
        } else if targets.iter().all(|path| review_xmp::storage(path) == Storage::LibraryOnly) {
            Blocked::Format
        } else if !targets.iter().all(|path| self.metadata.contains_key(path)) {
            Blocked::Reading
        } else if !self.settings.preferences.write_xmp {
            Blocked::WritingOff
        } else {
            Blocked::No
        }
    }
    fn shown_position(&self, targets: &[PathBuf]) -> Shown {
        let mut positions = targets.iter().map(|path| self.position_of(path));
        match positions.next() {
            None => Shown::None,
            Some(first) if positions.all(|other| other == first) => first.map_or(Shown::None, Shown::One),
            Some(_) => Shown::Different,
        }
    }
    pub(super) fn map_showing(&self) -> bool {
        self.folder_view == FolderView::Map && !self.focused && !self.fullscreen
    }
    /// Open the right panel on its Location tab.
    pub(super) fn show_location(&mut self) {
        if self.focused {
            self.viewer_info = true;
        } else {
            self.set_info(true);
        }
        self.side_tab = SideTab::Location;
    }

    /// Give `photos` the position (or take theirs away with `None`), to be
    /// written on Apply. Returns how many were changed.
    pub(super) fn place(&mut self, photos: &[PathBuf], position: Option<Position>) -> usize {
        if photos.is_empty() {
            return 0;
        }
        if !self.settings.preferences.write_xmp {
            self.notice(t("position.read_only"));
            return 0;
        }
        let (mut changed, mut unable) = (0, 0);
        for path in photos {
            // A photo on its way to another folder is left alone.
            if self.transferring.as_ref().is_some_and(|moving| moving.contains(path)) {
                self.notice(t("transfer.busy"));
                continue;
            }
            if review_xmp::storage(path) == Storage::LibraryOnly {
                unable += 1;
                continue;
            }
            if self.position_of(path) == position {
                continue;
            }
            // Back where the file has it: nothing waits any more.
            if self.stored_position(path) == position {
                self.place.pending.remove(path);
            } else {
                self.place.pending.insert(path.clone(), position);
            }
            changed += 1;
        }
        if unable > 0 {
            self.notice(tn("position.unable", unable));
        }
        if changed > 0 {
            self.positions_rev += 1;
            self.place.failed.clear();
            self.place.filled_for = None;
            // Where the change shows and can be applied: the map, else the tab.
            if !self.map_showing() {
                self.show_location();
            }
        }
        changed
    }

    /// Write every waiting change into its photo. `false`: not now.
    pub(super) fn apply_positions(&mut self) -> bool {
        if self.transferring.is_some() {
            self.notice(t("transfer.busy"));
            return false;
        }
        // Switched off while changes waited: nothing is written.
        if !self.settings.preferences.write_xmp {
            self.notice(t("position.read_only"));
            return false;
        }
        let waiting: Vec<(PathBuf, Option<Position>)> = self.place.pending.drain().collect();
        if waiting.is_empty() {
            return true;
        }
        for (path, position) in &waiting {
            // The index shows the new place at once; the file is read again
            // once it is written. Until then the record does not say what
            // the file holds, so it is not written to disk.
            if let Some(known) = self.records.get_mut(path) {
                known.edited = true;
            }
            if let Some(metadata) = self.metadata.get_mut(path) {
                for key in ["latitude", "longitude", "altitude"] {
                    metadata.remove(key);
                }
                for (key, value) in position.iter().flat_map(Position::summary) {
                    metadata.insert(key.into(), value);
                }
            }
            self.information_cache.remove(path);
            if self.files_writable {
                let change = position.map_or(Change::Remove, Change::Set);
                self.send_write(path, review_xmp::Edit { position: Some(change), ..Default::default() });
            }
        }
        self.place.failed.clear();
        self.place.nearby.clear();
        self.positions_rev += 1;
        self.positions_changed();
        self.notice(tn("position.applied", waiting.len()));
        true
    }
    pub(super) fn discard_positions(&mut self) {
        self.place.pending.clear();
        self.place.nearby.clear();
        self.place.filled_for = None;
        self.positions_rev += 1;
    }
    /// What waits was changed by other means than `place` (proposals taken
    /// or left out): the map, the list and the fields follow.
    pub(super) fn waiting_changed(&mut self) {
        self.place.failed.clear();
        self.place.filled_for = None;
        self.positions_rev += 1;
    }
    /// The folder's index has other positions than before: what is built
    /// from it follows.
    pub(super) fn positions_changed(&mut self) {
        self.facets_dirty = true;
        self.place.filled_for = None;
        if self.filter.active() {
            self.apply_filter(None);
        }
    }
    /// A photo whose position was to be written has been read again: the
    /// index takes what the file now says. Returns whether it did.
    pub(super) fn position_read(&mut self, path: &Path, metadata: Metadata) -> bool {
        let known = self.metadata.contains_key(path);
        if known {
            self.metadata.insert(path.to_path_buf(), crate::records::kept(metadata));
            self.positions_rev += 1;
        }
        known
    }
    pub(super) fn position_not_written(&mut self, path: &Path, reason: Option<Refusal>, error: &str) {
        let reason = reason.map_or_else(|| error.to_owned(), |reason| keyword_panel::refusal_text(reason).to_owned());
        self.notice(tf("position.not_written", &[("file", &file_name(path)), ("reason", &reason)]));
        self.place.failed.push((file_name(path), reason));
    }

    pub(super) fn copy_coordinates(&mut self, path: &Path) {
        if let Some(position) = self.position_of(path) {
            self.ctx.copy_text(position.text());
            self.notice(tf("position.copied", &[("text", &position.text())]));
        }
    }
    /// Ask the system for the clipboard's text; it arrives as a paste event
    /// on one of the next frames.
    pub(super) fn paste_coordinates(&mut self, targets: Vec<PathBuf>) {
        self.place.paste_to = Some((targets, Instant::now()));
        // Asked of the main window, also from the location editor's own:
        // only the main window is handed the clipboard's answer, and
        // `poll_paste` waits for it there.
        self.ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::RequestPaste);
        self.ctx.request_repaint_of(egui::ViewportId::ROOT);
    }
    /// Text from the clipboard for the photos a paste was asked for.
    pub(super) fn coordinates_pasted(&mut self, text: &str, targets: &[PathBuf]) {
        match gps::parse(text) {
            Some(position) => {
                self.place(targets, Some(position));
            }
            None => self.notice(t("position.clipboard_empty")),
        }
    }
    /// A position is being typed, in a field that is on screen.
    pub(super) fn typing_position(&self) -> bool {
        self.place.typing.as_ref().is_some_and(|(_, seen, _)| seen.elapsed() < TYPED_JUST_NOW)
    }
    /// Each frame, before the shortcuts: Escape while a Location field has
    /// the keyboard drops what was typed and does nothing else. (egui has
    /// taken the keyboard from the field by now, so the key would go on to
    /// leave the map.)
    pub(super) fn escape_from_typing(&mut self) {
        if let Some((_, at, escaped)) = &mut self.place.typing {
            let typing = at.elapsed() < TYPED_JUST_NOW;
            if typing && self.ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                *escaped = true;
            }
        }
    }
    /// Each frame: take the clipboard's answer to `paste_coordinates`.
    pub(super) fn poll_paste(&mut self) {
        let Some((_, since)) = &self.place.paste_to else {
            return;
        };
        let since = *since;
        let pasted = self.ctx.input_mut(|input| {
            let at = input.events.iter().position(|event| matches!(event, egui::Event::Paste(_)))?;
            match input.events.remove(at) {
                egui::Event::Paste(text) => Some(text),
                _ => None,
            }
        });
        if let Some(text) = pasted {
            if let Some((targets, _)) = self.place.paste_to.take() {
                self.coordinates_pasted(&text, &targets);
            }
        } else if since.elapsed() > PASTE_PATIENCE {
            // An empty clipboard, or one that holds no text, sends nothing.
            self.place.paste_to = None;
            self.notice(t("position.clipboard_empty"));
        } else {
            self.ctx.request_repaint_after(Duration::from_millis(60));
        }
    }
    /// Copy, Paste and Remove coordinates in a photo's right-click menu, and
    /// positions proposed from nearby photos.
    /// `clicked` is the photo under the pointer; `targets` go along.
    pub(super) fn coordinates_menu(&self, menu: &mut menus::Menu, clicked: &Path, targets: &[PathBuf]) -> Option<Ask> {
        let mut ask = None;
        let has = self.position_of(clicked).is_some();
        let any = targets.iter().any(|path| self.position_of(path).is_some());
        let writable = self.place_blocked(targets) == Blocked::No;
        if menu.entry(self, Mark::Icon(IslandIcon::Copy), t("position.copy"), None, has, None) {
            ask = Some(Ask::Copy);
        }
        if menu.entry(self, Mark::Icon(IslandIcon::Paste), t("position.paste"), None, writable, None) {
            ask = Some(Ask::Paste);
        }
        if menu.entry(self, Mark::Icon(IslandIcon::Trash), t("position.remove"), None, writable && any, None) {
            ask = Some(Ask::Remove);
        }
        menu.line();
        let limit = lang::count(self.settings.preferences.nearby_minutes as usize);
        // Photos that all have a position leave nothing to propose.
        let open = targets.iter().any(|path| self.position_of(path).is_none());
        let hint = tf("nearby.propose_hint", &[("minutes", &limit)]);
        if menu.entry(self, Mark::Icon(IslandIcon::MapPin), t("nearby.propose_menu"), None, writable && open, Some(&hint)) {
            ask = Some(Ask::Propose);
        }
        ask
    }
    /// Do what a menu entry asked for. Copy takes the shown photo's
    /// position when it is among `targets`, else the first one's.
    pub(super) fn coordinates_asked(&mut self, ask: Ask, targets: &[PathBuf]) {
        match ask {
            Ask::Copy => {
                let shown = self.location_active().or(self.current.as_ref());
                let from = targets.iter().find(|photo| shown == Some(*photo)).or(targets.first()).cloned();
                if let Some(from) = from {
                    self.copy_coordinates(&from);
                }
            }
            Ask::Paste => self.paste_coordinates(targets.to_vec()),
            Ask::Remove => {
                self.place(targets, None);
            }
            Ask::Propose => self.ask_nearby(targets.to_vec()),
        }
    }

    /// The window is asked to close: changes that wait are asked about, and
    /// changes on their way into the photos are waited for.
    pub(super) fn guard_close(&mut self, ctx: &Context) {
        // Verification runs close on their own and write nothing.
        if self.capture.is_some() {
            return;
        }
        let writing = self.writing();
        #[cfg(target_os = "macos")]
        self.tell_about_quitting();
        if ctx.input(|input| input.viewport().close_requested()) {
            if self.positions_wait() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.place.ask = Some(After::Close);
                #[cfg(not(windows))]
                self.come_forward();
            } else if writing {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.close_after_writing = true;
            }
        } else if self.close_after_writing && !self.positions_wait() {
            if writing {
                ctx.request_repaint_after(Duration::from_millis(200));
            } else {
                self.close_after_writing = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }
    fn writing(&self) -> bool {
        self.writes_waiting.get() > 0 && self.writer_active.get().elapsed() < WRITER_PATIENCE
    }
    /// Quit in the menu bar ends a Mac's program without the window, unless
    /// there is something to wait for or to ask.
    #[cfg(target_os = "macos")]
    pub(super) fn tell_about_quitting(&self) {
        platform::ask_before_quitting(self.capture.is_none() && (self.writing() || self.positions_wait()));
    }
    /// Ratings and keywords still on their way into photos: the program does
    /// not end before they are there. Closing the window has seen to that,
    /// but a Mac can end a program without closing its window.
    pub(super) fn finish_photo_writes(&mut self) {
        while self.writes_waiting.get() > 0 {
            let patience = WRITER_PATIENCE.saturating_sub(self.writer_active.get().elapsed());
            let Ok(written) = self.review_written.recv_timeout(patience) else {
                return;
            };
            self.writes_waiting.set(self.writes_waiting.get().saturating_sub(written.jobs));
            self.writer_active.set(Instant::now());
        }
    }
    /// "3 positions are not saved yet": Apply, Discard or Cancel, before
    /// the window closes or another folder opens.
    pub(super) fn positions_dialog(&mut self, ctx: &Context) {
        let Some(after) = self.place.ask.clone() else {
            return;
        };
        if !self.positions_wait() {
            self.place.ask = None;
            return;
        }
        let mut open = true;
        let mut choice: Option<bool> = None;
        let mut cancel = false;
        egui::Window::new(t("position.unsaved_title"))
            .id(Id::unique("positions-dialog"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(420.)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.add_space(3.);
                ui.label(tn("position.unsaved", self.place.pending.len()));
                ui.add_space(12.);
                button_row(ui, |ui| {
                    if ui.add(primary(ui, t("position.apply"))).clicked() {
                        choice = Some(true);
                    }
                    if ui.add(button(t("position.discard"))).clicked() {
                        choice = Some(false);
                    }
                    if ui.add(button(t("dialog.cancel"))).clicked() {
                        cancel = true;
                    }
                });
            });
        if cancel || !open {
            self.place.ask = None;
        }
        if let Some(apply) = choice {
            self.answer_positions(apply, after);
        }
    }
    /// Apply or discard what waits, then go on with what was asked for.
    pub(super) fn answer_positions(&mut self, apply: bool, after: After) {
        self.place.ask = None;
        if apply {
            if !self.apply_positions() {
                return;
            }
        } else {
            self.discard_positions();
        }
        match after {
            // `guard_close` closes the window once the writer is done.
            After::Close => self.close_after_writing = true,
            After::Leave => self.leave_location_editor(),
            After::Open(paths, external, tree) => {
                self.folders.from_tree = tree;
                self.open_paths(paths, external);
                self.folders.from_tree = false;
            }
        }
    }

    /// "3 positions not applied yet", Apply and Discard: on the map and in
    /// the Location tab.
    pub(super) fn pending_controls(&mut self, ui: &mut egui::Ui, key: &str) {
        let waiting = self.place.pending.len();
        if waiting == 0 {
            return;
        }
        ui.label(RichText::new(tn("position.pending", waiting)).size(theme::SMALL).color(theme::pending()));
        if island_text(ui, &format!("{key}-apply"), t("position.apply"), 60., true)
            .on_hover_text(t("position.apply_hint"))
            .clicked()
        {
            self.apply_positions();
        }
        if island_text(ui, &format!("{key}-discard"), t("position.discard"), 60., false)
            .on_hover_text(t("position.discard_hint"))
            .clicked()
        {
            self.discard_positions();
        }
    }

    /// The tab itself, in the room the panel has above its rating row.
    pub(super) fn location_tab(&mut self, ui: &mut egui::Ui) {
        // In the location editor this is its details: the picked rows.
        let editing = self.location_editing();
        let targets = self.place_targets();
        // The folder's index may not have reached these photos yet. What
        // the panel itself read of the shown photo is the same reading.
        self.ensure_index();
        for path in &targets {
            if !self.metadata.contains_key(path) {
                if let Some(Ok(read)) = self.information_cache.get(path) {
                    self.metadata.insert(path.clone(), crate::records::kept(read.clone()));
                    self.facets_dirty = true;
                }
            }
        }
        let blocked = self.place_blocked(&targets);
        let editable = blocked == Blocked::No;
        // Photos whose format has no place for a position are left out of
        // a change, and the note says so.
        let holding = targets.iter().filter(|path| review_xmp::storage(path) != Storage::LibraryOnly).count();
        let note = match blocked {
            Blocked::No if holding < targets.len() => Some(format!(
                "{}\n{}",
                tf("keywords.for_some", &[("count", &lang::count(holding)), ("total", &lang::count(targets.len()))]),
                tn("position.unable", targets.len() - holding)
            )),
            Blocked::No if targets.len() > 1 => Some(tn("keywords.for_photos", targets.len())),
            Blocked::No => None,
            Blocked::NoPhoto => Some(t("keywords.no_photo").to_owned()),
            Blocked::Reading => Some(t("map.reading").to_owned()),
            Blocked::WritingOff => Some(t("position.read_only").to_owned()),
            Blocked::Format => Some(t("position.format").to_owned()),
        };
        if let Some(note) = note {
            ui.label(RichText::new(note).size(theme::SMALL).color(pal().muted));
            ui.add_space(2.);
        }

        // The keyboard has left the fields: what was typed goes to the
        // photos it was typed for. Escape takes it back.
        let focused = FIELDS.iter().any(|id| ui.memory(|memory| memory.has_focus(Id::unique(*id))));
        if focused {
            let typed_for = match self.place.typing.take() {
                Some((photos, _, _)) => photos,
                None => targets.clone(),
            };
            self.place.typing = Some((typed_for, Instant::now(), false));
        } else if let Some((typed_for, at, escaped)) = self.place.typing.take() {
            if at.elapsed() < TYPED_JUST_NOW && !escaped {
                self.commit_fields(&typed_for);
            } else {
                self.place.invalid = false;
                self.place.filled_for = None;
            }
        }
        // The fields follow the photo, unless they are being typed in or
        // hold something that is no position yet.
        let shown = self.shown_position(&targets);
        let filled = (targets.clone(), shown);
        if !focused && !self.place.invalid && self.place.filled_for.as_ref() != Some(&filled) {
            self.place.fields = field_texts(match shown {
                Shown::One(position) => Some(position),
                _ => None,
            });
            self.place.filled = self.place.fields.clone();
            self.place.filled_for = Some(filled);
        }
        let waits = targets.iter().any(|path| self.place.pending.contains_key(path));
        let hint = match shown {
            _ if blocked == Blocked::Reading => "",
            Shown::Different => t("position.different"),
            _ => t("position.none"),
        };
        egui::Grid::new("position-fields").num_columns(2).spacing(egui::vec2(10., 6.)).show(ui, |ui| {
            let rows = [t("position.latitude"), t("position.longitude"), t("position.altitude")];
            for (index, label) in rows.into_iter().enumerate() {
                ui.label(RichText::new(label).size(12.).color(pal().muted));
                ui.horizontal(|ui| {
                    let mut field = text_field(&mut self.place.fields[index])
                        .id(Id::unique(FIELDS[index]))
                        .hint_text(if index < 2 { hint } else { "" })
                        .desired_width(130.);
                    if waits {
                        field = field.text_color(theme::pending());
                    }
                    if ui.add_enabled(editable, field).changed() {
                        self.place.invalid = false;
                    }
                    if index == 2 {
                        ui.label(RichText::new("m").size(12.).color(pal().muted));
                    }
                });
                ui.end_row();
            }
        });
        if self.place.invalid {
            ui.label(RichText::new(t("position.invalid")).size(theme::SMALL).color(pal().reject));
        }
        ui.add_space(6.);
        enum Pressed {
            Menu(Ask),
            Map,
        }
        let mut pressed = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(4., 4.);
            let one = matches!(shown, Shown::One(_));
            let any = shown != Shown::None;
            // The editor has these in the bar above its map.
            let mut buttons = Vec::new();
            if !editing {
                let unplaced = targets.iter().any(|path| self.position_of(path).is_none());
                buttons = vec![
                    ("position-copy", t("position.copy_short"), t("position.copy"), one, Pressed::Menu(Ask::Copy)),
                    ("position-paste", t("position.paste_short"), t("position.paste"), editable, Pressed::Menu(Ask::Paste)),
                    ("position-remove", t("position.remove_short"), t("position.remove"), editable && any, Pressed::Menu(Ask::Remove)),
                    ("position-propose", t("nearby.propose_short"), t("nearby.propose_one_hint"), editable && unplaced, Pressed::Menu(Ask::Propose)),
                    ("position-edit", t("position.edit_on_map"), t("position.edit_on_map_hint"), !targets.is_empty(), Pressed::Map),
                ];
            }
            for (key, label, hint, enabled, action) in buttons {
                // A button that can be grey is drawn in an area of its own,
                // which does not wrap: it would make the panel wider, and on
                // Windows still does.
                if cfg!(not(windows)) && ui.available_size_before_wrap().x < island_text_width(ui.ctx(), label, 50.) {
                    ui.end_row();
                }
                let response = ui.add_enabled_ui(enabled, |ui| island_text(ui, key, label, 50., false)).inner;
                if response.on_hover_text(hint).clicked() {
                    pressed = Some(action);
                }
            }
        });
        match pressed {
            Some(Pressed::Menu(ask)) => self.coordinates_asked(ask, &targets),
            Some(Pressed::Map) => self.open_location_editor(targets.clone()),
            None => {}
        }
        // The editor has Apply and Discard under its list.
        if self.positions_wait() && !editing {
            ui.add_space(8.);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(4., 4.);
                self.pending_controls(ui, "tab");
            });
        }
        if !self.place.failed.is_empty() {
            ui.add_space(8.);
            ui.label(RichText::new(tn("keywords.failed", self.place.failed.len())).size(theme::SMALL).color(pal().reject));
            for (name, reason) in self.place.failed.iter().take(FAILED_SHOWN) {
                ui.label(RichText::new(format!("{name}: {reason}")).size(theme::SMALL).color(pal().muted));
            }
        }
        if editable {
            ui.add_space(10.);
            // Outside the editor: how to get to it, with its key.
            let hint = match self.keymap.label(Command::Location) {
                _ if editing => t("position.list_hint").to_owned(),
                Some(key) => tf("position.hint", &[("key", &key)]),
                None => t("position.hint_no_key").to_owned(),
            };
            ui.label(RichText::new(hint).size(theme::SMALL).color(pal().muted));
        }
    }

    /// The typed values become the position of `photos`, if they are one.
    fn commit_fields(&mut self, photos: &[PathBuf]) {
        let [latitude, longitude, altitude] = self.place.fields.clone().map(|text| text.trim().to_owned());
        self.place.invalid = false;
        // Nothing typed, or both emptied (which takes nothing away; Remove
        // does that): the fields show the photo again.
        if self.place.fields == self.place.filled || (latitude.is_empty() && longitude.is_empty()) {
            self.place.filled_for = None;
            return;
        }
        // A pair pasted into the first field ("52.5165, 13.3777").
        let pair = if longitude.is_empty() { gps::parse(&latitude) } else { None };
        let position = pair.or_else(|| {
            let latitude = gps::parse_one(&latitude, true)?;
            let longitude = gps::parse_one(&longitude, false)?;
            Position::new(latitude, longitude)
        });
        let metres = if altitude.is_empty() { Some(None) } else { gps::parse_altitude(&altitude).map(Some) };
        match position.zip(metres) {
            Some((position, metres)) => {
                self.place(photos, Some(position.with_altitude(metres)));
                self.place.filled_for = None;
            }
            None => self.place.invalid = true,
        }
    }

    #[cfg(test)]
    pub(super) fn type_position(&mut self, latitude: &str, longitude: &str, altitude: &str) {
        let targets = self.place_targets();
        self.place.fields = [latitude.to_owned(), longitude.to_owned(), altitude.to_owned()];
        self.commit_fields(&targets);
    }
    #[cfg(test)]
    pub(super) fn position_typed_wrongly(&self) -> bool {
        self.place.invalid
    }
    #[cfg(test)]
    pub(super) fn positions_not_written(&self) -> &[(String, String)] {
        &self.place.failed
    }
}

/// The position the index's rows describe.
pub(super) fn position_in(metadata: &Metadata) -> Option<Position> {
    let (latitude, longitude) = crate::filters::coordinates(metadata)?;
    let altitude = metadata.get("altitude").and_then(|text| gps::parse_altitude(text));
    Some(Position::new(latitude, longitude)?.with_altitude(altitude))
}
