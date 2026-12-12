//! The panel beside the map. A place opened on the map (a click on its
//! group) shows there with one photo large and all of them as thumbnails;
//! with none open, the panel lists the places in view. Also the keys of the
//! Map tab, and the way back to the map from Photo only.

use super::map::{Placed, Pointed, square_uv};
use super::*;
use crate::lang::tnf;
use std::cell::Cell;
use std::rc::Rc;

/// The panel's width when first shown, and the least and most it takes.
const PANEL_WIDTH: f32 = 400.;
const PANEL_WIDTHS: std::ops::RangeInclusive<f32> = 320.0..=760.0;
/// The open place's thumbnails: the least box one is fitted into, and how
/// much larger they may grow to fill the panel's width.
const THUMB: Vec2 = egui::vec2(96., 64.);
const THUMB_GROWTH: f32 = 1.35;
/// A place in the list of those in view: its name, what is said below it,
/// and a line of its photos.
const ROW: f32 = 112.;
const ROW_PHOTO: f32 = 52.;

/// The place opened on the map: its photos in the order they were taken.
/// It is not a filter and not a selection; the rest of the app stays as it
/// is. The photo shown large is the app's current photo.
pub(super) struct OpenPlace {
    pub photos: Vec<PathBuf>,
    /// Where each photo is in `photos`.
    at: HashMap<PathBuf, usize>,
    /// Where the place is on the map, when known: for its description.
    spot: Option<[f64; 2]>,
    summary: Rc<Summary>,
    /// The folder it was opened in.
    scan: u64,
    /// `positions_rev` when its photos were last checked against the map.
    rev: Cell<u64>,
    /// The last of its photos shown large, by its place in `photos`.
    shown: Cell<usize>,
}
impl OpenPlace {
    /// Where `photo` is among the place's photos.
    pub(super) fn index_of(&self, photo: &Path) -> Option<usize> {
        self.at.get(photo).copied()
    }
}
/// What a place is called, and what is said below its name.
pub(super) struct Summary {
    title: String,
    below: String,
}
/// The groups of the level shown, with their photos in the order taken.
pub(super) struct LevelPlaces {
    placed: Rc<Placed>,
    level: usize,
    /// Each group's photos (indices of the located photos), earliest first.
    members: Vec<Vec<usize>>,
    /// The groups in the order of their first photo.
    order: Vec<u32>,
    /// Each group's place in `order`.
    pub rank: Vec<u32>,
}

/// "64.15° N, 21.94° W": where a place is, to a kilometre or so.
/// The open place's thumbnails in a row `room` points wide: as many as fit
/// at the least size, grown to fill the row, though by no more than
/// `THUMB_GROWTH`. A place of few photos keeps them at that size rather
/// than stretching them across.
fn place_tiles(room: f32) -> (usize, tile::Tiles) {
    let least = THUMB.x + tile::BESIDE;
    let columns = ((room / least).floor() as usize).max(1);
    let width = (room / columns as f32).min(least * THUMB_GROWTH).floor() - tile::BESIDE;
    let image = egui::vec2(width, (width * THUMB.y / THUMB.x).round());
    (columns, tile::Tiles { image, request: true, keywords: false })
}

fn spot_text(at: [f64; 2]) -> String {
    let (latitude, longitude) = crate::world::unproject(at);
    let part = |value: f64, positive: &str, negative: &str| {
        let side = if value < 0. { negative } else { positive };
        format!("{}° {side}", lang::decimal(&format!("{:.2}", value.abs())))
    };
    format!("{}, {}", part(latitude, t("map.north"), t("map.south")), part(longitude, t("map.east"), t("map.west")))
}

