//! Native JSON preferences.

use crate::lang::t;
use crate::library::{absolute_path, app_data_dir, atomic_write, backup_corrupt, compared, same_place};
use crate::presets::{FilterPreset, Presets};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::PathBuf;

const RECENT_FOLDERS: usize = 5;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewPreferences {
    pub show_ribbon: bool,
    pub show_empty_metadata: bool,
    pub start_fullscreen: bool,
    /// Trial: the top row in the place of the window's title bar.
    pub merge_title_bar: bool,
    pub external_focused: bool,
    /// Behind the photo: `auto` (as the appearance) or `dark` (always
    /// dark). Saved as `photo_background`; the older `background` key held a
    /// colour only, its default charcoal for "not chosen".
    #[serde(rename = "photo_background")]
    pub background: String,
    /// Light or dark: `system` (as Windows), `light` or `dark`.
    pub appearance: String,
    pub slideshow_seconds: u32,
    /// Positions proposed from nearby photos: how many minutes apart, at
    /// most, the photo with the position may have been taken.
    pub nearby_minutes: u32,
    pub photo_sizing: String,
    /// Save ratings and flags as XMP in the photo, or a sidecar for RAW/HEIF.
    pub write_xmp: bool,
    /// Develop RAW sensor data when zooming past the camera's embedded preview.
    pub raw_develop: bool,
    /// Shortcut overrides: command id → complete key list. Absent = default.
    pub shortcuts: BTreeMap<String, Vec<String>>,
    /// Interface language: `en`, or the name of a file in the `lang` folder.
    pub language: String,
    /// The filter bar under the folder view's toolbar.
    pub show_filter_bar: bool,
    /// How dates are written: `auto` (as the language does) or one of
    /// `lang::DATE_FORMATS`.
    pub date_format: String,
    /// Thousands separator and decimal mark: `auto` or one of
    /// `lang::NUMBER_FORMATS`.
    pub number_format: String,
    /// The statistics view's charts; `None` until the user changes them, so
    /// the built-in set can still improve.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub charts: Option<Vec<crate::charts::ChartSpec>>,
    /// Crop factors by camera name, for cameras that do not write a 35 mm
    /// equivalent into their photos (see `filters::equivalent_focal`).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub crop_factors: BTreeMap<String, f64>,
    /// The map's background: `builtin` (offline), `streets` (OpenStreetMap)
    /// or `satellite` (Sentinel-2 cloudless by EOX).
    pub map_layer: String,
    /// The filmstrip's height in points, dragged at its top edge.
    pub filmstrip_height: f32,
    /// A pin on the filmstrip's photos that have a GPS position.
    pub gps_markers: bool,
    /// The keywords of each photo under its thumbnail.
    pub tile_keywords: bool,
    /// The filmstrip keeps the shown photo in its middle. Off, it only
    /// scrolls when the photo would leave it, and then just far enough.
    pub filmstrip_centred: bool,
    /// The lines of information over the photo.
    pub overlay: Overlay,
    /// What the information panel draws of the photo's colours: `histogram`
    /// or `wheel`.
    pub tones: String,
}
/// What a line of the info overlay can show.
pub const OVERLAY_ITEMS: [&str; 18] = [
    "none", "file_name", "folder", "captured_at", "dimensions", "file_size", "exposure_line", "exposure", "aperture",
    "iso", "focal_lens", "focal_length", "lens", "camera", "keywords", "position", "title", "description",
];
/// The info overlay: lines about the photo over one of its top corners.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Overlay {
    /// The set that shows, 1 or 2; 0 for none.
    pub shown: u8,
    /// In the top right corner instead of the top left.
    pub right: bool,
    /// Two sets of three lines, each one of `OVERLAY_ITEMS`.
    pub sets: [[String; 3]; 2],
}
impl Default for Overlay {
    fn default() -> Self {
        let set = |items: [&str; 3]| items.map(str::to_owned);
        Self {
            shown: 0,
            right: false,
            sets: [set(["file_name", "captured_at", "dimensions"]), set(["exposure_line", "focal_lens", "camera"])],
        }
    }
}
impl Overlay {
    /// Each value on its own: one that is wrong does not cost the others.
    fn from_value(value: &Value) -> Self {
        let mut overlay = Self::default();
        if let Some(shown) = value["shown"].as_u64().filter(|shown| *shown <= 2) {
            overlay.shown = shown as u8;
        }
        overlay.right = value["right"].as_bool().unwrap_or(false);
        for (set, lines) in overlay.sets.iter_mut().enumerate() {
            for (line, item) in lines.iter_mut().enumerate() {
                if let Some(chosen) = value["sets"][set][line].as_str().filter(|chosen| OVERLAY_ITEMS.contains(chosen)) {
                    *item = chosen.to_owned();
                }
            }
        }
        overlay
    }
}
/// The longest time limit for positions from nearby photos, in minutes.
pub const NEARBY_MINUTES_MOST: u32 = 120;
/// The photo backgrounds that can be chosen: as the appearance, or always
/// dark (for judging colour, also in the light appearance).
pub const PHOTO_BACKGROUNDS: [&str; 2] = ["auto", "dark"];
impl Default for ViewPreferences {
    fn default() -> Self {
        Self {
            show_ribbon: true,
            show_empty_metadata: false,
            start_fullscreen: false,
            merge_title_bar: false,
            external_focused: true,
            background: "auto".into(),
            appearance: "system".into(),
            slideshow_seconds: 4,
            nearby_minutes: 10,
            photo_sizing: "fill".into(),
            write_xmp: true,
            raw_develop: false,
            shortcuts: BTreeMap::new(),
            language: "en".into(),
            show_filter_bar: true,
            date_format: crate::lang::AUTO.into(),
            number_format: crate::lang::AUTO.into(),
            charts: None,
            crop_factors: BTreeMap::new(),
            map_layer: "builtin".into(),
            filmstrip_height: 150.,
            gps_markers: false,
            tile_keywords: false,
            filmstrip_centred: false,
            overlay: Overlay::default(),
            tones: "histogram".into(),
        }
    }
}
impl ViewPreferences {
    fn from_value(value: &Value) -> Self {
        let mut preferences = Self::default();
        let Some(object) = value.as_object() else {
            return preferences;
        };
        for (key, target) in [
            ("show_ribbon", &mut preferences.show_ribbon),
            ("show_empty_metadata", &mut preferences.show_empty_metadata),
            ("start_fullscreen", &mut preferences.start_fullscreen),
            ("merge_title_bar", &mut preferences.merge_title_bar),
            ("external_focused", &mut preferences.external_focused),
            ("write_xmp", &mut preferences.write_xmp),
            ("raw_develop", &mut preferences.raw_develop),
            ("show_filter_bar", &mut preferences.show_filter_bar),
            ("gps_markers", &mut preferences.gps_markers),
            ("tile_keywords", &mut preferences.tile_keywords),
            ("filmstrip_centred", &mut preferences.filmstrip_centred),
        ] {
            if let Some(value) = object.get(key).and_then(Value::as_bool) {
                *target = value;
            }
        }
        if let Some(overlay) = object.get("overlay") {
            preferences.overlay = Overlay::from_value(overlay);
        }
        if let Some(tones) = object.get("tones").and_then(Value::as_str).filter(|tones| ["histogram", "wheel"].contains(tones)) {
            preferences.tones = tones.into();
        }
        if let Some(shortcuts) = object.get("shortcuts").and_then(Value::as_object) {
            for (command, keys) in shortcuts {
                if let Some(keys) = keys.as_array() {
                    preferences.shortcuts.insert(
                        command.clone(),
                        keys.iter()
                            .filter_map(Value::as_str)
                            .take(8)
                            .map(str::to_owned)
                            .collect(),
                    );
                }
            }
        }
        // Charcoal, Black and Gray were chosen as colours: all three are
        // "always dark" now.
        if let Some(value) = object.get("photo_background").and_then(Value::as_str) {
            preferences.background = if value.starts_with('#') { "dark" } else { value }.into();
        } else if let Some(value) = object.get("background").and_then(Value::as_str) {
            // Charcoal was the default before the background could follow
            // the appearance: read it as not chosen. Another colour was.
            preferences.background = match value {
                "#121416" => "auto",
                colour if colour.starts_with('#') => "dark",
                other => other,
            }
            .into();
        }
        if let Some(value) = object.get("appearance").and_then(Value::as_str) {
            if ["system", "light", "dark"].contains(&value) {
                preferences.appearance = value.into();
            }
        }
        if let Some(value) = object.get("photo_sizing").and_then(Value::as_str) {
            preferences.photo_sizing = value.into();
        }
        if let Some(value) = object.get("language").and_then(Value::as_str) {
            preferences.language = value.into();
        }
        if let Some(value) = object.get("date_format").and_then(Value::as_str) {
            preferences.date_format = value.into();
        }
        if let Some(value) = object.get("number_format").and_then(Value::as_str) {
            preferences.number_format = value.into();
        }
        // `map_streets: true` was the street map before satellite images came.
        if object.get("map_streets").and_then(Value::as_bool) == Some(true) {
            preferences.map_layer = "streets".into();
        }
        if let Some(value) = object.get("map_layer").and_then(Value::as_str) {
            if ["builtin", "streets", "satellite"].contains(&value) {
                preferences.map_layer = value.into();
            }
        }
        if let Some(charts) = object.get("charts").filter(|v| v.is_array()) {
            // Charts that no longer make sense (an unknown kind) are dropped.
            let charts: Vec<crate::charts::ChartSpec> = charts
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|chart| serde_json::from_value(chart.clone()).ok())
                .filter(crate::charts::ChartSpec::is_valid)
                .map(|mut chart: crate::charts::ChartSpec| {
                    // Bounds what a settings file from elsewhere may hold.
                    chart.normalize();
                    chart
                })
                .take(crate::charts::MAX_CHARTS)
                .collect();
            preferences.charts = Some(charts);
        }
        if let Some(factors) = object.get("crop_factors").and_then(Value::as_object) {
            for (camera, factor) in factors.iter().take(500) {
                if let Some(factor) = factor.as_f64().filter(|f| crate::filters::CROP_FACTOR_RANGE.contains(f)) {
                    preferences.crop_factors.insert(camera.clone(), factor);
                }
            }
        }
        if let Some(value) = object.get("filmstrip_height").and_then(Value::as_f64) {
            preferences.filmstrip_height = value as f32;
        }
        if let Some(value) = object.get("slideshow_seconds").and_then(Value::as_i64) {
            preferences.slideshow_seconds = value.clamp(1, 60) as u32;
        }
        if let Some(value) = object.get("nearby_minutes").and_then(Value::as_i64) {
            preferences.nearby_minutes = value.clamp(1, i64::from(NEARBY_MINUTES_MOST)) as u32;
        }
        preferences.normalize();
        preferences
    }
    pub fn normalize(&mut self) {
        if !PHOTO_BACKGROUNDS.contains(&self.background.as_str()) {
            self.background = "auto".into();
        }
        if !["fit", "fill"].contains(&self.photo_sizing.as_str()) {
            self.photo_sizing = "fill".into();
        }
        self.slideshow_seconds = self.slideshow_seconds.clamp(1, 60);
        self.nearby_minutes = self.nearby_minutes.clamp(1, NEARBY_MINUTES_MOST);
        if !self.filmstrip_height.is_finite() {
            self.filmstrip_height = 150.;
        }
        self.filmstrip_height = self.filmstrip_height.clamp(120., 300.);
        let code_like = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        if self.language.is_empty() || self.language.len() > 16 || !self.language.chars().all(code_like) {
            self.language = "en".into();
        }
        if !crate::lang::DATE_FORMATS.contains(&self.date_format.as_str()) {
            self.date_format = crate::lang::AUTO.into();
        }
        if !crate::lang::NUMBER_FORMATS.contains(&self.number_format.as_str()) {
            self.number_format = crate::lang::AUTO.into();
        }
    }
}

