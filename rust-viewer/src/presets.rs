//! Filter presets. A few presets are built into the program and therefore
//! exist in every copy of it; the user's own presets, and what they changed
//! about the built-in ones, live in their settings. Removing a built-in
//! preset only hides it there, and "Restore default presets" brings the
//! originals back.

use crate::filters::{PhotoFilter, Rule};
use crate::lang::t;
use crate::library::invalid;
use serde::Serialize;
use serde_json::Value;
use std::io;

/// Built-in presets: (id, field, operator, value). Names come from the
/// language file (`preset.<id>`).
pub const BUILTINS: &[(&str, &str, &str, &str)] = &[
    ("picks", "flag", "is", "pick"),
    ("unrated", "rating", "eq", "0"),
    ("rejected", "flag", "is", "reject"),
    ("three_stars", "rating", "ge", "3"),
];
const MAXIMUM: usize = 64;

fn builtin_name(id: &str) -> String {
    t(&format!("preset.{id}")).to_owned()
}
fn builtin_criteria(id: &str) -> Option<PhotoFilter> {
    BUILTINS
        .iter()
        .find(|(builtin, ..)| *builtin == id)
        .map(|(_, field, op, value)| PhotoFilter::with(vec![Rule::new(field, op, vec![(*value).into()])]))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FilterPreset {
    pub name: String,
    pub criteria: PhotoFilter,
    /// The built-in preset this one stands in for, after the user changed or
    /// renamed that preset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replaces: Option<String>,
}

/// A preset as the menu lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// `builtin:<id>` or `user:<name>`.
    pub key: String,
    pub name: String,
    pub criteria: PhotoFilter,
}

/// Presets read from a file, sorted by what importing them would do.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportPlan {
    pub new: Vec<(String, PhotoFilter)>,
    /// Same name as an existing preset, different rules.
    pub conflicts: Vec<(String, PhotoFilter)>,
    /// Already there, rule for rule.
    pub unchanged: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Presets {
    pub user: Vec<FilterPreset>,
    /// Ids of built-in presets the user removed.
    pub hidden: Vec<String>,
}

fn clean_name(name: &str) -> io::Result<String> {
    let name: String = name.trim().chars().take(80).collect();
    if name.is_empty() {
        Err(invalid(t("preset.error.name")))
    } else {
        Ok(name)
    }
}

