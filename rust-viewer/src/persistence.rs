//! Native JSON preferences.

use crate::lang::t;
use crate::library::{absolute_path, atomic_write, backup_corrupt, local_data_dir};
use crate::presets::{FilterPreset, Presets};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::PathBuf;

const RECENT_FOLDERS: usize = 8;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewPreferences {
    pub show_ribbon: bool,
    pub show_empty_metadata: bool,
    pub start_fullscreen: bool,
    pub external_focused: bool,
    pub background: String,
    /// Light or dark: `system` (as Windows), `light` or `dark`.
    pub appearance: String,
    pub slideshow_seconds: u32,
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
    /// The map's background: `builtin` (offline), `streets` (OpenStreetMap)
    /// or `satellite` (Sentinel-2 cloudless by EOX).
    pub map_layer: String,
    /// The filmstrip's height in points, dragged at its top edge.
    pub filmstrip_height: f32,
    /// A pin on the filmstrip's photos that have a GPS position.
    pub gps_markers: bool,
}
impl Default for ViewPreferences {
    fn default() -> Self {
        Self {
            show_ribbon: true,
            show_empty_metadata: false,
            start_fullscreen: false,
            external_focused: true,
            background: "#121416".into(),
            appearance: "system".into(),
            slideshow_seconds: 4,
            photo_sizing: "fill".into(),
            write_xmp: true,
            raw_develop: false,
            shortcuts: BTreeMap::new(),
            language: "en".into(),
            show_filter_bar: true,
            date_format: crate::lang::AUTO.into(),
            number_format: crate::lang::AUTO.into(),
            charts: None,
            map_layer: "builtin".into(),
            filmstrip_height: 150.,
            gps_markers: false,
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
            ("external_focused", &mut preferences.external_focused),
            ("write_xmp", &mut preferences.write_xmp),
            ("raw_develop", &mut preferences.raw_develop),
            ("show_filter_bar", &mut preferences.show_filter_bar),
            ("gps_markers", &mut preferences.gps_markers),
        ] {
            if let Some(value) = object.get(key).and_then(Value::as_bool) {
                *target = value;
            }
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
        if let Some(value) = object.get("background").and_then(Value::as_str) {
            preferences.background = value.into();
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
                .take(32)
                .collect();
            preferences.charts = Some(charts);
        }
        if let Some(value) = object.get("filmstrip_height").and_then(Value::as_f64) {
            preferences.filmstrip_height = value as f32;
        }
        if let Some(value) = object.get("slideshow_seconds").and_then(Value::as_i64) {
            preferences.slideshow_seconds = value.clamp(1, 60) as u32;
        }
        preferences.normalize();
        preferences
    }
    pub fn normalize(&mut self) {
        if !["#121416", "#08090a", "#303030"].contains(&self.background.as_str()) {
            self.background = "#121416".into();
        }
        if !["fit", "fill"].contains(&self.photo_sizing.as_str()) {
            self.photo_sizing = "fill".into();
        }
        self.slideshow_seconds = self.slideshow_seconds.clamp(1, 60);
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

#[derive(Serialize)]
struct SettingsDocument<'a> {
    version: u32,
    preferences: &'a ViewPreferences,
    presets: &'a [FilterPreset],
    hidden_presets: &'a [String],
    last_folder: &'a str,
    recent_folders: &'a [String],
    window_size: [f32; 2],
    window_maximized: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    window_position: Option<[f32; 2]>,
    window_scale: f32,
}

pub struct SettingsStore {
    pub path: PathBuf,
    pub preferences: ViewPreferences,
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
    pub load_warning: Option<String>,
    pub backup_path: Option<PathBuf>,
    needs_backup: bool,
    load_failed: bool,
}

impl SettingsStore {
    pub fn default_path() -> PathBuf {
        local_data_dir().join("Photo viewer").join("settings.json")
    }
    pub fn load_default() -> Self {
        Self::load(Self::default_path())
    }
    pub fn load(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let mut store = Self {
            path: absolute_path(&path).unwrap_or(path),
            preferences: ViewPreferences::default(),
            presets: Presets::default(),
            last_folder: String::new(),
            recent_folders: Vec::new(),
            window_size: [1280.0, 850.0],
            window_maximized: false,
            window_position: None,
            window_scale: 1.0,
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
                store.load_warning = Some(crate::lang::tf("error.settings_access", &[("error", &error.to_string())]));
                return store;
            }
        };
        let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
        match serde_json::from_slice::<Value>(bytes) {
            Ok(value)
                if value.get("version").and_then(Value::as_u64) == Some(1) && value.is_object() =>
            {
                store.preferences = ViewPreferences::from_value(&value["preferences"]);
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
            presets: &self.presets.user,
            hidden_presets: &self.presets.hidden,
            last_folder: &self.last_folder,
            recent_folders: &self.recent_folders,
            window_size: self.window_size,
            window_maximized: self.window_maximized,
            window_position: self.window_position,
            window_scale: self.window_scale,
        };
        let bytes = serde_json::to_vec_pretty(&document).map_err(io::Error::other)?;
        atomic_write(&self.path, &bytes)
    }
    /// Record `folder` as the current folder and the newest recent folder.
    pub fn remember_folder(&mut self, folder: &str) {
        self.last_folder = folder.to_owned();
        self.recent_folders
            .retain(|f| !f.eq_ignore_ascii_case(folder));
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
            return Err(error.to_string());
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
                "photo-viewer-settings-{}-{}",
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
    fn presets_and_preferences_round_trip() {
        let path = path();
        let mut store = SettingsStore::load(&path);
        assert!(!path.exists());
        store.preferences.show_ribbon = false;
        store.preferences.show_filter_bar = false;
        store.preferences.gps_markers = true;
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
        assert_eq!(loaded.preferences.background, "#121416");
        assert_eq!(loaded.preferences.photo_sizing, "fill");
        assert_eq!(loaded.preferences.slideshow_seconds, 60);
        assert_eq!(loaded.window_size, [640.0, 4320.0]);
        assert!(loaded.presets.user.is_empty());
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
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
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
