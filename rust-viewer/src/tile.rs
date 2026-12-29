//! One photo's tile: thumbnail, name, stars, flag and badges, with its
//! clicks and its right-click menu. The filmstrip and the grid draw the
//! same tile, so a photo looks and answers the same in both.

use super::*;

/// What is below the thumbnail in a tile (name and stars), with the margins.
pub(super) const BELOW: f32 = 47.;
/// What is beside the thumbnail in a tile, with the gap to the next tile.
pub(super) const BESIDE: f32 = 22.;
/// The line of keywords under the name, where it is shown.
pub(super) const KEYWORD_LINE: f32 = 15.;
/// The least height the filmstrip's thumbnails keep beside the keywords.
pub(super) const KEYWORDS_LEAVE: f32 = 48.;

/// What the view around the tiles decides for all of them.
pub(super) struct Tiles {
    /// The box a thumbnail is fitted into.
    pub image: Vec2,
    /// A tile asks the loader for its missing thumbnail. (The grid asks
    /// for all the rows in view at once instead.)
    pub request: bool,
    /// A line with the photo's keywords under its name.
    pub keywords: bool,
}
impl Tiles {
    /// What is below the thumbnail, with the margins.
    pub fn below(keywords: bool) -> f32 {
        BELOW + if keywords { KEYWORD_LINE } else { 0. }
    }
    /// The room one tile takes, with the gap to its neighbours.
    pub fn size(&self) -> Vec2 {
        egui::vec2(self.image.x + BESIDE, self.image.y + Self::below(self.keywords))
    }
}