impl Presets {
    /// Built-in presets first (the user's version where they changed one),
    /// then the user's own.
    pub fn entries(&self) -> Vec<Entry> {
        let mut entries = Vec::new();
        for (id, ..) in BUILTINS {
            if let Some(own) = self.user.iter().find(|p| p.replaces.as_deref() == Some(id)) {
                entries.push(user_entry(own));
            } else if !self.hidden.iter().any(|h| h == id) {
                entries.push(Entry {
                    key: format!("builtin:{id}"),
                    name: builtin_name(id),
                    criteria: builtin_criteria(id).unwrap_or_default(),
                });
            }
        }
        entries.extend(self.user.iter().filter(|p| p.replaces.is_none()).map(user_entry));
        entries
    }
    pub fn entry(&self, key: &str) -> Option<Entry> {
        self.entries().into_iter().find(|e| e.key == key)
    }
    /// The preset whose rules are exactly `criteria`.
    pub fn matching(&self, criteria: &PhotoFilter) -> Option<Entry> {
        self.entries().into_iter().find(|e| e.criteria.rules == criteria.rules)
    }
    /// Something differs from the presets the program ships with.
    pub fn customized(&self) -> bool {
        !self.hidden.is_empty() || self.user.iter().any(|p| p.replaces.is_some())
    }
    fn name_taken(&self, name: &str, except: Option<&str>) -> bool {
        self.entries()
            .iter()
            .any(|e| Some(e.key.as_str()) != except && e.name.to_lowercase() == name.to_lowercase())
    }
    fn user_index(&self, key: &str) -> Option<usize> {
        let name = key.strip_prefix("user:")?;
        self.user.iter().position(|p| p.name == name)
    }
    /// Save the rules under a new name. Returns the new preset's key.
    pub fn save_new(&mut self, name: &str, criteria: &PhotoFilter) -> io::Result<String> {
        let name = clean_name(name)?;
        if self.name_taken(&name, None) {
            return Err(invalid(t("preset.error.taken")));
        }
        if self.user.len() >= MAXIMUM {
            return Err(invalid(t("preset.error.full")));
        }
        self.user.push(FilterPreset {
            name: name.clone(),
            criteria: criteria.criteria(),
            replaces: None,
        });
        Ok(format!("user:{name}"))
    }
    /// Change a preset's rules or name. A built-in preset becomes the user's
    /// own version of it. Returns the preset's key afterwards.
    fn change(&mut self, key: &str, name: Option<&str>, criteria: Option<&PhotoFilter>) -> io::Result<String> {
        let name = name.map(clean_name).transpose()?;
        if name.as_ref().is_some_and(|name| self.name_taken(name, Some(key))) {
            return Err(invalid(t("preset.error.taken")));
        }
        if let Some(index) = self.user_index(key) {
            let preset = &mut self.user[index];
            if let Some(name) = name {
                preset.name = name;
            }
            if let Some(criteria) = criteria {
                preset.criteria = criteria.criteria();
            }
            return Ok(format!("user:{}", preset.name));
        }
        let Some(id) = key.strip_prefix("builtin:").filter(|id| builtin_criteria(id).is_some()) else {
            return Err(invalid(t("preset.error.missing")));
        };
        let preset = FilterPreset {
            name: name.unwrap_or_else(|| builtin_name(id)),
            criteria: criteria.map_or_else(|| builtin_criteria(id).unwrap_or_default(), PhotoFilter::criteria),
            replaces: Some(id.to_owned()),
        };
        let key = format!("user:{}", preset.name);
        self.user.push(preset);
        Ok(key)
    }
    pub fn update(&mut self, key: &str, criteria: &PhotoFilter) -> io::Result<String> {
        self.change(key, None, Some(criteria))
    }
    pub fn rename(&mut self, key: &str, name: &str) -> io::Result<String> {
        self.change(key, Some(name), None)
    }
    /// Remove a preset. A built-in one (or the user's version of one) is
    /// hidden rather than lost: `restore_defaults` brings it back.
    pub fn remove(&mut self, key: &str) {
        if let Some(index) = self.user_index(key) {
            if let Some(id) = self.user.remove(index).replaces {
                self.hide(&id);
            }
        } else if let Some(id) = key.strip_prefix("builtin:") {
            self.hide(id);
        }
    }
    fn hide(&mut self, id: &str) {
        if builtin_criteria(id).is_some() && !self.hidden.iter().any(|h| h == id) {
            self.hidden.push(id.to_owned());
        }
    }
    /// Show every built-in preset again, as the program ships it. The user's
    /// own presets stay.
    pub fn restore_defaults(&mut self) {
        self.hidden.clear();
        self.user.retain(|p| p.replaces.is_none());
    }

    /// Everything the menu lists, for a presets file.
    pub fn export_value(&self) -> Value {
        let presets: Vec<Value> = self
            .entries()
            .iter()
            .map(|e| serde_json::json!({"name": e.name, "criteria": e.criteria}))
            .collect();
        serde_json::json!({"photo_viewer_presets": 1, "presets": presets})
    }
    /// Sort presets read from a file by what importing them would do.
    pub fn plan_import(&self, incoming: Vec<(String, PhotoFilter)>) -> ImportPlan {
        let mut plan = ImportPlan::default();
        let entries = self.entries();
        for (name, criteria) in incoming {
            let taken = |list: &[(String, PhotoFilter)]| list.iter().any(|(n, _)| n.to_lowercase() == name.to_lowercase());
            if taken(&plan.new) || taken(&plan.conflicts) {
                continue;
            }
            match entries.iter().find(|e| e.name.to_lowercase() == name.to_lowercase()) {
                Some(existing) if existing.criteria.rules == criteria.rules => plan.unchanged += 1,
                Some(_) => plan.conflicts.push((name, criteria)),
                None => plan.new.push((name, criteria)),
            }
        }
        plan
    }
    /// Add the planned presets. Presets whose name is taken either replace
    /// the existing one or are kept beside it under a numbered name.
    pub fn apply_import(&mut self, plan: &ImportPlan, replace: bool) -> io::Result<usize> {
        let mut added = 0;
        for (name, criteria) in &plan.new {
            self.save_new(name, criteria)?;
            added += 1;
        }
        for (name, criteria) in &plan.conflicts {
            let existing = self
                .entries()
                .into_iter()
                .find(|e| e.name.to_lowercase() == name.to_lowercase());
            match existing {
                Some(existing) if replace => {
                    self.update(&existing.key, criteria)?;
                }
                _ => {
                    let free = (2..)
                        .map(|n| format!("{name} ({n})"))
                        .find(|candidate| !self.name_taken(candidate, None))
                        .unwrap_or_default();
                    self.save_new(&free, criteria)?;
                }
            }
            added += 1;
        }
        Ok(added)
    }