impl PhotoApp {
    /// The groups of `level` with their photos, worked out once for each
    /// level and set of groups.
    pub(super) fn level_places(&mut self, placed: &Rc<Placed>, level: usize) -> Rc<LevelPlaces> {
        if let Some(known) = self.map.places.as_ref().filter(|known| Rc::ptr_eq(&known.placed, placed) && known.level == level) {
            return known.clone();
        }
        let members = placed.groups.members_in_order(level, &placed.by_time);
        let mut order: Vec<u32> = (0..members.len() as u32).collect();
        let mut first = vec![usize::MAX; members.len()];
        for (at, &photo) in placed.by_time.iter().enumerate() {
            let group = placed.groups.group_of(level, photo) as usize;
            first[group] = first[group].min(at);
        }
        order.sort_by_key(|&group| first[group as usize]);
        let mut rank = vec![0; members.len()];
        for (at, &group) in order.iter().enumerate() {
            rank[group as usize] = at as u32;
        }
        let places = Rc::new(LevelPlaces { placed: placed.clone(), level, members, order, rank });
        self.map.places = Some(places.clone());
        self.map.summaries.clear();
        places
    }
    /// What a place of photos (in the order taken) is called: the cities
    /// they were taken in, the most frequent two; else its days. Below it
    /// the days (or, for a place without a name, where it is), the hours of
    /// a single day, and how many photos. Nothing is looked up online.
    fn place_summary(&self, photos: &[&Path], at: Option<[f64; 2]>) -> Summary {
        let mut seen: HashMap<&str, usize> = HashMap::new();
        for photo in photos {
            if let Some(city) = self.metadata.get(*photo).and_then(|m| m.get("city")).map(|city| city.trim()).filter(|city| !city.is_empty()) {
                *seen.entry(city).or_default() += 1;
            }
        }
        // The most frequent first; between equals, by name, so the title
        // does not change from one time to the next.
        let mut cities: Vec<(&str, usize)> = seen.into_iter().collect();
        cities.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        let name = cities.iter().take(2).map(|(city, _)| *city).collect::<Vec<_>>().join(" · ");
        // "2026:11:06 13:23:00": the day and the time of day.
        let taken: Vec<(String, &str)> = photos
            .iter()
            .filter_map(|photo| self.metadata.get(*photo)?.get("captured_at"))
            .filter(|taken| taken.as_bytes().get(4) == Some(&b':'))
            .filter_map(|taken| Some((taken.get(..10)?.replace(':', "-"), taken.get(11..16)?)))
            .collect();
        let (days, hours) = match (taken.first(), taken.last()) {
            (Some(first), Some(last)) if first.0 == last.0 => {
                let hours = if first.1 == last.1 { first.1.to_owned() } else { format!("{}–{}", first.1, last.1) };
                (lang::date(&first.0), hours)
            }
            (Some(first), Some(last)) => (format!("{} – {}", lang::date(&first.0), lang::date(&last.0)), String::new()),
            _ => (String::new(), String::new()),
        };
        let count = tn("filter.photos", photos.len());
        let spot = at.map(spot_text).unwrap_or_default();
        let (title, below) = if !name.is_empty() {
            (name, vec![days, hours, count])
        } else if !days.is_empty() {
            (days, vec![spot, hours, count])
        } else {
            (count, vec![spot])
        };
        Summary { title, below: below.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ") }
    }
    /// What the panel says of a group of the level shown, kept while the
    /// level and the groups stay.
    fn group_summary(&mut self, places: &LevelPlaces, group: u32) -> Rc<Summary> {
        if let Some(known) = self.map.summaries.get(&group) {
            return known.clone();
        }
        let photos: Vec<&Path> = places.members[group as usize].iter().map(|&i| places.placed.located[i].path.as_path()).collect();
        let at = places.placed.groups.level(places.level)[group as usize].at;
        let summary = Rc::new(self.place_summary(&photos, Some(at)));
        self.map.summaries.insert(group, summary.clone());
        summary
    }

    /// Opens a group of the level shown in the panel. `follow`: the map
    /// comes to it (stepping from place to place); else it stays.
    pub(super) fn open_group(&mut self, placed: &Rc<Placed>, level: usize, group: u32, at: Option<PathBuf>, follow: bool) {
        let places = self.level_places(placed, level);
        let photos = places.members[group as usize].iter().map(|&i| placed.located[i].path.clone()).collect();
        let marker = &placed.groups.level(level)[group as usize];
        let (cover, spot) = (placed.located[marker.cover as usize].path.clone(), marker.at);
        let summary = self.group_summary(&places, group);
        self.open_place(photos, Some(spot), summary, at, cover, follow);
    }
    /// Opens photos in the panel (from the right-click menu), in the order
    /// they were taken.
    pub(super) fn open_photos(&mut self, mut photos: Vec<PathBuf>) {
        photos.sort_by_cached_key(|photo| self.metadata.get(photo).and_then(|m| m.get("captured_at")).map_or("~", String::as_str).to_owned());
        // Where they are: the middle of their positions.
        let at = self.known_placed().and_then(|placed| {
            let points: Vec<[f64; 2]> = photos.iter().filter_map(|path| placed.index.get(path)).map(|&i| placed.located[i].at).collect();
            let n = points.len() as f64;
            (n > 0.).then(|| [points.iter().map(|p| p[0]).sum::<f64>() / n, points.iter().map(|p| p[1]).sum::<f64>() / n])
        });
        let summary = Rc::new(self.place_summary(&photos.iter().map(PathBuf::as_path).collect::<Vec<_>>(), at));
        if let Some(first) = photos.first().cloned() {
            self.open_place(photos, at, summary, None, first, false);
        }
    }
    /// Opens a place: at `at`; else at the shown photo, when it is one of
    /// its photos; else at `cover`.
    fn open_place(&mut self, photos: Vec<PathBuf>, spot: Option<[f64; 2]>, summary: Rc<Summary>, at: Option<PathBuf>, cover: PathBuf, follow: bool) {
        let open = self.place_of(photos, spot, summary);
        let kept = self.current.clone().filter(|current| open.index_of(current).is_some());
        let shown = at.or(kept).unwrap_or(cover);
        open.shown.set(open.index_of(&shown).unwrap_or(0));
        self.map.open = Some(Rc::new(open));
        self.map.scrolled_to = None;
        if !follow {
            // The map stays where it is, even for a photo near its edge.
            self.map.followed = Some(shown.clone());
        }
        self.select(shown);
    }
    /// A place of these photos, as the map has them now.
    fn place_of(&self, photos: Vec<PathBuf>, spot: Option<[f64; 2]>, summary: Rc<Summary>) -> OpenPlace {
        let at = photos.iter().enumerate().map(|(i, photo)| (photo.clone(), i)).collect();
        OpenPlace { photos, at, spot, summary, scan: self.scan_token, rev: Cell::new(self.positions_rev), shown: Cell::new(0) }
    }
    pub(super) fn close_place(&mut self) {
        self.map.open = None;
        self.map.opened = None;
    }
    /// Photos that left the map since the place was opened (hidden by the
    /// filter, moved to another folder, their position taken away) leave
    /// the place too; with none left it closes. When the photo shown large
    /// was one of them, the one after it is shown, else the one before,
    /// while the place is in use.
    fn keep_place_current(&mut self, open: &OpenPlace) {
        open.rev.set(self.positions_rev);
        let mut kept = vec![false; open.photos.len()];
        for path in &self.visible {
            if let Some(i) = open.index_of(path) {
                kept[i] = self.position_of(path).is_some();
            }
        }
        if kept.iter().all(|&kept| kept) {
            return;
        }
        let photos: Vec<PathBuf> = open.photos.iter().zip(&kept).filter(|(_, kept)| **kept).map(|(photo, _)| photo.clone()).collect();
        if photos.is_empty() {
            self.close_place();
            return;
        }
        let was = open.shown.get();
        let shown_left = !kept[was] && self.current.as_deref().is_none_or(|current| open.index_of(current).is_none_or(|i| !kept[i]));
        let next = (shown_left && self.place_in_use())
            .then(|| (was..kept.len()).find(|&i| kept[i]).or_else(|| (0..was).rev().find(|&i| kept[i])))
            .flatten()
            .map(|i| open.photos[i].clone());
        let summary = Rc::new(self.place_summary(&photos.iter().map(PathBuf::as_path).collect::<Vec<_>>(), open.spot));
        let place = self.place_of(photos, open.spot, summary);
        let shown = next.as_deref().or(self.current.as_deref()).and_then(|photo| place.index_of(photo));
        place.shown.set(shown.unwrap_or(0));
        self.map.open = Some(Rc::new(place));
        if let Some(path) = next {
            self.selection.clear();
            self.select(path);
        }
    }
    /// The groups of `level` that hold photos of the open place, worked out
    /// once for each place, level and set of groups.
    pub(super) fn opened_groups(&mut self, open: &Rc<OpenPlace>, placed: &Rc<Placed>, level: usize) -> Rc<HashSet<u32>> {
        if let Some((_, _, _, groups)) = self.map.opened.as_ref().filter(|(o, p, l, _)| Rc::ptr_eq(o, open) && Rc::ptr_eq(p, placed) && *l == level) {
            return groups.clone();
        }
        let groups: Rc<HashSet<u32>> =
            Rc::new(open.photos.iter().filter_map(|path| placed.index.get(path)).map(|&i| placed.groups.group_of(level, i)).collect());
        self.map.opened = Some((open.clone(), placed.clone(), level, groups.clone()));
        groups
    }

    /// The open place's rank among the places of the level shown, in the
    /// order taken (from 1), and how many places there are.
    fn place_rank(&mut self) -> Option<(usize, usize)> {
        let open = self.map.open.clone()?;
        let (placed, level) = (self.known_placed()?, self.map.shown_level?);
        let places = self.level_places(&placed, level);
        let anchor = self.current.as_ref().filter(|current| open.index_of(current).is_some()).or(open.photos.first())?;
        let group = placed.groups.group_of(level, *placed.index.get(anchor)?);
        Some((places.rank[group as usize] as usize + 1, places.order.len()))
    }
    /// Opens the place before (-1) or after (1) the open one, in the order
    /// taken, and the map follows. With none open, the shown photo's place.
    fn step_place(&mut self, step: isize) {
        let (Some(placed), Some(level)) = (self.known_placed(), self.map.shown_level) else {
            return;
        };
        let places = self.level_places(&placed, level);
        let to = match self.place_rank() {
            Some((rank, _)) => rank as isize - 1 + step,
            None => {
                let shown = self.current.as_ref().and_then(|current| placed.index.get(current));
                shown.map_or(0, |&photo| places.rank[placed.groups.group_of(level, photo) as usize] as isize)
            }
        };
        if let Some(&group) = usize::try_from(to).ok().and_then(|to| places.order.get(to)) {
            self.open_group(&placed, level, group, None, true);
        }
    }
    /// Zooms the map to the open place.
    fn zoom_to_place(&mut self) {
        let (Some(open), Some(placed)) = (self.map.open.clone(), self.known_placed()) else {
            return;
        };
        self.map_fit_to(open.photos.iter().filter_map(|path| placed.index.get(path)).map(|&i| placed.located[i].at));
    }

    /// Photo only, opened from the map: Esc and Back come back to it.
    pub(super) fn photo_only_from_map(&mut self) {
        if self.current.is_some() {
            self.focus();
            self.map.back_to_map = true;
        }
    }
    /// Back from Photo only to the map it was opened from; false when it
    /// was not opened from the map.
    pub(super) fn return_to_map(&mut self) -> bool {
        if !std::mem::take(&mut self.map.back_to_map) {
            return false;
        }
        self.show_folder_view(FolderView::Map);
        true
    }
    /// Each frame: Photo only left another way no longer goes back to the
    /// map, a place of another folder is closed, and the open place keeps
    /// to the photos on the map (not while the location editor, with its
    /// own list, is open).
    pub(super) fn map_frame(&mut self) {
        self.map.pointed = None;
        if self.map.back_to_map && !(self.focused && self.folder_view == FolderView::Photo) {
            self.map.back_to_map = false;
        }
        let Some(open) = self.map.open.clone() else {
            return;
        };
        if open.scan != self.scan_token {
            self.close_place();
            return;
        }
        if open.rev.get() != self.positions_rev && self.place.editor.is_none() {
            self.keep_place_current(&open);
        }
        let Some(open) = self.map.open.clone() else {
            return;
        };
        match self.current.as_deref().and_then(|current| open.index_of(current)) {
            Some(at) => open.shown.set(at),
            // A photo picked elsewhere (in the grid, or in the location
            // editor) closes the place on the map, which then shows where
            // that photo is.
            None if self.map_showing() && !self.location_editing() => self.close_place(),
            None => {}
        }
    }

    /// PageUp and PageDown on the map step from place to place.
    pub(super) fn map_keys(&mut self) {
        if !self.map_showing() || self.location_editing() {
            return;
        }
        let (up, down) = self.ctx.input_mut(|i| {
            (i.consume_key(egui::Modifiers::NONE, egui::Key::PageUp), i.consume_key(egui::Modifiers::NONE, egui::Key::PageDown))
        });
        if up {
            self.step_place(-1);
        } else if down {
            self.step_place(1);
        }
    }
    /// What a command does on the map and in Photo only opened from it.
    /// Returns false for the app's own meaning.
    pub(super) fn map_command(&mut self, command: Command) -> bool {
        match command {
            // Esc steps back: Photo only, then the open place, then the map.
            Command::Exit if self.map.back_to_map && self.focused && !self.fullscreen => self.return_to_map(),
            Command::Exit if self.map_showing() && self.map.open.is_some() => {
                self.close_place();
                true
            }
            Command::Loupe if self.map_showing() && self.current.is_some() => {
                self.photo_only_from_map();
                true
            }
            Command::FirstPhoto | Command::LastPhoto => {
                let Some(open) = self.stepping_place() else {
                    return false;
                };
                let end = if command == Command::FirstPhoto { open.photos.first() } else { open.photos.last() };
                if let Some(path) = end.cloned() {
                    self.selection.clear();
                    self.select(path);
                }
                true
            }
            _ => false,
        }
    }
    /// The open place, while the arrow keys step through its photos: on
    /// the map or in Photo only opened from it, with one of its photos shown.
    fn stepping_place(&self) -> Option<Rc<OpenPlace>> {
        let open = self.map.open.clone()?;
        let inside = self.current.as_deref().is_some_and(|current| open.index_of(current).is_some());
        (self.place_in_use() && inside).then_some(open)
    }
    /// On the map, or in Photo only opened from it: where the open place
    /// is what the photos are stepped through.
    fn place_in_use(&self) -> bool {
        (self.map_showing() && !self.location_editing()) || (self.map.back_to_map && self.focused)
    }
    /// The photo `step` away in the open place, for the arrow keys and the
    /// previous and next buttons, and after a rating that moves on. At
    /// either end they stay.
    pub(super) fn place_step(&self, step: isize) -> Option<PathBuf> {
        let open = self.stepping_place()?;
        let at = open.index_of(self.current.as_deref()?)? as isize + step;
        let to = at.clamp(0, open.photos.len() as isize - 1) as usize;
        Some(open.photos[to].clone())
    }
    /// The next photo of the open place for the slideshow: after the last,
    /// the first again.
    pub(super) fn place_next_around(&self) -> Option<PathBuf> {
        let open = self.stepping_place()?;
        let at = open.index_of(self.current.as_deref()?)?;
        Some(open.photos[(at + 1) % open.photos.len()].clone())
    }
    /// "3 of 37" while the open place's photos are stepped through.
    pub(super) fn place_position(&self) -> Option<(usize, usize)> {
        let open = self.stepping_place()?;
        let at = open.index_of(self.current.as_deref()?)?;
        Some((at + 1, open.photos.len()))
    }

    /// The panel beside the map, while browsing.
    pub(super) fn map_panel(&mut self, root: &mut egui::Ui) {
        egui::Panel::right("map-place")
            .default_size(PANEL_WIDTH)
            .size_range(PANEL_WIDTHS)
            .resizable(true)
            .frame(egui::Frame::new().fill(pal().raised).inner_margin(panel_padding(14, 12, PanelEdge::Left)))
            .show(root, |ui| {
                ui.set_min_width(ui.available_width());
                match self.map.open.clone() {
                    Some(open) => self.open_place_view(ui, &open),
                    None => self.places_in_view(ui),
                }
            });
    }
    /// The open place: its name, the shown photo large, and all its photos.
    fn open_place_view(&mut self, ui: &mut egui::Ui, open: &Rc<OpenPlace>) {
        let rank = self.place_rank();
        let (mut step, mut close, mut zoom, mut photo_only) = (0, false, false, false);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.;
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                close = island_icon(ui, "place-close", IslandIcon::Close, &self.hint(t("map.close"), Command::Exit), true, false).clicked();
                zoom = island_icon(ui, "place-zoom", IslandIcon::Coordinates, t("map.zoom_to_place"), true, false).clicked();
                if let Some((rank, count)) = rank {
                    island_separator(ui);
                    if island_icon(ui, "place-next", IslandIcon::Next, t("map.next_place"), rank < count, false).clicked() {
                        step = 1;
                    }
                    let of = tf("map.step_of", &[("n", &lang::count(rank)), ("count", &lang::count(count))]);
                    ui.label(RichText::new(of).size(theme::SMALL).color(pal().muted));
                    if island_icon(ui, "place-previous", IslandIcon::Previous, t("map.previous_place"), rank > 1, false).clicked() {
                        step = -1;
                    }
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(egui::Label::new(RichText::new(&open.summary.title).size(14.).strong().color(pal().text)).truncate());
                });
            });
        });
        ui.label(RichText::new(&open.summary.below).size(theme::SMALL).color(pal().muted));
        ui.add_space(8.);

        // The shown photo, large: as loaded for the photo view, else its
        // thumbnail while that comes.
        let shown = self.current.clone().filter(|current| open.index_of(current).is_some());
        let width = ui.available_width();
        let (rect, response) = ui.allocate_exact_size(egui::vec2(width, (width * 2. / 3.).round()), Sense::click());
        ui.painter().rect_filled(rect, 4., pal().well);
        let picture = match &shown {
            Some(path) => self.texture.as_ref().map(|texture| (texture.id(), texture.size_vec2())).or_else(|| self.ensure_thumb(path)),
            None => None,
        };
        if let Some((texture, size)) = picture {
            let scale = (rect.width() / size.x).min(rect.height() / size.y);
            ui.painter().image(texture, Rect::from_center_size(rect.center(), size * scale), Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.)), theme::NO_TINT);
        }
        if response.double_clicked() {
            photo_only = true;
        }
        // With the pointer on it: the photos before and after it, and
        // Photo only.
        if shown.is_some() && ui.rect_contains_pointer(rect) {
            let (index, count) = self.place_position().unwrap_or((0, 0));
            let previous = self.hint(t("command.previous"), Command::PreviousPhoto);
            let next = self.hint(t("command.next"), Command::NextPhoto);
            let alone = self.hint(t("map.photo_only"), Command::Loupe);
            let buttons = [
                (rect.left_center() + egui::vec2(22., 0.), "place-photo-previous", IslandIcon::Previous, previous, index > 1),
                (rect.right_center() - egui::vec2(22., 0.), "place-photo-next", IslandIcon::Next, next, index < count),
                (rect.right_top() + egui::vec2(-22., 22.), "place-photo-only", IslandIcon::Fullscreen(false), alone, true),
            ];
            for (at, (center, key, icon, tip, enabled)) in buttons.into_iter().enumerate() {
                ui.painter().circle_filled(center, 16., pal().raised.gamma_multiply(0.9));
                // Over the photo: a child of its own, which leaves the
                // layout below the photo where it is.
                let place = Rect::from_center_size(center, egui::vec2(28., 28.));
                let mut over = ui.new_child(egui::UiBuilder::new().max_rect(place));
                let clicked = island_icon(&mut over, key, icon, &tip, enabled, false).clicked();
                match (clicked, at) {
                    (true, 0) => self.navigate(-1),
                    (true, 1) => self.navigate(1),
                    (true, _) => photo_only = true,
                    _ => {}
                }
            }
        }

        // Its name, when it was taken, which of the place's photos it is,
        // and its rating and flag, which can be set here.
        if let Some(path) = &shown {
            ui.add_space(6.);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some((index, count)) = self.place_position() {
                        let of = tf("map.step_of", &[("n", &lang::count(index)), ("count", &lang::count(count))]);
                        ui.label(RichText::new(of).size(theme::SMALL).color(pal().muted));
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(egui::Label::new(RichText::new(file_name(path)).strong().color(pal().text)).truncate());
                    });
                });
            });
            if let Some(taken) = self.metadata.get(path).and_then(|m| m.get("captured_at")) {
                let day = crate::filters::value_label("captured_at", taken);
                let time = taken.get(11..16).unwrap_or_default();
                ui.label(RichText::new(format!("{day}  {time}")).size(theme::SMALL).color(pal().muted));
            }
            self.review_row(ui);
        }
        ui.add_space(6.);

        // All its photos. A click shows one large; Ctrl and Shift select
        // several among them, as in the grid.
        let mut events = tile::TileEvents::default();
        let scroll_to = shown.clone().filter(|shown| self.map.scrolled_to.as_ref() != Some(shown));
        // The marker the pointer is on in the map: its photos are marked.
        let marked = self.map.hovered_group.zip(self.known_placed()).zip(self.map.shown_level);
        egui::ScrollArea::vertical().id_salt("place-photos").auto_shrink(false).show_viewport(ui, |ui, viewport| {
            let room = ui.available_width();
            let (columns, tiles) = place_tiles(room);
            let size = tiles.size();
            let count = open.photos.len();
            let rows = count.div_ceil(columns);
            // Grown as far as they may, the row is centred.
            let origin = ui.min_rect().min + egui::vec2(((room - columns as f32 * size.x) / 2.).max(0.).floor(), 0.);
            ui.set_min_size(egui::vec2(room, rows as f32 * size.y));
            let place = |index: usize| Rect::from_min_size(origin + egui::vec2((index % columns) as f32 * size.x, (index / columns) as f32 * size.y), size);
            if let Some(index) = scroll_to.as_deref().and_then(|shown| open.index_of(shown)) {
                ui.scroll_to_rect_animation(place(index), None, egui::style::ScrollAnimation::none());
            }
            let top = (viewport.min.y / size.y).floor().max(0.) as usize;
            let bottom = ((viewport.max.y / size.y).ceil().max(0.) as usize).min(rows);
            for index in (top * columns).min(count)..(bottom * columns).min(count) {
                let (rect, photo) = (place(index).shrink(3.), &open.photos[index]);
                self.photo_tile(ui, rect, photo, &tiles, &mut events);
                if ui.rect_contains_pointer(rect) {
                    self.map.pointed = Some(Pointed::Photo(photo.clone()));
                }
                let in_marked = marked.as_ref().is_some_and(|((group, placed), level)| {
                    placed.index.get(photo).is_some_and(|&i| placed.groups.group_of(*level, i) == *group)
                });
                if in_marked {
                    ui.painter().rect_stroke(rect, 5., Stroke::new(1.5_f32, pal().accent.gamma_multiply(0.7)), egui::StrokeKind::Inside);
                }
            }
        });
        if scroll_to.is_some() {
            self.map.scrolled_to = scroll_to;
        }
        let was_alone = self.focused;
        self.tile_events_among(events, Some(&open.photos));
        if self.focused && !was_alone {
            // A double-click on a thumbnail: Photo only, back to the map after.
            self.map.back_to_map = true;
        }

        if close {
            self.close_place();
        }
        if step != 0 {
            self.step_place(step);
        }
        if zoom {
            self.zoom_to_place();
        }
        if photo_only {
            self.photo_only_from_map();
        }
    }
    /// With no place open: the places in view, in the order taken, each
    /// with a line of its photos.
    fn places_in_view(&mut self, ui: &mut egui::Ui) {
        let in_view = self.map.in_view.clone();
        let known = self.known_placed().zip(self.map.shown_level);
        let places = known.as_ref().map(|(placed, level)| self.level_places(placed, *level));
        let photos: usize = places.as_ref().map_or(0, |places| in_view.iter().map(|&group| places.members[group as usize].len()).sum());
        let mut filter = false;
        let filter_tip = format!("{}\n{}", t("map.filter_area"), t("map.filter_area_hint"));
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                filter = island_icon(ui, "map-filter-area", IslandIcon::Filter, &filter_tip, photos > 0, false).clicked();
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.label(RichText::new(t("map.in_view")).size(14.).strong().color(pal().text));
                });
            });
        });
        let count = tnf("map.photos_in_places", in_view.len(), &[("photos", &tn("filter.photos", photos))]);
        ui.label(RichText::new(count).size(theme::SMALL).color(pal().muted));
        ui.label(RichText::new(t("map.open_hint")).size(theme::SMALL).color(pal().muted));
        ui.add_space(8.);
        let mut asked: Option<(u32, Option<PathBuf>)> = None;
        if let Some(places) = &places {
            egui::ScrollArea::vertical().id_salt("places-in-view").auto_shrink(false).show_rows(ui, ROW, in_view.len(), |ui, range| {
                for &group in &in_view[range] {
                    if let Some(at) = self.place_row(ui, places, group) {
                        asked = Some((group, at));
                    }
                }
            });
        }
        if filter {
            self.filter_to_view();
        }
        if let (Some((group, at)), Some((placed, level))) = (asked, known) {
            self.open_group(&placed, level, group, at, false);
        }
    }
    /// One place in the list of those in view. Returns what was clicked:
    /// the place (`None`) or one of its photos.
    fn place_row(&mut self, ui: &mut egui::Ui, places: &LevelPlaces, group: u32) -> Option<Option<PathBuf>> {
        let summary = self.group_summary(places, group);
        let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), ROW), Sense::click());
        let body = rect.shrink2(egui::vec2(0., 4.));
        // Pointed at here, or its marker in the map: lit, and marked there.
        let here = ui.rect_contains_pointer(body);
        if here {
            self.map.pointed = Some(Pointed::Group(group));
        }
        if here || self.map.hovered_group == Some(group) {
            ui.painter().rect_filled(body, 6., pal().tint(14));
        }
        let mut job = egui::text::LayoutJob::simple_singleline(summary.title.clone(), FontId::proportional(13.), pal().text);
        job.wrap = egui::text::TextWrapping::truncate_at_width(body.width() - 16.);
        let title = ui.painter().layout_job(job);
        ui.painter().galley(body.left_top() + egui::vec2(8., 6.), title, pal().text);
        let mut job = egui::text::LayoutJob::simple_singleline(summary.below.clone(), FontId::proportional(theme::SMALL), pal().muted);
        job.wrap = egui::text::TextWrapping::truncate_at_width(body.width() - 16.);
        let below = ui.painter().layout_job(job);
        ui.painter().galley(body.left_top() + egui::vec2(8., 25.), below, pal().muted);
        // As many of its photos as fit on a line, the earliest first.
        let line = Rect::from_min_size(body.left_top() + egui::vec2(8., 46.), egui::vec2(body.width() - 16., ROW_PHOTO));
        let fit = ((line.width() + 4.) / (ROW_PHOTO + 4.)).floor().max(1.) as usize;
        let mut asked = None;
        for (at, &photo) in places.members[group as usize].iter().take(fit).enumerate() {
            let cell = Rect::from_min_size(line.min + egui::vec2(at as f32 * (ROW_PHOTO + 4.), 0.), Vec2::splat(ROW_PHOTO));
            let path = places.placed.located[photo].path.clone();
            ui.painter().rect_filled(cell, 3., pal().well);
            if let Some((texture, size)) = self.ensure_thumb(&path) {
                ui.painter().image(texture, cell, square_uv(size), theme::NO_TINT);
            }
            let hit = ui.interact(cell, Id::unique(("place-row-photo", &path)), Sense::click()).on_hover_text(file_name(&path));
            if hit.hovered() {
                ui.painter().rect_stroke(cell, 3., Stroke::new(1.5_f32, pal().accent), egui::StrokeKind::Inside);
                self.map.pointed = Some(Pointed::Photo(path.clone()));
            }
            if hit.clicked() {
                asked = Some(Some(path));
            }
        }
        if response.clicked() {
            asked = asked.or(Some(None));
        }
        asked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_place_thumbnails_fill_their_rows_up_to_a_limit() {
        let least = THUMB.x + tile::BESIDE;
        // Every width the panel can have, with or without a scroll bar.
        for room in (280..=760).map(|room| room as f32) {
            let (columns, tiles) = place_tiles(room);
            let size = tiles.size();
            assert!(columns >= 2, "{room}");
            assert!(size.x >= least && size.x <= least * THUMB_GROWTH, "{room}: {}", size.x);
            // The row is full, but for less than a point of rounding, or
            // the thumbnails are as large as they grow.
            let left = room - columns as f32 * size.x;
            assert!((0. ..1. + columns as f32).contains(&left) || size.x >= (least * THUMB_GROWTH).floor(), "{room}: {left} left");
            // Their shape stays the same.
            assert!((tiles.image.x / tiles.image.y - THUMB.x / THUMB.y).abs() < 0.03, "{room}");
        }
        // At the width of the panel when it first shows, three in a row.
        assert_eq!(place_tiles(PANEL_WIDTH - 32.).0, 3);
    }
}
