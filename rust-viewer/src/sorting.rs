//! The order of the folder's photos: by file name (as the folder is read),
//! capture date, date modified, rating or file type, either way round.
//!
//! The order is the order of `paths`; the filter keeps it, so the filmstrip,
//! the grid, stepping and Shift+click all follow it. Nothing is read for the
//! order unless it needs it: capture dates come from the folder's index and
//! modified dates from one look at each file, both in the background, and
//! the photos are put in order once more when that is done. A rating given
//! later does not move its photo; choosing the order again does.

use super::*;
use std::cmp::Ordering as Cmp;
use std::time::SystemTime;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SortKey {
    Name,
    Captured,
    Modified,
    Rating,
    Kind,
}
impl SortKey {
    pub const ALL: [Self; 5] = [Self::Name, Self::Captured, Self::Modified, Self::Rating, Self::Kind];
    /// As kept in the settings (`persistence::SORT_KEYS`).
    pub fn id(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Captured => "captured",
            Self::Modified => "modified",
            Self::Rating => "rating",
            Self::Kind => "type",
        }
    }
    pub fn from_id(id: &str) -> Self {
        Self::ALL.into_iter().find(|key| key.id() == id).unwrap_or(Self::Name)
    }
    pub fn label(self) -> &'static str {
        t(match self {
            Self::Name => "sort.name",
            Self::Captured => "sort.captured",
            Self::Modified => "sort.modified",
            Self::Rating => "sort.rating",
            Self::Kind => "sort.type",
        })
    }
    /// The direction in words that fit the key: "Newest first", "A to Z".
    pub fn direction_label(self, descending: bool) -> &'static str {
        t(match (self, descending) {
            (Self::Captured | Self::Modified, false) => "sort.oldest_first",
            (Self::Captured | Self::Modified, true) => "sort.newest_first",
            (Self::Rating, false) => "sort.lowest_first",
            (Self::Rating, true) => "sort.highest_first",
            (Self::Name | Self::Kind, false) => "sort.a_to_z",
            (Self::Name | Self::Kind, true) => "sort.z_to_a",
        })
    }
}

/// What a photo is ordered by. A photo without the value comes last,
/// whichever way round the order is.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum SortValue {
    Text(String),
    Time(SystemTime),
    Number(u8),
}

/// Puts `paths` in order by `value`; photos with the same value by name.
pub(super) fn order(paths: &mut Vec<PathBuf>, descending: bool, value: impl Fn(&Path) -> Option<SortValue>) {
    let mut keyed: Vec<(Option<SortValue>, String, PathBuf)> = std::mem::take(paths)
        .into_iter()
        .map(|path| (value(&path), file_name(&path), path))
        .collect();
    let by_name = |a: &(Option<SortValue>, String, PathBuf), b: &(Option<SortValue>, String, PathBuf)| {
        library::natural_compare(&a.1, &b.1).then_with(|| library::natural_compare(&a.2.to_string_lossy(), &b.2.to_string_lossy()))
    };
    keyed.sort_by(|a, b| match (&a.0, &b.0) {
        (Some(left), Some(right)) => {
            let values = left.cmp(right);
            (if descending { values.reverse() } else { values }).then_with(|| by_name(a, b))
        }
        (Some(_), None) => Cmp::Less,
        (None, Some(_)) => Cmp::Greater,
        (None, None) => by_name(a, b),
    });
    paths.extend(keyed.into_iter().map(|(_, _, path)| path));
}

type Modified = (u64, Vec<(PathBuf, Option<SystemTime>)>);

pub(super) struct SortUi {
    /// When each photo's file was last changed (`None`: could not be read).
    /// Read once per folder, and only when the photos are ordered by it.
    modified: HashMap<PathBuf, Option<SystemTime>>,
    modified_tx: Sender<Modified>,
    modified_rx: Receiver<Modified>,
    reading_modified: bool,
    /// What the order needs is still being read; the photos are put in
    /// order again when it is there.
    pub waiting: bool,
}
impl Default for SortUi {
    fn default() -> Self {
        let (modified_tx, modified_rx) = mpsc::channel();
        Self { modified: HashMap::new(), modified_tx, modified_rx, reading_modified: false, waiting: false }
    }
}