/// The keywords a tile names: the photo's deepest ones (a parent that is
/// listed for its child is not named again), each by its own name.
pub(super) fn tile_keywords(set: &crate::keywords::KeywordSet) -> (String, String) {
    let paths = set.paths();
    let deepest: Vec<&crate::keywords::Path> = paths
        .iter()
        .filter(|path| !paths.iter().any(|other| other.len() > path.len() && other.starts_with(path)))
        .collect();
    let names: Vec<&str> = deepest.iter().filter_map(|path| path.last().map(String::as_str)).collect();
    let whole: Vec<String> = deepest.iter().map(|path| path.join(" / ")).collect();
    (names.join(", "), whole.join("\n"))
}
/// What was done to the tiles of one frame. Acted on once they are all
/// drawn (`tile_events`), because selecting changes how tiles look.
#[derive(Default)]
pub(super) struct TileEvents {
    selected: Option<(PathBuf, Click)>,
    secondary: Option<PathBuf>,
    transfer: Option<transfer::Mode>,
    coordinates: Option<place::Ask>,
    location: bool,
    reveal: bool,
    focus: bool,
    /// A command from the menu (keywords), for the photo right-clicked,
    /// which is selected first.
    command: Option<Command>,
    /// A rating or flag from the menu, for every photo it was opened for.
    review: Option<Review>,
    /// The hollow pin was clicked: propose this photo's position.
    propose: Option<PathBuf>,
}
/// A rating or a flag chosen in a thumbnail's menu.
enum Review {
    Rate(u8),
    Flag(&'static str),
}
impl PhotoApp {
    /// Draws the tile of `path` into `rect` and notes what was done to it.
    pub(super) fn photo_tile(&mut self, ui: &mut egui::Ui, rect: Rect, path: &Path, tiles: &Tiles, events: &mut TileEvents) {
        let response = ui.interact(rect, Id::unique(("photo-tile", path)), Sense::click());
        let is_selected = self.current.as_deref() == Some(path);
        // Selected beside the active photo (Ctrl/Shift+click).
        let also_selected = !is_selected && self.selection.contains(path);
        let color = if is_selected {
            pal().thumb_selected
        } else if also_selected {
            pal().thumb_marked
        } else if response.hovered() {
            pal().thumb_hover
        } else {
            pal().window
        };
        ui.painter().rect_filled(rect, 5., color);
        if is_selected {
            ui.painter().rect_stroke(
                rect,
                5.,
                Stroke::new(1.5_f32, pal().accent),
                egui::StrokeKind::Inside,
            );
        } else if also_selected {
            ui.painter().rect_stroke(
                rect,
                5.,
                Stroke::new(1.0_f32, pal().accent.gamma_multiply(0.55)),
                egui::StrokeKind::Inside,
            );
        } else if self.compare.as_ref().is_some_and(|compare| compare.candidate == path) {
            // The compare view's candidate: outlined, not filled.
            ui.painter().rect_stroke(
                rect,
                5.,
                Stroke::new(1.5_f32, pal().text_soft),
                egui::StrokeKind::Inside,
            );
        }
        let image_rect = Rect::from_min_size(rect.min + egui::vec2(7., 6.), tiles.image);
        ui.painter()
            .rect_filled(image_rect, 2., pal().well);
        let thumb = if tiles.request { self.ensure_thumb(path) } else { self.thumb(path) };
        if let Some((texture, size)) = thumb {
            let scale =
                (image_rect.width() / size.x).min(image_rect.height() / size.y);
            ui.painter().image(
                texture,
                Rect::from_center_size(image_rect.center(), size * scale),
                Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.)),
                theme::NO_TINT,
            );
        }
        // Lightroom's thumbnail badge: the photo has a GPS
        // position (the one the map and the filter read).
        // Always the same corner of the thumbnail's box, so
        // portrait and landscape photos line up in the strip.
        let waits = self.place.pending.contains_key(path);
        let badge = (self.settings.preferences.gps_markers || waits) && self.position_of(path).is_some();
        let badge_rect = Rect::from_min_size(
            image_rect.right_top() + egui::vec2(-GPS_BADGE_SIZE - 3., 3.),
            Vec2::splat(GPS_BADGE_SIZE),
        );
        if badge {
            let pin = if waits { theme::MARKER_PENDING } else { theme::BADGE_PIN };
            paint_gps_badge(ui.painter(), badge_rect, pin);
        }
        // No position, but one could be proposed from a photo taken shortly
        // before or after: the same corner, a hollow pin.
        let could = (!badge && self.settings.preferences.gps_markers).then(|| self.could_propose(path).map(Self::could_propose_hint)).flatten();
        if could.is_some() {
            paint_gps_badge_hollow(ui.painter(), badge_rect);
        }
        let on_badge = (badge || could.is_some()) && ui.rect_contains_pointer(badge_rect);
        let response = match (&could, on_badge) {
            (_, false) => response,
            (Some(hint), true) => response.on_hover_text(hint),
            (None, true) => response.on_hover_text(t(if waits { "position.waits" } else { "map.has_position" })),
        };
        let on_pin = could.is_some() && on_badge;
        let text_color = if is_selected {
            pal().thumb_text_selected
        } else if also_selected {
            pal().thumb_text_marked
        } else {
            pal().muted
        };
        let lifted = if tiles.keywords { KEYWORD_LINE } else { 0. };
        // A line under the thumbnail, as far as it fits, and whether it was cut.
        let write = |line: Rect, text: String, color: Color32| {
            let mut job = egui::text::LayoutJob::simple_singleline(text, FontId::proportional(theme::TINY), color);
            job.wrap = egui::text::TextWrapping::truncate_at_width(line.width());
            let galley = ui.painter().layout_job(job);
            let cut = galley.elided;
            ui.painter().galley(line.min, galley, color);
            cut
        };
        let line = Rect::from_min_max(egui::pos2(rect.min.x + 8., rect.max.y - 33.), egui::pos2(rect.max.x - 8., rect.max.y - 19.));
        // A name that was cut is told whole when the pointer is on it.
        let name = file_name(path);
        let name_line = line.translate(egui::vec2(0., -lifted));
        let cut = write(name_line, name.clone(), text_color);
        let response = if cut && ui.rect_contains_pointer(name_line) { response.on_hover_text(name) } else { response };
        // The keywords, as far as they fit; all of them, with their
        // parents, when the pointer is on the line.
        let keywords = tiles.keywords.then(|| self.kw.photos.get(path).map(tile_keywords)).flatten();
        let response = match keywords.filter(|(names, _)| !names.is_empty()) {
            Some((names, whole)) => {
                let color = if is_selected || also_selected { text_color } else { pal().text_soft };
                write(line, names, color);
                if ui.rect_contains_pointer(line) { response.on_hover_text(whole) } else { response }
            }
            None => response,
        };
        let rating = self.reviews.rating(path);
        for star in 0..5 {
            let center = egui::pos2(rect.min.x + 13. + star as f32 * 11., rect.max.y - 11.);
            if star < rating {
                paint_star(ui.painter(), center, 4.5, pal().accent);
            } else {
                ui.painter().circle_filled(
                    center,
                    1.1,
                    pal().faint,
                );
            }
        }
        // Same 9 px height and centre line as the stars.
        // Unflagged photos show no marker in the strip.
        let flag = self.reviews.flag(path);
        if flag != "none" {
            paint_flag(
                ui.painter(),
                egui::pos2(rect.right() - 13., rect.max.y - 11.),
                flag,
                9.,
                if flag == "pick" { pal().pick } else { pal().reject },
            );
        }
        // Rated or flagged out of the filter: it stays, dimmed,
        // until another photo is selected.
        let response = if self.fui.held.as_deref() == Some(path) {
            ui.painter().rect_filled(rect, 5., theme::held_veil());
            response.on_hover_text(t("filter.held"))
        } else {
            response
        };
        let held = ui.input(|i| i.modifiers);
        let click = Click { ctrl: held.ctrl || held.command, shift: held.shift };
        // egui counts any two quick clicks as a double-click;
        // the photo view opens only when both hit this photo,
        // so quick Ctrl+clicks on several photos only select.
        if response.double_clicked()
            && click == Click::default()
            && self.last_tile_click.as_deref() == Some(path)
        {
            events.focus = true
        }
        // Only a plain click asks; with Ctrl or Shift it selects as anywhere
        // else on the thumbnail.
        if on_pin && response.clicked() && click == Click::default() {
            // A click on the hollow pin shows the proposal.
            events.propose = Some(path.to_path_buf());
        } else if response.clicked() || response.double_clicked() {
            events.selected = Some((path.to_path_buf(), click));
            self.last_tile_click = Some(path.to_path_buf());
        }
        // Right-click: copy or move the selection (or this
        // photo, when it is outside the selection).
        if response.secondary_clicked() {
            if self.comparing() {
                self.menu_targets = vec![path.to_path_buf()];
            } else {
                let active = self.selection.secondary_click(self.current.as_ref(), path);
                self.menu_targets = self.selection.selected(&self.visible, Some(&active));
                events.secondary = Some(active);
            }
        }
        // The same list as the Photos menu: for the photo right-clicked,
        // and Copy, Move and Show for the selection it belongs to.
        response.context_menu(|ui| {
            ui.set_min_width(250.);
            let targets = self.menu_targets.clone();
            let clicked = targets.iter().find(|photo| self.current.as_ref() == Some(*photo)).or(targets.first()).cloned();
            match self.photo_entries(&mut menus::Menu::Drawn(ui), clicked.as_deref(), &targets) {
                Some(menus::PhotoAsk::Command(command)) => events.command = Some(command),
                Some(menus::PhotoAsk::Rate(stars)) => events.review = Some(Review::Rate(stars)),
                Some(menus::PhotoAsk::Flag(flag)) => events.review = Some(Review::Flag(flag)),
                Some(menus::PhotoAsk::Transfer(mode)) => events.transfer = Some(mode),
                Some(menus::PhotoAsk::Location) => events.location = true,
                Some(menus::PhotoAsk::Reveal) => events.reveal = true,
                Some(menus::PhotoAsk::Position(ask)) => events.coordinates = Some(ask),
                None => {}
            }
        });
    }
    /// Acts on what was done to the tiles drawn this frame.
    pub(super) fn tile_events(&mut self, events: TileEvents) {
        self.tile_events_among(events, None)
    }
    /// The same for tiles of some of the photos (a place opened on the
    /// map): Shift+click selects the run between two of `among`.
    pub(super) fn tile_events_among(&mut self, events: TileEvents, among: Option<&[PathBuf]>) {
        if let Some((path, click)) = events.selected {
            if self.comparing() {
                self.compare_pick(path)
            } else {
                let list = among.unwrap_or(&self.visible);
                let active = self.selection.click(list, self.current.as_ref(), &path, click);
                self.select(active)
            }
        }
        if let Some(path) = events.secondary {
            self.select(path);
            // The menu's coordinate entries need the photos' positions.
            self.ensure_index();
        }
        if events.focus {
            self.focus()
        }
        if let Some(command) = events.command {
            self.run_command(command);
        }
        match events.review {
            Some(Review::Rate(stars)) => self.rate_photos(&self.menu_targets.clone(), stars),
            Some(Review::Flag(flag)) => self.flag_photos(&self.menu_targets.clone(), flag),
            None => {}
        }
        if let Some(mode) = events.transfer {
            let targets = std::mem::take(&mut self.menu_targets);
            self.transfer(mode, targets);
        }
        if let Some(ask) = events.coordinates {
            let targets = self.menu_targets.clone();
            self.coordinates_asked(ask, &targets);
        }
        if let Some(photo) = events.propose {
            self.ask_nearby(vec![photo]);
        }
        if events.location {
            let targets = self.menu_targets.clone();
            self.open_location_editor(targets);
        }
        if events.reveal {
            if let Some(path) = self.menu_targets.first() {
                platform::show_in_folder(path);
            }
        }
    }
}
