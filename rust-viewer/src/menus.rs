//! The menus. The menu bar is sorted by what it acts on: File (the app and
//! what is open), Edit (the selection, the last change), View (the window),
//! Photos (the selected photos) and Help. It holds only what has no button
//! that is always on screen; views and panels are switched in the top row.
//!
//! The Photos menu, the photo's right-click menu and the thumbnail's
//! right-click menu are one list (`photo_entries`). Every entry is a
//! `menu_line`: its icon or tick, its name, its key.
//!
//! On a Mac the menu bar is not in the window but at the top of the screen,
//! where macOS draws it (`mac_menus.rs`).

use super::*;

/// The menus of the menu bar, in order: popup, key, title.
pub(super) const MENUS: [(&str, &str, &str); 5] = [
    (FILE_POPUP, "bar-file", "menu.file"),
    (EDIT_POPUP, "bar-edit", "menu.edit"),
    (VIEW_POPUP, "bar-view", "menu.view"),
    (PHOTOS_POPUP, "bar-photos", "menu.photos"),
    (HELP_POPUP, "bar-help", "menu.help"),
];

/// Where the entries of a menu go. What a menu holds is written down once,
/// for every place it is shown in.
pub(super) enum Menu<'a> {
    /// Drawn in the window.
    Drawn(&'a mut egui::Ui),
    /// Taken down for the menu bar of a Mac.
    #[cfg(target_os = "macos")]
    Listed(&'a mut mac_menus::Listed),
}
impl Menu<'_> {
    /// An entry: its mark, its name, and the key of `command`. Returns
    /// whether it was chosen.
    pub(super) fn entry(&mut self, app: &PhotoApp, mark: Mark, label: &str, command: Option<Command>, enabled: bool, hint: Option<&str>) -> bool {
        match self {
            Self::Drawn(ui) => app.menu_line(ui, mark, label, command, enabled, hint),
            #[cfg(target_os = "macos")]
            Self::Listed(menu) => menu.entry(app, mark, label, command, enabled, hint),
        }
    }
    /// An entry with a menu of its own beside it. Returns what `add` does,
    /// while that menu is shown.
    pub(super) fn below<R>(&mut self, app: &PhotoApp, mark: Mark, label: &str, enabled: bool, add: impl FnOnce(&mut Menu) -> R) -> Option<R> {
        match self {
            Self::Drawn(ui) => app.submenu_line(ui, mark, label, enabled, |ui| add(&mut Menu::Drawn(ui))),
            #[cfg(target_os = "macos")]
            Self::Listed(menu) => menu.below(label, enabled, add),
        }
    }
    /// A line between two groups of entries.
    pub(super) fn line(&mut self) {
        match self {
            Self::Drawn(ui) => {
                ui.separator();
            }
            #[cfg(target_os = "macos")]
            Self::Listed(menu) => menu.line(),
        }
    }
    /// What the menu is about, above its entries.
    fn title(&mut self, text: &str) {
        match self {
            Self::Drawn(ui) => {
                ui.add(egui::Label::new(RichText::new(text).size(theme::SMALL).color(pal().muted)).truncate());
            }
            #[cfg(target_os = "macos")]
            Self::Listed(menu) => menu.title(text),
        }
    }
    /// Whether the preferences and About are in this menu bar's File and
    /// Help. A Mac has them in a menu of its own, the program's.
    fn holds_the_program(&self) -> bool {
        matches!(self, Self::Drawn(_))
    }
}