impl PhotoApp {
    pub(super) fn sort_key(&self) -> SortKey {
        SortKey::from_id(&self.settings.browsing.sort)
    }
    /// The order chosen in the menu.
    pub(super) fn sort_by(&mut self, key: SortKey, descending: bool) {
        if key == self.sort_key() && descending == self.settings.browsing.descending {
            return;
        }
        self.settings.browsing.sort = key.id().into();
        self.settings.browsing.descending = descending;
        self.save_settings();
        self.sort_photos();
    }
    /// Another folder: what was read for the last one is of no use.
    pub(super) fn sort_folder_changed(&mut self) {
        self.sorting.modified.clear();
        self.sorting.reading_modified = false;
        self.sorting.waiting = false;
    }
    /// Puts the folder's photos (`paths`) in the chosen order. Asks for what
    /// the order needs and is not read yet.
    pub(super) fn order_paths(&mut self) {
        let key = self.sort_key();
        let descending = self.settings.browsing.descending;
        self.sorting.waiting = match key {
            SortKey::Name | SortKey::Kind => false,
            SortKey::Captured => {
                self.ensure_index();
                self.meta_done < self.meta_total
            }
            SortKey::Modified => self.read_modified(),
            // Ratings saved in the photos are still being read.
            SortKey::Rating => self.review_import_running,
        };
        let mut paths = std::mem::take(&mut self.paths);
        order(&mut paths, descending, |path| match key {
            // By name: every photo has "the same value", and the name decides.
            SortKey::Name => Some(SortValue::Number(0)),
            SortKey::Captured => self
                .metadata
                .get(path)
                .and_then(|data| data.get("captured_at"))
                .filter(|date| !date.is_empty())
                .map(|date| SortValue::Text(date.clone())),
            SortKey::Modified => self.sorting.modified.get(path).copied().flatten().map(SortValue::Time),
            SortKey::Rating => Some(SortValue::Number(self.reviews.rating(path))),
            SortKey::Kind => Some(SortValue::Text(library::extension(path))),
        });
        if key == SortKey::Name && descending {
            paths.reverse();
        }
        self.paths = paths;
    }
    /// The same for a folder that is open: the photos the filter shows stay
    /// the same, in their new order, and the shown photo stays in view.
    pub(super) fn sort_photos(&mut self) {
        self.order_paths();
        let shown: HashSet<PathBuf> = std::mem::take(&mut self.visible).into_iter().collect();
        self.visible = self.paths.iter().filter(|path| shown.contains(*path)).cloned().collect();
        self.positions_rev += 1;
        self.scroll_to_current = true;
        if self.current.is_some() {
            self.loader.prefetch(&self.neighbors());
        }
    }
    /// What the order was waiting for has been read.
    pub(super) fn sort_data_read(&mut self) {
        if self.sorting.waiting {
            self.sort_photos();
        }
    }
    /// Starts reading the files' modified dates, unless they are known.
    /// True while they are being read.
    fn read_modified(&mut self) -> bool {
        if self.paths.iter().all(|path| self.sorting.modified.contains_key(path)) {
            return false;
        }
        if !self.sorting.reading_modified {
            self.sorting.reading_modified = true;
            let (paths, token) = (self.paths.clone(), self.scan_token);
            let (tx, ctx) = (self.sorting.modified_tx.clone(), self.ctx.clone());
            let _ = thread::Builder::new().name("sort-modified".into()).spawn(move || {
                let times = paths
                    .into_iter()
                    .map(|path| {
                        let modified = path.metadata().and_then(|data| data.modified()).ok();
                        (path, modified)
                    })
                    .collect();
                if tx.send((token, times)).is_ok() {
                    ctx.request_repaint();
                }
            });
        }
        true
    }
    /// Each frame: the modified dates that were read.
    pub(super) fn poll_sorting(&mut self) {
        while let Ok((token, times)) = self.sorting.modified_rx.try_recv() {
            if token != self.scan_token {
                continue;
            }
            self.sorting.reading_modified = false;
            self.sorting.modified.extend(times);
            self.sort_data_read();
        }
    }
    /// The order of the filmstrip, small enough for its header line, as in
    /// the grid's header: the sort key, whose click opens the same entries
    /// as the grid's menu, and after it the direction, which a click turns
    /// round.
    pub(super) fn sort_link(&mut self, ui: &mut egui::Ui) {
        let id = Id::unique("filmstrip-sort-menu");
        let open = egui::Popup::is_id_open(ui.ctx(), id);
        let (key, descending) = (self.sort_key(), self.settings.browsing.descending);
        let glyph = if descending { icons::SORT_DESCENDING } else { icons::SORT_ASCENDING };
        let text = format!("{} {}", t("sort.title"), key.label());
        // In the line's right-to-left run: the direction first, at its end.
        let (direction, response) = ui
            .scope(|ui| {
                ui.spacing_mut().button_padding = egui::vec2(6., 0.);
                ui.spacing_mut().item_spacing.x = 0.;
                let direction = ui
                    .add(egui::Button::new(RichText::new(glyph.to_string()).font(icons::font(13.)).color(pal().muted)).frame_when_inactive(false))
                    .on_hover_text(key.direction_label(descending));
                let color = if open { pal().lit } else { pal().muted };
                let response = ui.add(egui::Button::new(RichText::new(text).size(theme::SMALL).color(color)).frame_when_inactive(false).selected(open));
                (direction, response)
            })
            .inner;
        if direction.clicked() {
            self.sort_by(key, !descending);
        }
        if response.clicked() {
            egui::Popup::toggle_id(ui.ctx(), id);
        }
        popup_below(id, &response, |ui| {
            popup_style(ui, 200.);
            self.sort_entries(ui);
        });
    }
    /// The entries that choose the order, in the grid's and the filmstrip's
    /// menus. (The direction is the button beside them.)
    pub(super) fn sort_entries(&mut self, ui: &mut egui::Ui) {
        let (chosen, descending) = (self.sort_key(), self.settings.browsing.descending);
        for key in SortKey::ALL {
            if self.menu_item(ui, key.label(), None, key == chosen) {
                self.sort_by(key, descending);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn names(paths: &[PathBuf]) -> Vec<String> {
        paths.iter().map(|path| file_name(path)).collect()
    }
    fn photos(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }
    #[test]
    fn photos_without_the_value_come_last_either_way_round() {
        let dates = |path: &Path| match file_name(path).as_str() {
            "a.jpg" => Some(SortValue::Text("2024:05:02 10:00:00".into())),
            "b.jpg" => Some(SortValue::Text("2023:01:01 08:00:00".into())),
            "d.jpg" => Some(SortValue::Text("2024:05:02 10:00:00".into())),
            _ => None,
        };
        let mut paths = photos(&["d.jpg", "c.jpg", "b.jpg", "a.jpg", "e.jpg"]);
        order(&mut paths, false, dates);
        assert_eq!(names(&paths), ["b.jpg", "a.jpg", "d.jpg", "c.jpg", "e.jpg"]);
        order(&mut paths, true, dates);
        // The same date: by name, not turned round with the dates.
        assert_eq!(names(&paths), ["a.jpg", "d.jpg", "b.jpg", "c.jpg", "e.jpg"]);
    }
    #[test]
    fn the_same_value_is_ordered_by_name_as_the_folder_is() {
        let mut paths = photos(&["p10.jpg", "p2.jpg", "p1.jpg"]);
        order(&mut paths, false, |_| Some(SortValue::Number(3)));
        assert_eq!(names(&paths), ["p1.jpg", "p2.jpg", "p10.jpg"]);
        let kinds = |path: &Path| Some(SortValue::Text(library::extension(path)));
        let mut paths = photos(&["b.NEF", "a.png", "c.jpg", "a.JPG"]);
        order(&mut paths, false, kinds);
        assert_eq!(names(&paths), ["a.JPG", "c.jpg", "b.NEF", "a.png"]);
    }
    #[test]
    fn times_order_as_times() {
        let start = SystemTime::UNIX_EPOCH;
        let times = |path: &Path| match file_name(path).as_str() {
            "a.jpg" => Some(SortValue::Time(start + Duration::from_secs(900))),
            "b.jpg" => Some(SortValue::Time(start + Duration::from_secs(10_000))),
            _ => Some(SortValue::Time(start + Duration::from_secs(5))),
        };
        let mut paths = photos(&["a.jpg", "b.jpg", "c.jpg"]);
        order(&mut paths, true, times);
        assert_eq!(names(&paths), ["b.jpg", "a.jpg", "c.jpg"]);
    }
    #[test]
    fn every_order_has_a_name_and_survives_the_settings() {
        for key in SortKey::ALL {
            assert_eq!(SortKey::from_id(key.id()), key);
            assert!(crate::persistence::SORT_KEYS.contains(&key.id()));
        }
        assert_eq!(SortKey::from_id("colour"), SortKey::Name);
    }
}