    /// The user's presets as settings store them; older settings called
    /// them favorites and had no built-in presets.
    pub fn from_settings(presets: &Value, hidden: &Value) -> Self {
        let mut store = Self::default();
        for item in presets.as_array().into_iter().flatten().take(MAXIMUM) {
            let Some(name) = item["name"].as_str().and_then(|s| clean_name(s).ok()) else {
                continue;
            };
            let replaces = item["replaces"]
                .as_str()
                .filter(|id| builtin_criteria(id).is_some())
                .map(str::to_owned);
            let duplicate = store.user.iter().any(|p| {
                p.name.to_lowercase() == name.to_lowercase()
                    || (replaces.is_some() && p.replaces == replaces)
            });
            if duplicate {
                continue;
            }
            store.user.push(FilterPreset {
                name,
                criteria: PhotoFilter::from_value(&item["criteria"]).criteria(),
                replaces,
            });
        }
        for id in hidden.as_array().into_iter().flatten().filter_map(Value::as_str) {
            store.hide(id);
        }
        store
    }
}

fn user_entry(preset: &FilterPreset) -> Entry {
    Entry {
        key: format!("user:{}", preset.name),
        name: preset.name.clone(),
        criteria: preset.criteria.clone(),
    }
}

/// The presets in a presets file or an exported settings file.
pub fn read_import(value: &Value) -> Result<Vec<(String, PhotoFilter)>, String> {
    let known = value.get("photo_viewer_presets").and_then(Value::as_u64) == Some(1)
        || value.get("photo_viewer_settings").and_then(Value::as_u64) == Some(1);
    let Some(items) = value.get("presets").and_then(Value::as_array).filter(|_| known) else {
        return Err(t("preset.error.file").into());
    };
    Ok(items
        .iter()
        .take(MAXIMUM)
        .filter_map(|item| {
            let name = item["name"].as_str().and_then(|s| clean_name(s).ok())?;
            let criteria = PhotoFilter::from_value(&item["criteria"]).criteria();
            criteria.has_rules().then_some((name, criteria))
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filter(field: &str, op: &str, value: &str) -> PhotoFilter {
        PhotoFilter::with(vec![Rule::new(field, op, vec![value.into()])])
    }
    fn names(presets: &Presets) -> Vec<String> {
        presets.entries().into_iter().map(|e| e.name).collect()
    }

    #[test]
    fn built_in_presets_are_always_there_and_named_by_the_language_file() {
        let presets = Presets::default();
        assert_eq!(names(&presets), ["Picks", "Unrated", "Rejected", "3 stars and up"]);
        for (id, ..) in BUILTINS {
            assert!(crate::lang::try_t(&format!("preset.{id}")).is_some(), "{id} has a name");
        }
        assert_eq!(presets.entry("builtin:three_stars").unwrap().criteria.summary(), "★ ≥ 3");
        assert!(!presets.customized());
    }

    #[test]
    fn removing_a_built_in_preset_only_hides_it() {
        let mut presets = Presets::default();
        presets.remove("builtin:rejected");
        assert_eq!(names(&presets), ["Picks", "Unrated", "3 stars and up"]);
        assert_eq!(presets.hidden, ["rejected"]);
        assert!(presets.customized());
        // The setting round-trips, and the original is one click away.
        let stored = Presets::from_settings(&serde_json::to_value(&presets.user).unwrap(), &serde_json::json!(presets.hidden));
        assert_eq!(stored, presets);
        presets.restore_defaults();
        assert_eq!(names(&presets).len(), 4);
        assert!(!presets.customized());
    }

    #[test]
    fn presets_are_saved_updated_renamed_and_removed() {
        let mut presets = Presets::default();
        let key = presets.save_new("  Sony keepers ", &filter("camera", "contains", "sony")).unwrap();
        assert_eq!(key, "user:Sony keepers");
        assert!(presets.save_new("sony KEEPERS", &PhotoFilter::default()).is_err(), "names are unique");
        assert!(presets.save_new("picks", &PhotoFilter::default()).is_err(), "also against built-in names");
        assert!(presets.save_new("  ", &PhotoFilter::default()).is_err());
        let key = presets.update(&key, &filter("camera", "contains", "nikon")).unwrap();
        assert_eq!(presets.entry(&key).unwrap().criteria.summary(), "Camera contains “nikon”");
        assert!(presets.rename(&key, "Unrated").is_err());
        let key = presets.rename(&key, "Nikon keepers").unwrap();
        assert_eq!(names(&presets), ["Picks", "Unrated", "Rejected", "3 stars and up", "Nikon keepers"]);
        assert_eq!(presets.matching(&filter("camera", "contains", "nikon")).unwrap().key, key);
        presets.remove(&key);
        assert_eq!(presets, Presets::default());
    }

    #[test]
    fn a_changed_built_in_preset_keeps_its_place_and_can_be_restored() {
        let mut presets = Presets::default();
        let key = presets.update("builtin:three_stars", &filter("rating", "ge", "4")).unwrap();
        assert_eq!(key, "user:3 stars and up");
        assert_eq!(names(&presets), ["Picks", "Unrated", "Rejected", "3 stars and up"]);
        assert_eq!(presets.entry(&key).unwrap().criteria.summary(), "★ ≥ 4");
        let key = presets.rename(&key, "4 stars and up").unwrap();
        assert_eq!(names(&presets)[3], "4 stars and up");
        let renamed = presets.rename("builtin:picks", "Keepers").unwrap();
        assert_eq!(names(&presets)[0], "Keepers");
        // Removing the user's version does not bring the original back …
        presets.remove(&key);
        assert_eq!(names(&presets), ["Keepers", "Unrated", "Rejected"]);
        let stored = Presets::from_settings(&serde_json::to_value(&presets.user).unwrap(), &serde_json::json!(presets.hidden));
        assert_eq!(stored, presets);
        // … restoring the defaults does.
        presets.restore_defaults();
        assert_eq!(presets, Presets::default());
        assert!(presets.entry(&renamed).is_none());
    }

    #[test]
    fn exported_presets_import_on_another_computer() {
        let mut home = Presets::default();
        home.save_new("Sony", &filter("camera", "contains", "sony")).unwrap();
        home.update("builtin:picks", &PhotoFilter::with(vec![
            Rule::new("flag", "is", vec!["pick".into()]),
            Rule::new("rating", "ge", vec!["2".into()]),
        ]))
        .unwrap();
        let file = serde_json::to_string(&home.export_value()).unwrap();
        let incoming = read_import(&serde_json::from_str(&file).unwrap()).unwrap();
        assert_eq!(incoming.len(), 5);

        let mut laptop = Presets::default();
        laptop.save_new("sony", &filter("camera", "is", "SONY ILCE-7M3")).unwrap();
        let plan = laptop.plan_import(incoming);
        assert_eq!(plan.unchanged, 3, "the untouched built-in presets");
        assert_eq!(plan.new.len(), 0);
        let clashing: Vec<&str> = plan.conflicts.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(clashing, ["Picks", "Sony"]);

        let mut kept = laptop.clone();
        assert_eq!(kept.apply_import(&plan, false).unwrap(), 2);
        assert_eq!(names(&kept), ["Picks", "Unrated", "Rejected", "3 stars and up", "sony", "Picks (2)", "Sony (2)"]);

        let mut replaced = laptop.clone();
        replaced.apply_import(&plan, true).unwrap();
        assert_eq!(names(&replaced), ["Picks", "Unrated", "Rejected", "3 stars and up", "sony"]);
        assert_eq!(replaced.entries()[0].criteria.summary(), "Picked · ★ ≥ 2");
        assert_eq!(replaced.entries()[4].criteria.summary(), "Camera contains “sony”");

        assert!(read_import(&serde_json::json!({"presets": []})).is_err(), "not a presets file");
        assert!(read_import(&serde_json::json!([1, 2])).is_err());
    }

    #[test]
    fn favorites_from_earlier_versions_become_presets() {
        let old = serde_json::json!([
            {"name": "Best RAW", "criteria": {"rating_mode": "at_least", "rating": 4, "flags": ["pick"], "formats": ["raw"]}},
            {"name": "best raw", "criteria": {}},
            null,
            {"criteria": {}}
        ]);
        let presets = Presets::from_settings(&old, &Value::Null);
        assert_eq!(presets.user.len(), 1);
        assert_eq!(presets.user[0].criteria.summary(), "★ ≥ 4 · Picked · RAW");
        assert_eq!(names(&presets).len(), 5);
    }
}