/// How the folder is browsed: what the folder view shows, the order of the
/// photos, the grid's tile size and the folder tree. Kept beside the
/// preferences, not in them: none of it is in the preferences window, and
/// the tree's folders are this computer's, so an exported settings file
/// does not carry them.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Browsing {
    /// The folder view to come back to: `photo` (with the filmstrip) or `grid`.
    pub view: String,
    /// What the photos are ordered by: one of `SORT_KEYS`.
    pub sort: String,
    pub descending: bool,
    /// Width of a thumbnail in the grid, in points.
    pub tile: f32,
    /// The folder tree on the left is shown.
    pub folders: bool,
    pub folders_width: f32,
    /// The folders the tree starts from.
    pub roots: Vec<String>,
    /// A folder's photos come with those of the folders inside it.
    pub subfolders: bool,
    /// The panel on the right of the folder views (information, keywords,
    /// location) is shown.
    pub info: bool,
}
pub const SORT_KEYS: [&str; 5] = ["name", "captured", "modified", "rating", "type"];
pub const GRID_TILE: (f32, f32) = (96., 288.);
pub const FOLDERS_WIDTH: (f32, f32) = (160., 420.);
const ROOTS: usize = 64;
impl Default for Browsing {
    fn default() -> Self {
        Self {
            view: "photo".into(),
            sort: "name".into(),
            descending: false,
            tile: 168.,
            folders: false,
            folders_width: 230.,
            roots: Vec::new(),
            subfolders: true,
            info: true,
        }
    }
}
impl Browsing {
    /// Each value on its own: one that is wrong does not cost the others.
    fn from_value(value: &Value) -> Self {
        let mut browsing = Self::default();
        if let Some(view) = value["view"].as_str().filter(|view| ["photo", "grid"].contains(view)) {
            browsing.view = view.into();
        }
        if let Some(sort) = value["sort"].as_str().filter(|sort| SORT_KEYS.contains(sort)) {
            browsing.sort = sort.into();
        }
        browsing.descending = value["descending"].as_bool().unwrap_or(false);
        browsing.folders = value["folders"].as_bool().unwrap_or(false);
        browsing.subfolders = value["subfolders"].as_bool().unwrap_or(true);
        browsing.info = value["info"].as_bool().unwrap_or(true);
        let number = |key: &str, (low, high): (f32, f32), usual: f32| {
            value[key].as_f64().filter(|number| number.is_finite()).map_or(usual, |number| (number as f32).clamp(low, high))
        };
        browsing.tile = number("tile", GRID_TILE, browsing.tile);
        browsing.folders_width = number("folders_width", FOLDERS_WIDTH, browsing.folders_width);
        browsing.roots = value["roots"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|root| !root.is_empty())
            .take(ROOTS)
            .map(str::to_owned)
            .collect();
        browsing
    }
    /// Whether `folder` is in the tree already: one of its folders, or a
    /// folder inside one.
    pub fn in_tree(&self, folder: &std::path::Path) -> bool {
        in_roots(&self.roots, folder)
    }
    /// Adds a folder the tree starts from. False if it is there already.
    pub fn add_root(&mut self, folder: &str) -> bool {
        if folder.is_empty() || self.roots.len() >= ROOTS || self.roots.iter().any(|root| same_place(root, folder)) {
            return false;
        }
        self.roots.push(folder.to_owned());
        true
    }
}

