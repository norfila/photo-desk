//! The info overlay: a few lines about the photo, drawn over one of its top
//! corners. As in Lightroom, I steps through two sets of lines and none.
//! Which lines a set holds, and the corner, are chosen in the preferences.

use super::*;

impl PhotoApp {
    /// I: the next set, or none after the second.
    pub(super) fn step_overlay(&mut self) {
        let overlay = &mut self.settings.preferences.overlay;
        overlay.shown = (overlay.shown + 1) % 3;
        let shown = overlay.shown;
        self.save_settings();
        // Where no photo is on screen to show it, say what one will show.
        let photo = (self.folder_view == FolderView::Photo || self.focused || self.fullscreen) && !self.comparing();
        if !photo {
            self.notice(t(["overlay.off", "overlay.shown1", "overlay.shown2"][shown as usize]));
        }
    }
    /// The overlay is in the top left corner (where "loading detail" would be).
    pub(super) fn overlay_on_left(&self) -> bool {
        let overlay = &self.settings.preferences.overlay;
        overlay.shown > 0 && !overlay.right
    }
    /// Ask for everything the photo's file says, unless it is known or on
    /// its way. The information panel and the overlay both show it.
    pub(super) fn want_information(&mut self, path: &Path) {
        // The panel may ask for one photo (the compare view's other side)
        // while the overlay asks for another: each is asked for once.
        if !self.information_cache.contains_key(path)
            && !self.information_pending.contains(path)
            && self.information_request.send(path.to_path_buf()).is_ok()
        {
            self.information_pending.insert(path.to_path_buf());
        }
    }
    /// Each frame a photo is drawn: the overlay's lines need its details.
    pub(super) fn overlay_frame(&mut self) {
        if self.settings.preferences.overlay.shown > 0 {
            if let Some(path) = self.current.clone() {
                self.want_information(&path);
            }
        }
    }
    /// The lines of the set that shows, for the shown photo. A line the
    /// photo has nothing for is left out.
    pub(super) fn overlay_lines(&self) -> Vec<String> {
        let overlay = &self.settings.preferences.overlay;
        let (Some(path), 1..=2) = (&self.current, overlay.shown) else {
            return Vec::new();
        };
        // What the decoder found, what the file says in full, and what the
        // folder's index read: the first that knows a value.
        let sources = [
            self.image.as_ref().map(|image| &image.metadata),
            self.information_cache.get(path).and_then(|read| read.as_ref().ok()),
            self.metadata.get(path),
        ];
        let get = |key: &str| {
            sources.iter().flatten().find_map(|metadata| metadata.get(key).map(|value| value.trim()).filter(|value| !value.is_empty())).map(str::to_owned)
        };
        let both = |first: Option<String>, second: Option<String>, join: &dyn Fn(&str, &str) -> String| match (first, second) {
            (Some(first), Some(second)) => Some(join(&first, &second)),
            (one, other) => one.or(other),
        };
        let focal = || get("focal_length").map(|length| length.replace(".0 mm", " mm"));
        let line = |item: &str| -> Option<String> {
            match item {
                "none" => None,
                "file_name" => Some(file_name(path)),
                "folder" => path.parent().map(file_name).filter(|name| !name.is_empty()),
                "captured_at" => get("captured_at").map(|taken| {
                    // "2026:06:03 07:15:00": the date as dates are shown, and the time to the minute.
                    let time = taken.split_whitespace().nth(1).and_then(|time| time.get(..5)).unwrap_or_default();
                    format!("{}  {time}", crate::filters::value_label("captured_at", &taken)).trim_end().to_owned()
                }),
                "exposure_line" => both(
                    both(get("exposure"), get("aperture"), &|exposure, aperture| tf("overlay.exposure_at", &[("exposure", exposure), ("aperture", aperture)])),
                    get("iso").map(|iso| format!("ISO {iso}")),
                    &|exposure, iso| format!("{exposure}, {iso}"),
                ),
                "iso" => get("iso").map(|iso| format!("ISO {iso}")),
                "focal_lens" => both(focal(), get("lens"), &|length, lens| format!("{length} ({lens})")),
                "focal_length" => focal(),
                "position" => match self.place.pending.get(path) {
                    Some(changed) => *changed,
                    None => sources.iter().flatten().find_map(|metadata| place::position_in(metadata)),
                }
                .map(|position| position.text()),
                other => get(other),
            }
        };
        overlay.sets[overlay.shown as usize - 1].iter().filter_map(|item| line(item)).collect()
    }
    /// Draw the lines over a top corner of the photo area: the first large,
    /// white with a dark edge so that they read on any photo.
    pub(super) fn paint_overlay(&self, ui: &egui::Ui, area: Rect) {
        let lines = self.overlay_lines();
        if lines.is_empty() {
            return;
        }
        let right = self.settings.preferences.overlay.right;
        let painter = ui.painter_at(area);
        // A line longer than the photo area is wide (many keywords, a
        // description) ends in "…".
        let room = (area.width() - 36.).max(40.);
        let lay = |text: &str, index: usize, colour: Color32| {
            let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), FontId::proportional(if index == 0 { 21. } else { 14. }), colour);
            job.wrap = egui::text::TextWrapping::truncate_at_width(room);
            painter.layout_job(job)
        };
        let drawn: Vec<_> = lines.iter().enumerate().map(|(index, text)| (lay(text, index, theme::OVERLAY_TEXT), lay(text, index, theme::OVERLAY_EDGE))).collect();
        let left = |width: f32| if right { area.right() - 18. - width } else { area.left() + 18. };
        let mut top = area.top() + 14.;
        // The pinned toolbar of the focused view stays where it is: lines
        // that would lie under it start below it. (One that only shows
        // while the pointer is at the top covers them for that moment.)
        if let Some(toolbar) = self.chrome_rect.filter(|_| self.settings.preferences.show_ribbon) {
            let width = drawn.iter().map(|(galley, _)| galley.size().x).fold(0., f32::max);
            let height: f32 = drawn.iter().map(|(galley, _)| galley.size().y + 5.).sum();
            if toolbar.expand(6.).intersects(Rect::from_min_size(egui::pos2(left(width), top), egui::vec2(width, height))) {
                top = toolbar.bottom() + 10.;
            }
        }
        for (index, (galley, edge)) in drawn.into_iter().enumerate() {
            let at = egui::pos2(left(galley.size().x), top);
            for offset in [egui::vec2(-1., -1.), egui::vec2(1., -1.), egui::vec2(-1., 1.), egui::vec2(1., 1.), egui::vec2(0., 2.)] {
                painter.galley(at + offset, edge.clone(), theme::OVERLAY_EDGE);
            }
            top += galley.size().y + if index == 0 { 5. } else { 3. };
            painter.galley(at, galley, theme::OVERLAY_TEXT);
        }
    }
}
