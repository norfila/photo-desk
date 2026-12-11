//! The keyword lists: named trees of keywords to offer, such as one for
//! animals and one for people. One is in use at a time; the tree and the
//! type-ahead show it. They live in `keywords.json` beside the settings.
//!
//! A keyword joins a list when it is named here, given to a photo, or read
//! in on request; keywords that photos merely carry do not join by
//! themselves. The lists only remember names to offer. Which photo has which
//! keyword is written in the photos themselves; losing this file loses no
//! keyword.

use crate::keywords::{clean_name, KeywordSet, Path as Keyword};
use crate::library::{atomic_write, backup_corrupt};
use serde_json::{json, Value};
use std::{cmp::Ordering, fs, io, path::PathBuf};

pub struct KeywordList {
    /// Where the lists are kept; `None` keeps them in memory only.
    file: Option<PathBuf>,
    /// Every list. The methods that name no list work on the one in use.
    lists: Vec<Named>,
    active: usize,
    changed: bool,
    /// The file was there but could not be read: it is set aside, not
    /// overwritten, at the first save.
    unreadable: bool,
}

struct Named {
    name: String,
    /// In tree order: a parent before its children, siblings by name.
    paths: Vec<Keyword>,
}

/// The longest name a list may have.
const NAME_LENGTH: usize = 60;

/// A list's name as typed: trimmed, on one line, not too long.
fn list_name(text: &str) -> Option<String> {
    let name: String = text.trim().chars().filter(|c| !c.is_control()).collect();
    (!name.is_empty() && name.chars().count() <= NAME_LENGTH).then_some(name)
}

/// Add a keyword and its parents to one list's paths.
fn add_to(paths: &mut Vec<Keyword>, path: &[String]) -> bool {
    if path.is_empty() || path.iter().any(|name| clean_name(name).as_deref() != Some(name.as_str())) {
        return false;
    }
    let mut added = false;
    for length in 1..=path.len() {
        let part = path[..length].to_vec();
        if let Err(at) = paths.binary_search_by(|p| order(p, &part)) {
            paths.insert(at, part);
            added = true;
        }
    }
    added
}

fn order(a: &Keyword, b: &Keyword) -> Ordering {
    let key = |path: &Keyword| path.iter().map(|name| name.to_lowercase()).collect::<Vec<_>>();
    key(a).cmp(&key(b)).then_with(|| a.cmp(b))
}

/// A typed keyword, parents first and separated by `/`: `Bauwerk / Turm`.
pub fn parse(text: &str) -> Option<Keyword> {
    let names: Option<Keyword> = text.split('/').map(clean_name).collect();
    names.filter(|names| !names.is_empty())
}