/// Whether `folder` is one of `roots` or lies inside one; on Windows
/// whatever the case of its letters.
pub fn in_roots(roots: &[String], folder: &std::path::Path) -> bool {
    let compared = |path: &str| std::path::PathBuf::from(&*compared(path));
    let folder = compared(&folder.to_string_lossy());
    roots.iter().any(|root| folder.starts_with(compared(root)))
}

#[derive(Serialize)]
struct SettingsDocument<'a> {
    version: u32,
    preferences: &'a ViewPreferences,
    browsing: &'a Browsing,
    presets: &'a [FilterPreset],
    hidden_presets: &'a [String],
    last_folder: &'a str,
    recent_folders: &'a [String],
    window_size: [f32; 2],
    window_maximized: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    window_position: Option<[f32; 2]>,
    window_scale: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    editor_position: Option<[f32; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    editor_size: Option<[f32; 2]>,
    editor_scale: f32,
}

pub struct SettingsStore {
    pub path: PathBuf,
    pub preferences: ViewPreferences,
    pub browsing: Browsing,
    pub presets: Presets,
    pub last_folder: String,
    /// Most recently opened folders, newest first.
    pub recent_folders: Vec<String>,
    /// Restored (not maximized) inner size, in egui points.
    pub window_size: [f32; 2],
    pub window_maximized: bool,
    /// Restored window position in physical pixels, and the scale it was taken at.
    pub window_position: Option<[f32; 2]>,
    pub window_scale: f32,
    /// The location editor's window, the same way: its position in physical
    /// pixels with the scale it was taken at, and its inner size in points.
    pub editor_position: Option<[f32; 2]>,
    pub editor_size: Option<[f32; 2]>,
    pub editor_scale: f32,
    pub load_warning: Option<String>,
    pub backup_path: Option<PathBuf>,
    needs_backup: bool,
    load_failed: bool,
}