/// What an entry of the photo list asks for. The caller carries it out,
/// for the photos it means.
#[derive(Clone, Copy)]
pub(super) enum PhotoAsk {
    Command(Command),
    /// A rating for every photo the menu is for.
    Rate(u8),
    /// A flag for every photo the menu is for.
    Flag(&'static str),
    Transfer(transfer::Mode),
    Location,
    Reveal,
    Position(place::Ask),
}

impl PhotoApp {
    /// The menu bar. With one menu open, the pointer moving onto another
    /// opens that one.
    pub(super) fn menu_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let any_open = MENUS.iter().any(|menu| egui::Popup::is_id_open(&ctx, Id::unique(menu.0)));
        for (popup, key, title) in MENUS {
            let id = Id::unique(popup);
            let open = egui::Popup::is_id_open(&ctx, id);
            let response = island_text(ui, key, t(title), 0., open);
            if response.clicked() {
                egui::Popup::toggle_id(&ctx, id);
                if popup == PHOTOS_POPUP {
                    // Its position entries need the photos' positions.
                    self.ensure_index();
                }
            } else if any_open && !open && response.hovered() {
                egui::Popup::open_id(&ctx, id);
            }
            popup_below(id, &response, |ui| {
                popup_style(ui, 250.);
                // A menu is as wide as its longest entry; nothing wraps.
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                // One that is taller than the window scrolls.
                let room = (ctx.content_rect().bottom() - response.rect.bottom() - 16.).max(120.);
                egui::ScrollArea::vertical().max_height(room).min_scrolled_height(room).show(ui, |ui| self.fill_menu(popup, &mut Menu::Drawn(ui)));
            });
        }
    }
    /// What one of the menus holds.
    pub(super) fn fill_menu(&mut self, popup: &str, menu: &mut Menu) {
        match popup {
            FILE_POPUP => self.file_menu(menu),
            EDIT_POPUP => self.edit_menu(menu),
            VIEW_POPUP => self.view_menu(menu),
            PHOTOS_POPUP => self.shown_photo_menu(menu),
            #[cfg(target_os = "macos")]
            platform::PROGRAM_MENU => self.program_menu(menu),
            _ => self.help_menu(menu),
        }
    }
    /// What the app has in the first menu of a Mac, the one that has its name.
    #[cfg(target_os = "macos")]
    fn program_menu(&mut self, menu: &mut Menu) {
        if menu.entry(self, Mark::None, t("about.menu"), None, true, None) {
            self.about = true;
        }
        menu.line();
        if menu.entry(self, Mark::None, t("command.preferences"), Some(Command::Preferences), true, None) {
            self.open_preferences();
        }
    }
    /// Opening, the recent folders, export and the preferences.
    fn file_menu(&mut self, menu: &mut Menu) {
        if !self.settings.last_folder.is_empty() {
            menu.title(&self.settings.last_folder);
            menu.line();
        }
        if menu.entry(self, Mark::Icon(IslandIcon::Folder), t("command.open-folder"), Some(Command::OpenFolder), true, None) {
            self.open_dialog(true);
        }
        if menu.entry(self, Mark::Icon(IslandIcon::Photo), t("command.open-images"), Some(Command::OpenImages), true, None) {
            self.open_dialog(false);
        }
        let recent: Vec<String> = self
            .settings
            .recent_folders
            .iter()
            .filter(|f| !library::same_place(f, &self.settings.last_folder))
            .filter(|f| Path::new(f).is_dir())
            .cloned()
            .collect();
        let chosen = menu.below(self, Mark::Icon(IslandIcon::History), t("toolbar.recent"), !recent.is_empty(), |menu| {
            let mut chosen = None;
            for folder in &recent {
                let name = Path::new(folder).file_name().map_or_else(|| folder.clone(), |n| n.to_string_lossy().into_owned());
                if menu.entry(self, Mark::None, &name, None, true, Some(folder)) {
                    chosen = Some(folder.clone());
                }
            }
            chosen
        });
        if let Some(folder) = chosen.flatten() {
            self.browser();
            self.open_paths(vec![PathBuf::from(folder)], false);
        }
        menu.line();
        if menu.entry(self, Mark::Icon(IslandIcon::Export), t("menu.export"), Some(Command::Export), true, None) {
            self.export();
        }
        if menu.holds_the_program() {
            menu.line();
            if menu.entry(self, Mark::Icon(IslandIcon::Settings), t("command.preferences"), Some(Command::Preferences), true, None) {
                self.dialogs.open_preferences(&self.settings.preferences);
            }
        }
    }
    /// The last keyword change, and the selection.
    fn edit_menu(&mut self, menu: &mut Menu) {
        if menu.entry(self, Mark::Icon(IslandIcon::Undo), t("command.undo-keywords"), Some(Command::UndoKeywords), self.can_undo_keywords(), None) {
            self.run_command(Command::UndoKeywords);
        }
        menu.line();
        let photos = !self.visible.is_empty() && !self.comparing();
        if menu.entry(self, Mark::Icon(IslandIcon::SelectAll), t("command.select-all"), Some(Command::SelectAll), photos, None) {
            self.run_command(Command::SelectAll);
        }
        if menu.entry(self, Mark::Icon(IslandIcon::Deselect), t("command.select-none"), Some(Command::SelectNone), photos, None) {
            self.run_command(Command::SelectNone);
        }
    }
    /// The window: the photo alone, the panels, fullscreen, the slideshow,
    /// the info overlay and what the thumbnails show. The views, the
    /// panels and the zoom have their buttons in the top row.
    fn view_menu(&mut self, menu: &mut Menu) {
        let photo = self.current.is_some();
        // With the photo alone there is no menu bar in the window. That of a
        // Mac stays.
        let panels = !self.focused && !self.fullscreen;
        if menu.entry(self, Mark::Icon(IslandIcon::Photo), t("menu.photo_only"), Some(Command::Loupe), photo && !self.focused, None) {
            self.run_command(Command::Loupe);
        }
        if menu.entry(self, Mark::Tick(self.distraction), t("menu.hide_panels"), Some(Command::TogglePanels), panels, None) {
            self.distraction = !self.distraction;
        }
        if menu.entry(self, Mark::Tick(self.window_fullscreen), t("menu.window_fullscreen"), Some(Command::WindowFullscreen), true, None) {
            self.set_window_fullscreen(!self.window_fullscreen);
        }
        let slideshow = if self.slideshow { t("menu.slideshow_stop") } else { t("menu.slideshow_start") };
        if menu.entry(self, Mark::Icon(IslandIcon::Play(true)), slideshow, Some(Command::Play), photo, None) {
            self.start_or_stop_slideshow();
        }
        menu.line();
        let shown = self.settings.preferences.overlay.shown;
        let overlay = menu.below(self, Mark::Icon(IslandIcon::Overlay), t("menu.overlay"), true, |menu| {
            let mut chosen = None;
            for (set, label) in [t("menu.overlay_off"), t("overlay.set1"), t("overlay.set2")].into_iter().enumerate() {
                if menu.entry(self, Mark::Tick(shown as usize == set), label, None, true, (set == 0).then(|| t("menu.overlay_hint"))) {
                    chosen = Some(set as u8);
                }
            }
            chosen
        });
        if let Some(set) = overlay.flatten() {
            self.settings.preferences.overlay.shown = set;
            self.save_settings();
        }
        let (badges, keywords) = (self.settings.preferences.gps_markers, self.settings.preferences.tile_keywords);
        let thumbnails = menu.below(self, Mark::Icon(IslandIcon::Grid), t("menu.thumbnails"), true, |menu| {
            if menu.entry(self, Mark::Tick(badges), t("command.gps-markers"), Some(Command::GpsMarkers), true, None) {
                Some(Command::GpsMarkers)
            } else if menu.entry(self, Mark::Tick(keywords), t("command.tile-keywords"), Some(Command::TileKeywords), true, None) {
                Some(Command::TileKeywords)
            } else {
                None
            }
        });
        if let Some(command) = thumbnails.flatten() {
            self.run_command(command);
        }
    }
    fn help_menu(&mut self, menu: &mut Menu) {
        if menu.entry(self, Mark::Icon(IslandIcon::Keyboard), t("command.help"), Some(Command::Help), true, None) {
            self.help = true;
        }
        if menu.holds_the_program() {
            menu.line();
            // The licences are in the About window.
            if menu.entry(self, Mark::None, t("about.menu"), None, true, None) {
                self.about = true;
            }
        }
    }
    /// The photo list for the photo shown (or the active side while
    /// comparing): the Photos menu and the photo's right-click menu.
    pub(super) fn shown_photo_menu(&mut self, menu: &mut Menu) {
        let photo = self.review_target();
        let targets = self.transfer_targets();
        if let Some(ask) = self.photo_entries(menu, photo.as_deref(), &targets) {
            self.photo_asked(ask);
        }
    }
    /// Carry out what the photo list asked for the photo shown.
    fn photo_asked(&mut self, ask: PhotoAsk) {
        match ask {
            PhotoAsk::Command(command) => self.run_command(command),
            PhotoAsk::Rate(stars) => self.rate_photos(&self.review_targets(), stars),
            PhotoAsk::Flag(flag) => self.flag_photos(&self.review_targets(), flag),
            PhotoAsk::Transfer(mode) => self.transfer(mode, self.transfer_targets()),
            PhotoAsk::Location => self.open_location_editor(Vec::new()),
            PhotoAsk::Reveal => {
                if let Some(photo) = self.review_target() {
                    platform::show_in_folder(&photo);
                }
            }
            PhotoAsk::Position(ask) => {
                let targets = self.transfer_targets();
                self.coordinates_asked(ask, &targets);
            }
        }
    }
    /// The photos a rating or flag from a menu is for: the selection, or the
    /// photo in view where only one is shown (photo-only view, Compare).
    pub(super) fn review_targets(&self) -> Vec<PathBuf> {
        let targets = self.transfer_targets();
        if targets.is_empty() { self.review_target().into_iter().collect() } else { targets }
    }
    /// What can be done with photos: rate and flag `targets` (the selection,
    /// or the photo alone), the keywords and location of `photo`, and copy,
    /// move or show `targets`. The same list, in the same order, wherever it
    /// is shown.
    pub(super) fn photo_entries(&self, menu: &mut Menu, photo: Option<&Path>, targets: &[PathBuf]) -> Option<PhotoAsk> {
        let mut ask = None;
        let enabled = photo.is_some();
        let rated: Vec<&Path> = if targets.is_empty() { photo.into_iter().collect() } else { targets.iter().map(PathBuf::as_path).collect() };
        // A value is ticked when every photo the menu is for has it.
        let all = |value: &dyn Fn(&Path) -> bool| !rated.is_empty() && rated.iter().all(|photo| value(photo));
        // With several photos, the entry says how many it changes.
        let titled = |key: &str| {
            if rated.len() > 1 { format!("{} · {}", t(key), tn("filter.photos", rated.len())) } else { t(key).to_owned() }
        };
        let rating = menu.below(self, Mark::Star, &titled("menu.rating"), enabled, |menu| {
            let mut chosen = None;
            for stars in 0..=5u8 {
                let label = if stars == 0 { t("menu.no_rating").to_owned() } else { tn("rating.stars", stars as usize) };
                let on = all(&|photo: &Path| self.reviews.rating(photo) == stars);
                // The key rates the photo in view only, so it is not shown
                // as this entry's key when the entry rates several.
                let key = (rated.len() == 1).then_some(Command::Rate(stars));
                if menu.entry(self, Mark::Tick(on), &label, key, true, None) {
                    chosen = Some(PhotoAsk::Rate(stars));
                }
            }
            chosen
        });
        let flag = menu.below(self, Mark::Flag("pick"), &titled("menu.flag"), enabled, |menu| {
            let mut chosen = None;
            for (value, label, command) in [
                ("pick", t("review.pick"), Command::Pick),
                ("none", t("menu.no_flag"), Command::Unflag),
                ("reject", t("review.reject"), Command::Reject),
            ] {
                let on = all(&|photo: &Path| {
                    let flag = self.reviews.flag(photo);
                    (if flag.is_empty() { "none" } else { flag }) == value
                });
                let key = (rated.len() == 1).then_some(command);
                if menu.entry(self, Mark::Tick(on), label, key, true, None) {
                    chosen = Some(PhotoAsk::Flag(value));
                }
            }
            chosen
        });
        if let Some(chosen) = rating.flatten().or(flag.flatten()) {
            ask = Some(chosen);
        }
        menu.line();
        if menu.entry(self, Mark::Icon(IslandIcon::TagPlus), t("menu.keywords"), Some(Command::Keywords), enabled, None) {
            ask = Some(PhotoAsk::Command(Command::Keywords));
        }
        if menu.entry(self, Mark::Icon(IslandIcon::MapPin), t("command.location"), Some(Command::Location), enabled, None) {
            ask = Some(PhotoAsk::Location);
        }
        let position = menu.below(self, Mark::Icon(IslandIcon::Coordinates), t("menu.position"), enabled, |menu| photo.and_then(|photo| self.coordinates_menu(menu, photo, targets)));
        if let Some(position) = position.flatten() {
            ask = Some(PhotoAsk::Position(position));
        }
        menu.line();
        let some = !targets.is_empty();
        if menu.entry(self, Mark::Icon(IslandIcon::Copy), t("command.copy-to-folder"), Some(Command::CopyToFolder), some, None) {
            ask = Some(PhotoAsk::Transfer(transfer::Mode::Copy));
        }
        if menu.entry(self, Mark::Icon(IslandIcon::Move), t("command.move-to-folder"), Some(Command::MoveToFolder), some, None) {
            ask = Some(PhotoAsk::Transfer(transfer::Mode::Move));
        }
        if menu.entry(self, Mark::Icon(IslandIcon::Explorer), t("menu.explorer"), None, some, None) {
            ask = Some(PhotoAsk::Reveal);
        }
        ask
    }
    /// The zoom in percent; it opens the photo's size and turn: the zoom
    /// steps, the three sizes a photo is usually wanted at (the one in use
    /// ticked) and the turns. The wheel zooms at the pointer and a
    /// double-click toggles 100%, so the steps need no buttons of their own.
    pub(super) fn zoom_menu(&mut self, ui: &mut egui::Ui, key: &str, popup: &str) {
        let id = Id::unique(popup);
        let open = egui::Popup::is_id_open(ui.ctx(), id);
        let text = format!("{:.0}%", self.view.zoom * self.ctx.pixels_per_point() * 100.);
        let mut response = island_dropdown(ui, key, &text, 62., open);
        if !open {
            response = response.on_hover_text(t("toolbar.zoom_menu"));
        }
        if response.clicked() {
            egui::Popup::toggle_id(ui.ctx(), id);
        }
        popup_below(id, &response, |ui| {
            popup_style(ui, 230.);
            let sizing = self.view.sizing;
            let mut asked = None;
            for (mark, label, command) in [
                (Mark::Icon(IslandIcon::Plus), t("command.zoom-in"), Command::ZoomIn),
                (Mark::Icon(IslandIcon::Minus), t("command.zoom-out"), Command::ZoomOut),
            ] {
                if self.menu_line(ui, mark, label, Some(command), true, None) {
                    asked = Some(command);
                }
            }
            ui.separator();
            for (on, label, command) in [
                (sizing == Sizing::Fit, t("command.fit"), Command::Fit),
                (sizing == Sizing::Fill, t("command.fill"), Command::Fill),
                (false, t("command.actual-pixels"), Command::ActualPixels),
            ] {
                if self.menu_line(ui, Mark::Tick(on), label, Some(command), true, None) {
                    asked = Some(command);
                }
            }
            ui.separator();
            for (mark, label, command) in [
                (Mark::Icon(IslandIcon::Rotate), t("command.rotate-right"), Command::RotateRight),
                (Mark::Icon(IslandIcon::RotateLeft), t("command.rotate-left"), Command::RotateLeft),
            ] {
                if self.menu_line(ui, mark, label, Some(command), true, None) {
                    asked = Some(command);
                }
            }
            if let Some(command) = asked {
                self.run_command(command);
            }
        });
    }
    /// The floating toolbar's More: what the toolbar leaves out at its
    /// width, the photo list, and, as the menu bar is not there, opening,
    /// the preferences and the shortcuts.
    pub(super) fn toolbar_menu(&mut self, ui: &mut egui::Ui, layout: IslandLayout) {
        let mut asked = None;
        if !layout.show_zoom_steps {
            for (mark, label, command) in [
                (Mark::Icon(IslandIcon::Plus), t("command.zoom-in"), Command::ZoomIn),
                (Mark::Icon(IslandIcon::Minus), t("command.zoom-out"), Command::ZoomOut),
            ] {
                if self.menu_line(ui, mark, label, Some(command), true, None) {
                    asked = Some(command);
                }
            }
        }
        if !layout.show_rotate && self.menu_line(ui, Mark::Icon(IslandIcon::Rotate), t("command.rotate-right"), Some(Command::RotateRight), true, None) {
            asked = Some(Command::RotateRight);
        }
        if !layout.show_info && self.menu_line(ui, Mark::Tick(self.viewer_info), t("command.info"), Some(Command::Info), true, None) {
            asked = Some(Command::Info);
        }
        let animated = self.image.as_ref().is_some_and(|d| d.frames.len() > 1);
        let slideshow = if self.slideshow { t("menu.slideshow_stop") } else { t("menu.slideshow_start") };
        if self.menu_line(ui, Mark::Icon(IslandIcon::Play(true)), slideshow, (!animated).then_some(Command::Play), true, None) {
            self.start_or_stop_slideshow();
        }
        ui.separator();
        self.shown_photo_menu(&mut Menu::Drawn(ui));
        ui.separator();
        for (mark, label, command) in [
            (Mark::Icon(IslandIcon::Photo), t("command.open-images"), Command::OpenImages),
            (Mark::Icon(IslandIcon::Folder), t("command.open-folder"), Command::OpenFolder),
            (Mark::Icon(IslandIcon::Settings), t("command.preferences"), Command::Preferences),
            (Mark::Icon(IslandIcon::Keyboard), t("command.help"), Command::Help),
        ] {
            if self.menu_line(ui, mark, label, Some(command), true, None) {
                asked = Some(command);
            }
        }
        if let Some(command) = asked {
            self.run_command(command);
        }
    }
    /// The slideshow starts from the photo shown, or stops.
    pub(super) fn start_or_stop_slideshow(&mut self) {
        self.slideshow = !self.slideshow;
        self.slide_due = Instant::now() + Duration::from_secs(self.settings.preferences.slideshow_seconds as u64);
    }
}