impl KeywordList {
    /// One empty list that is not stored, for tests and screenshots.
    pub fn in_memory() -> Self {
        Self {
            file: None,
            lists: vec![Named { name: crate::lang::t("keywords.first_list").to_owned(), paths: Vec::new() }],
            active: 0,
            changed: false,
            unreadable: false,
        }
    }
    /// The lists from `file`. A file from before there were several lists
    /// holds one, which keeps every keyword under the first list's name.
    pub fn load(file: PathBuf) -> Self {
        let mut list = Self::in_memory();
        if let Ok(bytes) = fs::read(&file) {
            match serde_json::from_slice::<Value>(&bytes) {
                Ok(value) => {
                    let read = |entries: &Value| -> Vec<Keyword> {
                        let mut paths = Vec::new();
                        for entry in entries.as_array().into_iter().flatten() {
                            if let Some(path) = entry.as_str().and_then(parse) {
                                add_to(&mut paths, &path);
                            }
                        }
                        paths
                    };
                    if let Some(lists) = value["lists"].as_array() {
                        let mut named: Vec<Named> = Vec::new();
                        for entry in lists {
                            let Some(name) = entry["name"].as_str().and_then(list_name) else {
                                continue;
                            };
                            if !named.iter().any(|other| other.name.to_lowercase() == name.to_lowercase()) {
                                named.push(Named { name, paths: read(&entry["keywords"]) });
                            }
                        }
                        if !named.is_empty() {
                            let active = value["active"].as_str().unwrap_or_default();
                            list.active = named.iter().position(|named| named.name == active).unwrap_or(0);
                            list.lists = named;
                        }
                    } else {
                        list.lists[0].paths = read(&value["keywords"]);
                    }
                }
                Err(_) => list.unreadable = true,
            }
        }
        list.file = Some(file);
        list.changed = false;
        list
    }
    fn paths_mut(&mut self) -> &mut Vec<Keyword> {
        &mut self.lists[self.active].paths
    }
    /// The lists' names, in the order they were made.
    pub fn names(&self) -> Vec<String> {
        self.lists.iter().map(|named| named.name.clone()).collect()
    }
    /// Which list is in use.
    pub fn active(&self) -> usize {
        self.active
    }
    pub fn active_name(&self) -> &str {
        &self.lists[self.active].name
    }
    /// Use another list. Returns whether it changed.
    pub fn use_list(&mut self, index: usize) -> bool {
        if index >= self.lists.len() || index == self.active {
            return false;
        }
        self.active = index;
        self.changed = true;
        true
    }
    fn taken(&self, name: &str, except: Option<usize>) -> bool {
        self.lists.iter().enumerate().any(|(index, named)| Some(index) != except && named.name.to_lowercase() == name.to_lowercase())
    }
    /// A new, empty list, which comes into use. `None` if the name will not
    /// do or another list has it.
    pub fn create_list(&mut self, name: &str) -> Option<usize> {
        let name = list_name(name).filter(|name| !self.taken(name, None))?;
        self.lists.push(Named { name, paths: Vec::new() });
        self.active = self.lists.len() - 1;
        self.changed = true;
        Some(self.active)
    }
    /// Give a list another name. Returns whether it did.
    pub fn rename_list(&mut self, index: usize, name: &str) -> bool {
        let Some(name) = list_name(name).filter(|name| index < self.lists.len() && !self.taken(name, Some(index))) else {
            return false;
        };
        self.lists[index].name = name;
        self.changed = true;
        true
    }
    /// Delete a list with its keywords; the last one stays.
    pub fn delete_list(&mut self, index: usize) -> bool {
        if self.lists.len() < 2 || index >= self.lists.len() {
            return false;
        }
        self.lists.remove(index);
        if self.active > index || self.active == self.lists.len() {
            self.active -= 1;
        }
        self.changed = true;
        true
    }
    /// Move a keyword, with its parents and those below it, from the list in
    /// use to another. Its parents stay here too. Returns whether it moved.
    pub fn move_to_list(&mut self, path: &[String], target: usize) -> bool {
        if target >= self.lists.len() || target == self.active || !self.contains(path) {
            return false;
        }
        let taken: Vec<Keyword> = self.paths().iter().filter(|p| p.starts_with(path)).cloned().collect();
        for keyword in &taken {
            add_to(&mut self.lists[target].paths, keyword);
        }
        self.remove(path);
        self.changed = true;
        true
    }
    /// The list in use as it is now, to put back with `restore`.
    pub fn snapshot(&self) -> (String, Vec<Keyword>) {
        (self.active_name().to_owned(), self.paths().to_vec())
    }
    /// Put back a list as `snapshot` took it, if it is still the one in use.
    pub fn restore(&mut self, (name, paths): (String, Vec<Keyword>)) -> bool {
        if name != self.active_name() {
            return false;
        }
        *self.paths_mut() = paths;
        self.changed = true;
        true
    }
    /// Store the list if it changed since it was loaded or last stored.
    pub fn save(&mut self) -> io::Result<()> {
        let Some(file) = self.file.as_ref().filter(|_| self.changed) else {
            return Ok(());
        };
        if self.unreadable && file.exists() {
            backup_corrupt(file)?;
        }
        self.unreadable = false;
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder)?;
        }
        let lists: Vec<Value> = self
            .lists
            .iter()
            .map(|named| {
                let keywords: Vec<String> = named.paths.iter().map(|path| path.join("/")).collect();
                json!({ "name": named.name, "keywords": keywords })
            })
            .collect();
        let value = json!({ "version": 2, "active": self.active_name(), "lists": lists });
        let bytes = serde_json::to_vec_pretty(&value).map_err(io::Error::other)?;
        atomic_write(file, &bytes)?;
        self.changed = false;
        Ok(())
    }
    /// The keywords of the list in use.
    pub fn paths(&self) -> &[Keyword] {
        &self.lists[self.active].paths
    }
    pub fn contains(&self, path: &[String]) -> bool {
        self.paths().iter().any(|p| p == path)
    }
    pub fn has_children(&self, path: &[String]) -> bool {
        self.paths().iter().any(|p| p.len() > path.len() && p.starts_with(path))
    }
    /// Add a keyword and its parents. Returns whether the list changed.
    pub fn add(&mut self, path: &[String]) -> bool {
        let added = add_to(self.paths_mut(), path);
        self.changed |= added;
        added
    }
    /// Take in the keywords a photo carries (only when asked to).
    pub fn absorb(&mut self, keywords: &KeywordSet) -> bool {
        keywords.paths().iter().fold(false, |added, path| self.add(path) | added)
    }
    /// Take a keyword and those below it from the list.
    pub fn remove(&mut self, path: &[String]) {
        let paths = self.paths_mut();
        let before = paths.len();
        paths.retain(|p| path.is_empty() || !p.starts_with(path));
        let changed = paths.len() != before;
        self.changed |= changed;
    }
    /// Give a keyword another name; those below it move with it. `None` if
    /// the name will not do or is taken.
    pub fn rename(&mut self, path: &[String], name: &str) -> Option<Keyword> {
        let name = clean_name(name)?;
        let (last, parents) = path.split_last()?;
        let mut renamed = parents.to_vec();
        renamed.push(name);
        if !self.contains(path) || (&renamed[..] != path && self.contains(&renamed)) || last.is_empty() {
            return None;
        }
        let paths = self.paths_mut();
        for entry in paths.iter_mut() {
            if entry.starts_with(path) {
                entry.splice(..path.len(), renamed.iter().cloned());
            }
        }
        paths.sort_by(order);
        self.changed = true;
        Some(renamed)
    }
    /// How many keywords are below this one, at any depth.
    pub fn count_below(&self, path: &[String]) -> usize {
        self.paths().iter().filter(|p| p.len() > path.len() && p.starts_with(path)).count()
    }
    /// Move a keyword, with those below it, under `parent` (empty: to the
    /// top). One of the same name already there takes it in. Returns its new
    /// place; `None` if it is not in the list, is there already, or would go
    /// into itself.
    pub fn move_to(&mut self, path: &[String], parent: &[String]) -> Option<Keyword> {
        let (name, current) = path.split_last()?;
        if !self.contains(path) || current == parent || parent.starts_with(path) || !(parent.is_empty() || self.contains(parent)) {
            return None;
        }
        let mut moved = parent.to_vec();
        moved.push(name.clone());
        let paths = self.paths_mut();
        for entry in paths.iter_mut() {
            if entry.starts_with(path) {
                entry.splice(..path.len(), moved.iter().cloned());
            }
        }
        paths.sort_by(order);
        paths.dedup();
        self.changed = true;
        Some(moved)
    }
    /// The keywords a typed text may mean, best first: those whose own name
    /// starts with it, then those with it at the start of a word or a
    /// parent's name, then those that merely contain it.
    pub fn matches(&self, text: &str, limit: usize) -> Vec<Keyword> {
        let wanted: Vec<String> =
            text.split('/').map(|part| part.trim().to_lowercase()).filter(|part| !part.is_empty()).collect();
        let Some((last, parents)) = wanted.split_last() else {
            return Vec::new();
        };
        let mut found: Vec<(u8, &Keyword)> = Vec::new();
        for path in self.paths() {
            let lower: Vec<String> = path.iter().map(|name| name.to_lowercase()).collect();
            let rank = if parents.is_empty() {
                let own = lower.last().map(String::as_str).unwrap_or_default();
                if own.starts_with(last.as_str()) {
                    0
                } else if own.split(' ').any(|word| word.starts_with(last.as_str())) {
                    1
                } else if own.contains(last.as_str()) {
                    2
                } else {
                    continue;
                }
            } else {
                // Typed with parents: they must be the keyword's parents.
                let depth = wanted.len();
                if lower.len() < depth
                    || lower[lower.len() - depth..lower.len() - 1] != *parents
                    || !lower[lower.len() - 1].starts_with(last.as_str())
                {
                    continue;
                }
                0
            };
            found.push((rank, path));
        }
        found.sort_by_key(|(rank, path)| (*rank, path.len()));
        found.into_iter().take(limit).map(|(_, path)| path.clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keywords::tests::{path, set};

    fn names(list: &KeywordList) -> Vec<String> {
        list.paths().iter().map(|p| p.join("/")).collect()
    }

    #[test]
    fn the_list_is_a_tree_in_order() {
        let mut list = KeywordList::in_memory();
        assert!(list.add(&path("Bauwerk/Turm")));
        assert!(list.add(&path("wald")));
        assert!(list.add(&path("Bauwerk/Halle")));
        assert!(!list.add(&path("Bauwerk")), "it came with its children");
        assert!(list.absorb(&set(&["Ort/See", "Bauwerk/Turm"])));
        assert_eq!(names(&list), ["Bauwerk", "Bauwerk/Halle", "Bauwerk/Turm", "Ort", "Ort/See", "wald"]);
        assert!(list.has_children(&path("Bauwerk")) && !list.has_children(&path("wald")));
        // Names that the photos' fields could not hold are not taken in.
        assert!(!list.add(&["a/b".to_owned()]));
        assert!(!list.add(&[" ".to_owned()]));
        list.remove(&path("Bauwerk"));
        assert_eq!(names(&list), ["Ort", "Ort/See", "wald"]);
    }

    #[test]
    fn renaming_moves_the_keywords_below() {
        let mut list = KeywordList::in_memory();
        list.add(&path("Bauwerk/Turm/Alt"));
        list.add(&path("Ort"));
        assert_eq!(list.rename(&path("Bauwerk/Turm"), " Wachturm "), Some(path("Bauwerk/Wachturm")));
        assert_eq!(names(&list), ["Bauwerk", "Bauwerk/Wachturm", "Bauwerk/Wachturm/Alt", "Ort"]);
        assert_eq!(list.rename(&path("Bauwerk"), "Ort"), None, "taken");
        assert_eq!(list.rename(&path("Bauwerk"), "a/b"), None);
        assert_eq!(list.rename(&path("Fehlt"), "Neu"), None);
        assert_eq!(list.rename(&path("Ort"), "ort"), Some(path("ort")), "only the case changes");
    }

    #[test]
    fn a_keyword_moves_with_those_below_it_and_joins_one_of_its_name() {
        let mut list = KeywordList::in_memory();
        for keyword in ["Turm/Alt", "Bauwerk/Halle", "Natur/See", "See"] {
            list.add(&path(keyword));
        }
        assert_eq!(list.count_below(&path("Turm")), 1);
        assert_eq!(list.move_to(&path("Turm"), &path("Bauwerk")), Some(path("Bauwerk/Turm")));
        assert_eq!(names(&list), ["Bauwerk", "Bauwerk/Halle", "Bauwerk/Turm", "Bauwerk/Turm/Alt", "Natur", "Natur/See", "See"]);
        // To the top, where one of its name is: the two become one.
        assert_eq!(list.move_to(&path("Natur/See"), &[]), Some(path("See")));
        assert_eq!(names(&list), ["Bauwerk", "Bauwerk/Halle", "Bauwerk/Turm", "Bauwerk/Turm/Alt", "Natur", "See"]);
        // Not into itself or below itself, not where it is, not under a keyword that is missing.
        assert_eq!(list.move_to(&path("Bauwerk"), &path("Bauwerk")), None);
        assert_eq!(list.move_to(&path("Bauwerk"), &path("Bauwerk/Turm")), None);
        assert_eq!(list.move_to(&path("Bauwerk/Halle"), &path("Bauwerk")), None);
        assert_eq!(list.move_to(&path("See"), &path("Fehlt")), None);
        assert_eq!(list.move_to(&path("Fehlt"), &[]), None);
        assert_eq!(list.count_below(&path("Bauwerk")), 3);
    }

    #[test]
    fn typing_finds_keywords_by_name_and_by_parent() {
        let mut list = KeywordList::in_memory();
        for keyword in ["Bauwerk/Turm", "Bauwerk/Alter Turm", "Ort/Turmstadt", "Natur/Sturm", "Turm"] {
            list.add(&path(keyword));
        }
        let found = |text: &str| -> Vec<String> { list.matches(text, 8).iter().map(|p| p.join("/")).collect() };
        assert_eq!(found("tur"), ["Turm", "Bauwerk/Turm", "Ort/Turmstadt", "Bauwerk/Alter Turm", "Natur", "Natur/Sturm"]);
        assert_eq!(found("bauwerk / tu"), ["Bauwerk/Turm"]);
        assert_eq!(found("bau"), ["Bauwerk"]);
        assert!(found(" ").is_empty() && found("xyz").is_empty());
        assert_eq!(list.matches("t", 2).len(), 2);
        assert_eq!(parse(" Bauwerk / Neuer Turm "), Some(path("Bauwerk/Neuer Turm")));
        assert_eq!(parse("Bauwerk//Turm"), None);
        assert_eq!(parse("a|b"), None);
        assert_eq!(parse(""), None);
    }

    #[test]
    fn the_list_is_stored_and_a_damaged_file_is_set_aside() {
        let folder = std::env::temp_dir().join(format!("photo-viewer-keywords-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let file = folder.join("deeper").join("keywords.json");
        let mut list = KeywordList::load(file.clone());
        assert!(list.paths().is_empty());
        list.save().unwrap();
        assert!(!file.exists(), "nothing to store yet");
        list.add(&path("Bauwerk/Mühle"));
        list.save().unwrap();
        assert_eq!(names(&KeywordList::load(file.clone())), ["Bauwerk", "Bauwerk/Mühle"]);
        // A file that is not a list is kept under another name.
        fs::write(&file, b"{ not json").unwrap();
        let mut list = KeywordList::load(file.clone());
        assert!(list.paths().is_empty());
        list.add(&path("Ort"));
        list.save().unwrap();
        assert_eq!(names(&KeywordList::load(file.clone())), ["Ort"]);
        let kept = fs::read_dir(file.parent().unwrap()).unwrap().flatten().count();
        assert_eq!(kept, 2, "the damaged file is still there");
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_file_with_one_list_keeps_every_keyword_in_the_first() {
        let folder = std::env::temp_dir().join(format!("photo-viewer-keyword-lists-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("keywords.json");
        fs::write(&file, r#"{ "version": 1, "keywords": ["Bauwerk/Mühle", "Ort"] }"#).unwrap();
        let mut list = KeywordList::load(file.clone());
        assert_eq!(list.names(), ["Keywords"]);
        assert_eq!(names(&list), ["Bauwerk", "Bauwerk/Mühle", "Ort"]);
        // A second list, stored with the first and the one in use.
        assert_eq!(list.create_list(" Tiere "), Some(1));
        list.add(&path("Vogel/Amsel"));
        list.save().unwrap();
        let mut again = KeywordList::load(file.clone());
        assert_eq!(again.names(), ["Keywords", "Tiere"]);
        assert_eq!(again.active_name(), "Tiere");
        assert_eq!(names(&again), ["Vogel", "Vogel/Amsel"]);
        assert!(again.use_list(0));
        assert_eq!(names(&again), ["Bauwerk", "Bauwerk/Mühle", "Ort"]);
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn lists_are_made_renamed_deleted_and_keywords_moved_between_them() {
        let mut list = KeywordList::in_memory();
        list.add(&path("Tiere/Vogel/Amsel"));
        list.add(&path("Personen/Anna"));
        assert_eq!(list.create_list("keywords"), None, "the name is taken, whatever its case");
        assert_eq!(list.create_list("  "), None);
        assert_eq!(list.create_list("Tiere"), Some(1));
        assert!(list.paths().is_empty(), "a new list starts empty");
        assert!(list.use_list(0));
        // The keyword goes with those below it and its parents; the parents
        // stay here too.
        assert!(list.move_to_list(&path("Tiere/Vogel"), 1));
        assert_eq!(names(&list), ["Personen", "Personen/Anna", "Tiere"]);
        assert!(!list.move_to_list(&path("Fehlt"), 1) && !list.move_to_list(&path("Tiere"), 0));
        assert!(list.use_list(1));
        assert_eq!(names(&list), ["Tiere", "Tiere/Vogel", "Tiere/Vogel/Amsel"]);
        assert!(!list.rename_list(1, "KEYWORDS") && list.rename_list(1, "Tierwelt"));
        assert_eq!(list.names(), ["Keywords", "Tierwelt"]);
        // Deleting the list in use falls back to the one before; the last stays.
        assert!(list.delete_list(1));
        assert_eq!((list.active(), list.names()), (0, vec!["Keywords".to_owned()]));
        assert!(!list.delete_list(0));
        // A snapshot comes back only into the list it was taken from.
        let before = list.snapshot();
        list.remove(&path("Personen"));
        assert!(list.restore(before));
        assert_eq!(names(&list), ["Personen", "Personen/Anna", "Tiere"]);
    }
}