impl SettingsStore {
    pub fn default_path() -> PathBuf {
        app_data_dir().join("settings.json")
    }
    pub fn load_default() -> Self {
        Self::load(Self::default_path())
    }
    pub fn load(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let mut store = Self {
            path: absolute_path(&path).unwrap_or(path),
            preferences: ViewPreferences::default(),
            browsing: Browsing::default(),
            presets: Presets::default(),
            last_folder: String::new(),
            recent_folders: Vec::new(),
            window_size: [1280.0, 850.0],
            window_maximized: false,
            window_position: None,
            window_scale: 1.0,
            editor_position: None,
            editor_size: None,
            editor_scale: 1.0,
            load_warning: None,
            backup_path: None,
            needs_backup: false,
            load_failed: false,
        };
        let bytes = match fs::read(&store.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return store,
            Err(error) => {
                store.load_failed = true;
                store.load_warning = Some(crate::lang::tf("error.settings_access", &[("error", &crate::platform::reason(&error))]));
                return store;
            }
        };
        let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
        match serde_json::from_slice::<Value>(bytes) {
            Ok(value)
                if value.get("version").and_then(Value::as_u64) == Some(1) && value.is_object() =>
            {
                store.preferences = ViewPreferences::from_value(&value["preferences"]);
                store.browsing = Browsing::from_value(&value["browsing"]);
                // Earlier versions called presets favorites.
                let presets = if value.get("presets").is_some() { &value["presets"] } else { &value["favorites"] };
                store.presets = Presets::from_settings(presets, &value["hidden_presets"]);
                store.last_folder = value["last_folder"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string();
                if let Some(size) = value["window_size"].as_array() {
                    if size.len() == 2 {
                        if let (Some(width), Some(height)) = (size[0].as_f64(), size[1].as_f64()) {
                            if width.is_finite() && height.is_finite() {
                                store.window_size = [
                                    width.clamp(640.0, 7680.0) as f32,
                                    height.clamp(480.0, 4320.0) as f32,
                                ];
                            }
                        }
                    }
                }
                store.recent_folders = value["recent_folders"]
                    .as_array()
                    .map(|folders| {
                        folders
                            .iter()
                            .filter_map(Value::as_str)
                            .filter(|f| !f.is_empty())
                            .take(RECENT_FOLDERS)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                store.window_maximized = value["window_maximized"].as_bool().unwrap_or(false);
                if let Some([x, y]) = value["window_position"]
                    .as_array()
                    .filter(|p| p.len() == 2)
                    .map(|p| [p[0].as_f64(), p[1].as_f64()])
                {
                    if let (Some(x), Some(y)) = (x, y) {
                        if x.is_finite() && y.is_finite() && x.abs() < 100_000. && y.abs() < 100_000. {
                            store.window_position = Some([x as f32, y as f32]);
                        }
                    }
                }
                store.window_scale = value["window_scale"]
                    .as_f64()
                    .filter(|s| s.is_finite() && (0.5..=4.0).contains(s))
                    .unwrap_or(1.0) as f32;
                let pair = |key: &str| {
                    let pair = value[key].as_array().filter(|pair| pair.len() == 2)?;
                    let (first, second) = (pair[0].as_f64()?, pair[1].as_f64()?);
                    (first.is_finite() && second.is_finite()).then_some([first, second])
                };
                store.editor_position = pair("editor_position").filter(|[x, y]| x.abs() < 100_000. && y.abs() < 100_000.).map(|[x, y]| [x as f32, y as f32]);
                store.editor_size = pair("editor_size").map(|[width, height]| [width.clamp(640.0, 7680.0) as f32, height.clamp(480.0, 4320.0) as f32]);
                store.editor_scale = value["editor_scale"]
                    .as_f64()
                    .filter(|s| s.is_finite() && (0.5..=4.0).contains(s))
                    .unwrap_or(1.0) as f32;
            }
            _ => {
                store.needs_backup = true;
                store.load_warning = Some(t("error.settings_damaged").into());
            }
        }
        store
    }
    pub fn save(&mut self) -> io::Result<()> {
        if self.load_failed {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                t("error.settings_unreadable"),
            ));
        }
        self.preferences.normalize();
        if self.needs_backup && self.path.exists() {
            self.backup_path = Some(backup_corrupt(&self.path)?);
            self.needs_backup = false;
        }
        let document = SettingsDocument {
            version: 1,
            preferences: &self.preferences,
            browsing: &self.browsing,
            presets: &self.presets.user,
            hidden_presets: &self.presets.hidden,
            last_folder: &self.last_folder,
            recent_folders: &self.recent_folders,
            window_size: self.window_size,
            window_maximized: self.window_maximized,
            window_position: self.window_position,
            window_scale: self.window_scale,
            editor_position: self.editor_position,
            editor_size: self.editor_size,
            editor_scale: self.editor_scale,
        };
        let bytes = serde_json::to_vec_pretty(&document).map_err(io::Error::other)?;
        atomic_write(&self.path, &bytes)
    }
    /// Record `folder` as the current folder and the newest recent folder.
    pub fn remember_folder(&mut self, folder: &str) {
        self.last_folder = folder.to_owned();
        self.recent_folders
            .retain(|f| !same_place(f, folder));
        self.recent_folders.insert(0, folder.to_owned());
        self.recent_folders.truncate(RECENT_FOLDERS);
    }
    /// Change the presets and save. If saving fails, nothing is changed.
    pub fn change_presets<T>(&mut self, change: impl FnOnce(&mut Presets) -> io::Result<T>) -> io::Result<T> {
        let previous = self.presets.clone();
        let result = change(&mut self.presets).and_then(|value| self.save().map(|()| value));
        if result.is_err() {
            self.presets = previous;
        }
        result
    }
    /// Preferences, shortcuts, and presets for another computer. Recent
    /// folders and the window's place stay personal.
    pub fn export_value(&self) -> Value {
        let mut value = self.presets.export_value();
        if let Some(object) = value.as_object_mut() {
            object.remove("photo_viewer_presets");
        }
        value["photo_viewer_settings"] = 1.into();
        value["preferences"] = serde_json::to_value(&self.preferences).unwrap_or(Value::Null);
        value["hidden_presets"] = serde_json::json!(self.presets.hidden);
        value
    }
    /// Take the preferences and shortcuts of an exported settings file. Its
    /// presets are imported separately, like a presets file.
    pub fn import_preferences(&mut self, value: &Value) -> Result<(), String> {
        if value.get("photo_viewer_settings").and_then(Value::as_u64) != Some(1) || !value["preferences"].is_object() {
            return Err(t("settings.error.file").into());
        }
        let previous = (self.preferences.clone(), self.presets.clone());
        self.preferences = ViewPreferences::from_value(&value["preferences"]);
        for id in value["hidden_presets"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            self.presets.remove(&format!("builtin:{id}"));
        }
        if let Err(error) = self.save() {
            (self.preferences, self.presets) = previous;
            return Err(crate::platform::reason(&error));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filters::{PhotoFilter, Rule};
    fn path() -> PathBuf {
        std::env::temp_dir()
            .join(format!(
                "photo-desk-settings-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ))
            .join("settings.json")
    }
    fn filter() -> PhotoFilter {
        PhotoFilter::with(vec![
            Rule::new("rating", "ge", vec!["4".into()]),
            Rule::new("flag", "is", vec!["pick".into()]),
            Rule::new("type", "is", vec!["raw".into()]),
        ])
    }
    #[test]
    fn browsing_is_kept_and_one_wrong_value_costs_only_itself() {
        let path = path();
        let mut store = SettingsStore::load(&path);
        assert_eq!(store.browsing, Browsing::default());
        store.browsing.view = "grid".into();
        store.browsing.sort = "captured".into();
        store.browsing.descending = true;
        store.browsing.tile = 220.;
        store.browsing.folders = true;
        store.browsing.info = false;
        assert!(store.browsing.add_root(r"C:\Photos"));
        let again = if cfg!(windows) { r"c:\photos" } else { r"C:\Photos" };
        assert!(!store.browsing.add_root(again), "the same folder again");
        store.save().unwrap();
        let loaded = SettingsStore::load(&path);
        assert_eq!(loaded.browsing, store.browsing);
        // Not part of what is exported for another computer.
        assert!(store.export_value().get("browsing").is_none());

        // The info overlay and the colour wheel are preferences.
        store.preferences.overlay.shown = 2;
        store.preferences.overlay.right = true;
        store.preferences.overlay.sets[0][1] = "lens".into();
        store.preferences.tones = "wheel".into();
        store.save().unwrap();
        let loaded = SettingsStore::load(&path);
        assert_eq!(loaded.preferences.overlay, store.preferences.overlay);
        assert_eq!(loaded.preferences.tones, "wheel");

        let mut document: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        document["preferences"]["overlay"]["shown"] = 9.into();
        document["preferences"]["overlay"]["sets"][0][1] = "horoscope".into();
        document["preferences"]["tones"] = "pie".into();
        document["browsing"]["sort"] = "colour".into();
        document["browsing"]["tile"] = 9000.into();
        document["browsing"]["roots"] = serde_json::json!([r"D:\Photos", 7, ""]);
        fs::write(&path, serde_json::to_vec(&document).unwrap()).unwrap();
        let loaded = SettingsStore::load(&path);
        assert_eq!(loaded.preferences.overlay.shown, 0);
        assert_eq!(loaded.preferences.overlay.sets[0], ["file_name", "captured_at", "dimensions"]);
        assert!(loaded.preferences.overlay.right);
        assert_eq!(loaded.preferences.tones, "histogram");
        assert_eq!(loaded.browsing.sort, "name");
        assert_eq!(loaded.browsing.tile, GRID_TILE.1);
        assert_eq!(loaded.browsing.view, "grid");
        assert_eq!(loaded.browsing.roots, [r"D:\Photos"]);
        assert!(!loaded.browsing.info, "the panel on the right stays closed");
        // A settings file from before the panel's state was kept: shown, as it always was.
        document["browsing"].as_object_mut().unwrap().remove("info");
        fs::write(&path, serde_json::to_vec(&document).unwrap()).unwrap();
        assert!(SettingsStore::load(&path).browsing.info);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }
    #[test]
    fn presets_and_preferences_round_trip() {
        let path = path();
        let mut store = SettingsStore::load(&path);
        assert!(!path.exists());
        store.preferences.show_ribbon = false;
        store.preferences.show_filter_bar = false;
        store.preferences.gps_markers = true;
        store.preferences.tile_keywords = true;
        store.preferences.filmstrip_centred = true;
        store.preferences.language = "de".into();
        // German texts with an ISO date and English numbers: the language does not decide.
        store.preferences.date_format = "YYYY-MM-DD".into();
        store.preferences.number_format = "1,234.5".into();
        store.last_folder = "C:\\photos".into();
        let key = store.change_presets(|p| p.save_new("Best RAW", &filter())).unwrap();
        store.change_presets(|p| Ok(p.remove("builtin:rejected"))).unwrap();
        let loaded = SettingsStore::load(&path);
        assert!(!loaded.preferences.show_ribbon && !loaded.preferences.show_filter_bar);
        assert!(loaded.preferences.gps_markers);
        assert!(loaded.preferences.tile_keywords && loaded.preferences.filmstrip_centred);
        assert_eq!(loaded.preferences.language, "de");
        assert_eq!(loaded.preferences.date_format, "YYYY-MM-DD");
        assert_eq!(loaded.preferences.number_format, "1,234.5");
        assert_eq!(loaded.last_folder, "C:\\photos");
        assert_eq!(loaded.presets, store.presets);
        assert_eq!(loaded.presets.entry(&key).unwrap().criteria, filter());
        assert!(store.change_presets(|p| p.save_new("best raw", &filter())).is_err());
        assert_eq!(store.presets.user.len(), 1);
        let key = store.change_presets(|p| p.rename(&key, "Favorites")).unwrap();
        store.change_presets(|p| Ok(p.remove(&key))).unwrap();
        store.change_presets(|p| Ok(p.restore_defaults())).unwrap();
        assert_eq!(SettingsStore::load(&path).presets, Presets::default());
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
    #[test]
    fn favorites_saved_by_earlier_versions_are_kept_as_presets() {
        let path = path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            r#"{"version":1,"preferences":{},"favorites":[{"name":"Best RAW","criteria":{"text":"","rating_mode":"at_least","rating":4,"flags":["pick"],"formats":["raw"],"rules":[]}}]}"#,
        )
        .unwrap();
        let mut store = SettingsStore::load(&path);
        assert_eq!(store.presets.user.len(), 1);
        assert_eq!(store.presets.user[0].criteria, filter());
        assert_eq!(store.preferences.language, "en");
        assert_eq!((store.preferences.date_format.as_str(), store.preferences.number_format.as_str()), ("auto", "auto"));
        let odd = ViewPreferences::from_value(&serde_json::json!({"date_format": "YY/M/D", "number_format": "1'234"}));
        assert_eq!((odd.date_format.as_str(), odd.number_format.as_str()), ("auto", "auto"), "only the formats on offer");
        assert!(store.preferences.show_filter_bar);
        store.save().unwrap();
        assert_eq!(SettingsStore::load(&path).presets, store.presets);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
    #[test]
    fn exported_settings_carry_preferences_shortcuts_and_presets_but_nothing_personal() {
        let path = path();
        let mut home = SettingsStore::load(&path);
        home.preferences.slideshow_seconds = 9;
        home.preferences.shortcuts.insert("pick".into(), vec!["K".into()]);
        home.last_folder = "C:\\private".into();
        home.recent_folders = vec!["C:\\private".into()];
        home.change_presets(|p| p.save_new("Best RAW", &filter())).unwrap();
        home.change_presets(|p| Ok(p.remove("builtin:unrated"))).unwrap();
        let file = serde_json::to_string_pretty(&home.export_value()).unwrap();
        assert!(!file.contains("private") && !file.contains("window"));

        let other = path.parent().unwrap().join("other").join("settings.json");
        let mut laptop = SettingsStore::load(&other);
        let value: Value = serde_json::from_str(&file).unwrap();
        laptop.import_preferences(&value).unwrap();
        assert_eq!(laptop.preferences, home.preferences);
        assert_eq!(laptop.presets.hidden, ["unrated"]);
        let plan = laptop.presets.plan_import(crate::presets::read_import(&value).unwrap());
        assert_eq!((plan.new.len(), plan.conflicts.len(), plan.unchanged), (1, 0, 3));
        laptop.change_presets(|p| p.apply_import(&plan, false)).unwrap();
        assert_eq!(SettingsStore::load(&other).presets, home.presets);
        assert!(laptop.import_preferences(&home.presets.export_value()).is_err(), "a presets file has no preferences");
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
    #[test]
    fn malformed_settings_are_backed_up_and_fields_are_sanitized() {
        let path = path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"broken settings").unwrap();
        let mut store = SettingsStore::load(&path);
        store.save().unwrap();
        assert_eq!(
            fs::read(store.backup_path.as_ref().unwrap()).unwrap(),
            b"broken settings"
        );
        fs::write(&path, r##"{"version":1,"preferences":{"background":"bad","photo_sizing":"none","slideshow_seconds":999},"favorites":[null,{},1],"window_size":[-1,999999]}"##).unwrap();
        let loaded = SettingsStore::load(&path);
        assert_eq!(loaded.preferences.background, "auto");
        assert_eq!(loaded.preferences.photo_sizing, "fill");
        assert_eq!(loaded.preferences.slideshow_seconds, 60);
        assert_eq!(loaded.window_size, [640.0, 4320.0]);
        assert!(loaded.presets.user.is_empty());
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
    /// The old default charcoal is read once as "as the appearance"; a
    /// dark colour chosen since, charcoal included, is "always dark".
    #[test]
    fn the_old_default_background_follows_the_appearance_and_a_choice_stays() {
        let read = |value: serde_json::Value| ViewPreferences::from_value(&value).background;
        assert_eq!(read(serde_json::json!({"background": "#121416"})), "auto");
        assert_eq!(read(serde_json::json!({"background": "#08090a"})), "dark");
        assert_eq!(read(serde_json::json!({})), "auto");
        for chosen in ["#121416", "#08090a", "#303030"] {
            assert_eq!(read(serde_json::json!({"photo_background": chosen})), "dark", "{chosen} was chosen: always dark");
        }
        assert_eq!(read(serde_json::json!({"photo_background": "auto"})), "auto");
        assert_eq!(read(serde_json::json!({"photo_background": "purple"})), "auto");
        let mut chosen = ViewPreferences::default();
        chosen.background = "dark".into();
        let saved = serde_json::to_value(&chosen).unwrap();
        assert!(saved.get("background").is_none(), "{saved}");
        assert_eq!(ViewPreferences::from_value(&saved).background, "dark", "always dark, chosen, stays");
    }
    #[test]
    fn failed_persistence_does_not_keep_a_phantom_preset() {
        let path = path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let blocker = path.parent().unwrap().join("file");
        fs::write(&blocker, b"file").unwrap();
        let mut store = SettingsStore::load(blocker.join("settings.json"));
        assert!(store.change_presets(|p| p.save_new("No save", &filter())).is_err());
        assert!(store.change_presets(|p| Ok(p.remove("builtin:picks"))).is_err());
        assert_eq!(store.presets, Presets::default());
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn empty_metadata_preference_defaults_off_and_round_trips_without_schema_migration() {
        assert!(!ViewPreferences::default().show_empty_metadata);
        assert!(
            !ViewPreferences::from_value(&serde_json::json!({"show_ribbon": false}))
                .show_empty_metadata
        );
        assert!(
            !ViewPreferences::from_value(&serde_json::json!({"show_empty_metadata": "true"}))
                .show_empty_metadata
        );
        let path = path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            r#"{"version":1,"preferences":{"show_ribbon":false},"favorites":[]}"#,
        )
        .unwrap();
        let mut store = SettingsStore::load(&path);
        assert!(!store.preferences.show_empty_metadata);
        assert!(!store.preferences.show_ribbon);
        store.preferences.show_empty_metadata = true;
        store.save().unwrap();
        let mut loaded = SettingsStore::load(&path);
        assert!(loaded.preferences.show_empty_metadata);
        assert!(!loaded.preferences.show_ribbon);
        loaded.preferences.show_empty_metadata = false;
        loaded.save().unwrap();
        assert!(!SettingsStore::load(&path).preferences.show_empty_metadata);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
    #[test]
    fn crop_factors_are_saved_and_checked_on_loading() {
        let path = path();
        let mut store = SettingsStore::load(&path);
        assert!(store.preferences.crop_factors.is_empty());
        store.preferences.crop_factors.insert("ZUK Z1".into(), 7.2);
        store.save().unwrap();
        let again = SettingsStore::load(&path);
        assert_eq!(again.preferences.crop_factors.get("ZUK Z1"), Some(&7.2));
        assert_eq!(again.export_value()["preferences"]["crop_factors"]["ZUK Z1"], 7.2);
        // Only factors a sensor can have are taken from a settings file.
        let value = serde_json::json!({"crop_factors": {"A": 1.5, "B": 0, "C": "x", "D": 400, "E": -2}});
        let preferences = ViewPreferences::from_value(&value);
        assert_eq!(preferences.crop_factors.keys().collect::<Vec<_>>(), ["A"]);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn charts_and_the_street_map_choice_are_saved_and_exported() {
        use crate::charts::{ChartKind, ChartSpec, Measure};
        let path = path();
        let mut store = SettingsStore::load(&path);
        assert_eq!(store.preferences.charts, None, "built-in charts until changed");
        assert_eq!(store.preferences.map_layer, "builtin", "online maps are opt-in");
        let chart = ChartSpec {
            measure: Measure::Average,
            value_field: "iso".into(),
            title: "My lenses".into(),
            ..ChartSpec::new(ChartKind::Bars, "lens")
        };
        store.preferences.charts = Some(vec![chart.clone()]);
        store.preferences.map_layer = "satellite".into();
        store.save().unwrap();
        let again = SettingsStore::load(&path);
        assert_eq!(again.preferences.charts, Some(vec![chart.clone()]));
        assert_eq!(again.preferences.map_layer, "satellite");
        let earlier = serde_json::json!({"map_streets": true});
        assert_eq!(ViewPreferences::from_value(&earlier).map_layer, "streets");
        let exported = again.export_value();
        assert_eq!(exported["preferences"]["charts"][0]["field"], "lens");
        // A chart that no longer makes sense is dropped on loading.
        let mut value = exported.clone();
        value["preferences"]["charts"] = serde_json::json!([{"kind": "timeline", "field": "lens"}, {"kind": "bars", "field": "camera"}]);
        let preferences = ViewPreferences::from_value(&value["preferences"]);
        assert_eq!(preferences.charts.map(|c| c.len()), Some(1));
        // A chart's groups travel with it; what a file holds beyond that is bounded.
        value["preferences"]["charts"] = serde_json::json!([
            {"kind": "bars", "field": "focal_length", "groups": "own", "edges": [35, 16, 35], "step": 9},
            {"kind": "bars", "field": "lens", "groups": "steps", "step": 5, "recorded": true},
        ]);
        let charts = ViewPreferences::from_value(&value["preferences"]).charts.unwrap();
        assert_eq!((charts[0].groups, charts[0].edges.as_slice(), charts[0].step), (crate::charts::Groups::Own, [16., 35.].as_slice(), 0.));
        assert_eq!(charts[1], ChartSpec::new(ChartKind::Bars, "lens"));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
