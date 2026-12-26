//! The Keywords tab of the right panel: what the selected photos are tagged
//! with, a box to tag them by typing, and the keyword list as a tree with
//! checkboxes. A change shows at once and is written to the photos in the
//! background, through the queue that writes ratings.
//!
//! The photos are the truth. `photos` here is what was read from them when
//! the folder opened plus the changes made since; a photo that could not be
//! written is read again.

use super::*;
use crate::keyword_list::{self, KeywordList};
use crate::keywords::{self, Change, KeywordSet, Path as Keyword, Step};
use crate::dialogs::{button, button_row, primary};
use crate::review_xmp::Refusal;
use crate::tree_lines;
use place::SideTab;

/// A row of the keyword tree, and how far each level is indented.
const ROW: f32 = 22.;
const INDENT: f32 = 16.;
/// The room for a row's arrow, at its indented left edge.
const ARROW: f32 = 16.;

/// How many suggestions the entry box offers.
const SUGGESTIONS: usize = 7;
/// How many photos that could not be written the panel lists by name.
const FAILED_SHOWN: usize = 5;

type FolderKeywords = (Vec<KeywordSet>, Option<usize>);

pub(super) struct KeywordUi {
    pub list: KeywordList,
    /// The keywords of the open folder's photos. A photo that is missing
    /// here has not been read yet.
    pub photos: HashMap<PathBuf, KeywordSet>,
    entry: String,
    highlighted: usize,
    focus_entry: bool,
    search: String,
    collapsed: HashSet<Keyword>,
    /// The keyword being renamed in the tree, the text so far, and whether
    /// its field still has to take the keyboard.
    renaming: Option<(Keyword, String, bool)>,
    /// The last change, turned round, for each photo it touched.
    undo: Vec<(PathBuf, Change)>,
    /// The list in use as it was before the last change to it, which
    /// Ctrl+Z puts back with the photos.
    undo_list: Option<(String, Vec<Keyword>)>,
    /// Photos whose keywords could not be written: file name and reason.
    failed: Vec<(String, String)>,
    /// In how many of the folder's photos each keyword is.
    counts: HashMap<Keyword, usize>,
    counts_dirty: bool,
    /// "Read keywords from a folder": what the reader has sent so far.
    pub(super) folder_rx: Option<Receiver<FolderKeywords>>,
    /// A keyword being named in the tree: its parent (empty at the top),
    /// the name so far, and whether its field still has to take the keyboard.
    creating: Option<(Keyword, String, bool)>,
    /// A move or a deletion that changes photos, waiting for a yes.
    pub confirm: Option<Confirm>,
    /// Where the button for a new keyword was drawn last, for the tests.
    #[cfg(test)]
    pub new_at: Option<Pos2>,
}

/// A change to the keyword list that waits for a yes in a dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Confirm {
    /// Under `parent` (empty: to the top). `merge`: one of its name is there.
    Move { keyword: Keyword, parent: Keyword, photos: usize, merge: bool },
    Delete { keyword: Keyword, photos: usize, below: usize },
    /// A name for a new keyword list (`list` is `None`) or for this one;
    /// `focus`: the field still has to take the keyboard.
    ListName { list: Option<usize>, name: String, focus: bool },
    DeleteList { list: usize, keywords: usize },
}

/// A row of the tree: a keyword, or the field that names a new one.
enum Entry {
    Keyword(Keyword),
    /// Below this parent.
    New(Keyword),
}
impl Entry {
    fn depth(&self) -> usize {
        match self {
            Self::Keyword(keyword) => keyword.len().saturating_sub(1),
            Self::New(parent) => parent.len(),
        }
    }
}

/// What every row of one frame of the tree shares.
struct TreeLook<'a> {
    searching: bool,
    editable: bool,
    /// How many photos the ticks are for.
    total: usize,
    /// The keyword being dragged, if one is.
    dragged: Option<&'a Keyword>,
    /// The mouse button was let go this frame.
    released: bool,
}

impl KeywordUi {
    pub fn new(list: KeywordList) -> Self {
        Self {
            list,
            photos: HashMap::new(),
            entry: String::new(),
            highlighted: 0,
            focus_entry: false,
            search: String::new(),
            collapsed: HashSet::new(),
            renaming: None,
            undo: Vec::new(),
            undo_list: None,
            failed: Vec::new(),
            counts: HashMap::new(),
            counts_dirty: true,
            folder_rx: None,
            creating: None,
            confirm: None,
            #[cfg(test)]
            new_at: None,
        }
    }
}

/// What a tree row or a suggestion asks for, carried out after the drawing.
enum Ask {
    Change(Vec<Step>),
    Filter(String),
    Rename(Keyword, String),
    StartRename(Keyword),
    Forget(Keyword),
    /// Under the second (empty: to the top).
    Move(Keyword, Keyword),
    Delete(Keyword),
    /// Open the field for a new keyword under this one (empty: at the top).
    StartCreate(Keyword),
    /// Put the named keyword into the list, under the first.
    Create(Keyword, String),
    Undo,
    UseList(usize),
    NewList,
    RenameList,
    DeleteList,
    /// Add the keywords of the photos in the folders shown to the list.
    AddShown,
    MoveToList(Keyword, usize),
}

/// Why the tab cannot change keywords right now.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Blocked {
    No,
    NoPhoto,
    /// Saving in the photo files is switched off in the preferences.
    WritingOff,
    /// None of the selected files has a place for keywords.
    Format,
    Reading,
}

pub(super) fn refusal_text(reason: Refusal) -> &'static str {
    t(match reason {
        Refusal::Format => "keywords.refused.format",
        Refusal::Name => "keywords.refused.name",
        Refusal::XmpInParts => "keywords.refused.xmp_in_parts",
        Refusal::XmpUnreadable => "keywords.refused.xmp_unreadable",
        Refusal::TooLarge => "keywords.refused.too_large",
        Refusal::IptcUnreadable => "keywords.refused.iptc_unreadable",
        Refusal::IptcCharacterSet => "keywords.refused.iptc_character_set",
        Refusal::TiffIptc => "keywords.refused.tiff_iptc",
        Refusal::ExifKeywords => "keywords.refused.exif_keywords",
        Refusal::ExifGps => "position.refused.exif_gps",
        Refusal::ExifFull => "position.refused.exif_full",
    })
}

fn shown(path: &[String]) -> String {
    path.join(" / ")
}

impl PhotoApp {
    /// The photos a keyword change goes to: the selection, or the photo
    /// the panel describes.
    pub(super) fn keyword_targets(&self) -> Vec<PathBuf> {
        if self.selection.is_multiple() && !self.comparing() {
            self.selection.selected(&self.visible, self.current.as_ref())
        } else {
            self.review_target().into_iter().collect()
        }
    }
    /// The keywords of a photo, if they are known. Where photo files are
    /// never touched (tests, screenshots) an unread photo has none.
    fn keywords_of(&self, path: &Path) -> Option<&KeywordSet> {
        static NONE: std::sync::OnceLock<KeywordSet> = std::sync::OnceLock::new();
        match self.kw.photos.get(path) {
            Some(set) => Some(set),
            None if !self.files_writable => Some(NONE.get_or_init(KeywordSet::default)),
            None => None,
        }
    }
    fn keywords_blocked(&self, targets: &[PathBuf]) -> Blocked {
        let holding: Vec<&PathBuf> =
            targets.iter().filter(|path| review_xmp::storage(path) != Storage::LibraryOnly).collect();
        if targets.is_empty() {
            Blocked::NoPhoto
        } else if holding.is_empty() {
            Blocked::Format
        } else if !self.settings.preferences.write_xmp {
            Blocked::WritingOff
        } else if holding.iter().any(|path| self.keywords_of(path).is_none()) {
            Blocked::Reading
        } else {
            Blocked::No
        }
    }
    /// A photo's keywords are now `set`: the panel, the folder's counts and
    /// the filter's index follow. Its record no longer says what the file
    /// held when it was read, so it is not written to disk.
    fn keywords_are(&mut self, path: &Path, set: KeywordSet) {
        if let Some(known) = self.records.get_mut(path) {
            known.edited = true;
        }
        if let Some(indexed) = self.metadata.get_mut(path) {
            match set.names().join(", ") {
                names if names.is_empty() => indexed.remove("keywords"),
                names => indexed.insert("keywords".into(), names),
            };
            self.facets_dirty = true;
        }
        self.information_cache.remove(path);
        self.kw.photos.insert(path.to_path_buf(), set);
        self.kw.counts_dirty = true;
    }
    fn save_keyword_list(&mut self) {
        if let Err(error) = self.kw.list.save() {
            self.notice(tf("keywords.list_not_saved", &[("error", &platform::reason(&error))]));
        }
    }
    fn send_keywords(&self, path: &Path, change: Change) {
        if self.files_writable {
            self.send_write(path, review_xmp::Edit { keywords: Some(change), ..Default::default() });
        }
    }
    /// Apply `change` to one photo: at once here, in the background in the
    /// file. Returns what takes it back, if it changed anything.
    fn change_photo_keywords(&mut self, path: &Path, change: &Change) -> Option<Change> {
        let moving = self.transferring.as_ref().is_some_and(|photos| photos.contains(path));
        if moving || review_xmp::storage(path) == Storage::LibraryOnly {
            return None;
        }
        let before = self.keywords_of(path)?.clone();
        let mut after = before.clone();
        change.apply(&mut after);
        if after.same_keywords(&before) {
            return None;
        }
        let back = Change::back(&before, &after);
        self.keywords_are(path, after);
        self.send_keywords(path, change.clone());
        Some(back)
    }
    /// Give keywords to, or take them from, the selected photos.
    pub(super) fn change_keywords(&mut self, steps: Vec<Step>) {
        let targets = self.keyword_targets();
        if self.keywords_blocked(&targets) != Blocked::No {
            return;
        }
        let change = Change(steps);
        let before = self.kw.list.snapshot();
        let mut grew = false;
        for step in &change.0 {
            if let Step::Add(path) = step {
                grew |= self.kw.list.add(path);
            }
        }
        self.save_keyword_list();
        let undo: Vec<(PathBuf, Change)> = targets
            .iter()
            .filter_map(|path| self.change_photo_keywords(path, &change).map(|back| (path.clone(), back)))
            .collect();
        // A keyword new to the list leaves it again with Ctrl+Z.
        if grew {
            self.list_changed(before, undo);
        } else if !undo.is_empty() {
            self.kw.undo = undo;
            self.kw.undo_list = None;
        }
    }
    /// There is a keyword change to take back.
    pub(super) fn can_undo_keywords(&self) -> bool {
        !self.kw.undo.is_empty() || self.kw.undo_list.is_some()
    }
    /// Take back the last keyword change, in every photo it touched, and
    /// put the list back as it was if the change was to the list.
    pub(super) fn undo_keywords(&mut self) {
        let undo = std::mem::take(&mut self.kw.undo);
        let list = self.kw.undo_list.take();
        let photos_back = !undo.is_empty() && self.settings.preferences.write_xmp;
        let restored = list.is_some_and(|list| self.kw.list.restore(list));
        if restored {
            self.save_keyword_list();
        }
        let photos = if photos_back {
            undo.iter().filter(|(path, back)| self.change_photo_keywords(path, back).is_some()).count()
        } else {
            0
        };
        if photos > 0 {
            self.notice(tn("keywords.undone", photos));
        } else if restored {
            self.notice(t("keywords.list_undone"));
        } else {
            self.notice(t("keywords.nothing_to_undo"));
        }
    }
    /// What a change to the list itself is undone with: the list as it is
    /// now, and the photos' side (which may be empty).
    fn list_changed(&mut self, before: (String, Vec<Keyword>), undo: Vec<(PathBuf, Change)>) {
        self.kw.undo = undo;
        self.kw.undo_list = Some(before);
    }
    /// The shown photos that have this keyword, or one below it.
    fn keyword_holders(&self, keyword: &[String]) -> Vec<PathBuf> {
        self.paths
            .iter()
            .filter(|path| self.kw.photos.get(*path).is_some_and(|set| set.paths().iter().any(|p| p.starts_with(keyword))))
            .cloned()
            .collect()
    }
    /// Whether the shown photos can follow a change to the list: all their
    /// keywords are read, and they may be written. Says why not.
    fn keyword_photos_ready(&mut self, holders: &[PathBuf]) -> bool {
        if self.review_import_running {
            self.notice(t("keywords.still_reading"));
            false
        } else if !holders.is_empty() && !self.settings.preferences.write_xmp {
            self.notice(t("keywords.read_only"));
            false
        } else {
            true
        }
    }
    /// A keyword dropped on another, or sent to the top: moved at once if
    /// that changes no photo, otherwise once the dialog has a yes.
    fn ask_move_keyword(&mut self, keyword: Keyword, parent: Keyword) {
        let Some((name, current)) = keyword.split_last() else {
            return;
        };
        if current == parent.as_slice() || parent.starts_with(&keyword) {
            return;
        }
        let holders = self.keyword_holders(&keyword);
        if !self.keyword_photos_ready(&holders) {
            return;
        }
        let mut target = parent.clone();
        target.push(name.clone());
        let merge = self.kw.list.contains(&target);
        if holders.is_empty() && !merge {
            self.move_keyword(&keyword, &parent);
        } else {
            self.kw.confirm = Some(Confirm::Move { keyword, parent, photos: holders.len(), merge });
        }
    }
    /// Move a keyword, with those below it, under `parent` (empty: to the
    /// top), in the list and in the shown photos.
    pub(super) fn move_keyword(&mut self, keyword: &Keyword, parent: &Keyword) {
        let holders = self.keyword_holders(keyword);
        let before = self.kw.list.snapshot();
        let Some(moved) = self.kw.list.move_to(keyword, parent) else {
            return;
        };
        self.kw.collapsed.retain(|path| !path.starts_with(keyword));
        self.kw.collapsed.remove(parent);
        self.save_keyword_list();
        let mut undo = Vec::new();
        for path in holders {
            let change = keywords::moved(&self.kw.photos[&path], keyword, &moved);
            if let Some(back) = self.change_photo_keywords(&path, &change) {
                undo.push((path, back));
            }
        }
        if !undo.is_empty() {
            self.notice(tn("keywords.moved", undo.len()));
        }
        self.list_changed(before, undo);
    }
    fn ask_delete_keyword(&mut self, keyword: Keyword) {
        let holders = self.keyword_holders(&keyword);
        if !self.keyword_photos_ready(&holders) {
            return;
        }
        let below = self.kw.list.count_below(&keyword);
        self.kw.confirm = Some(Confirm::Delete { keyword, photos: holders.len(), below });
    }
    /// Take a keyword, and those below it, off the shown photos and out of
    /// the list. The photos keep its parents.
    pub(super) fn delete_keyword(&mut self, keyword: &Keyword) {
        let holders = self.keyword_holders(keyword);
        let before = self.kw.list.snapshot();
        let change = Change(vec![Step::Remove(keyword.clone())]);
        let undo: Vec<(PathBuf, Change)> = holders
            .iter()
            .filter_map(|path| self.change_photo_keywords(path, &change).map(|back| (path.clone(), back)))
            .collect();
        self.kw.list.remove(keyword);
        self.kw.collapsed.retain(|path| !path.starts_with(keyword));
        self.save_keyword_list();
        if undo.is_empty() {
            self.notice(t("keywords.deleted_list"));
        } else {
            self.notice(tn("keywords.deleted", undo.len()));
        }
        self.list_changed(before, undo);
    }
    /// Use another keyword list. What could be undone belonged to the other.
    fn use_keyword_list(&mut self, index: usize) {
        if self.kw.list.use_list(index) {
            self.kw.renaming = None;
            self.kw.creating = None;
            self.kw.undo.clear();
            self.kw.undo_list = None;
            self.save_keyword_list();
        }
    }
    /// Make a list (`None`) or rename one. Returns whether the name was taken.
    fn name_keyword_list(&mut self, list: Option<usize>, name: &str) -> bool {
        let done = match list {
            None => self.kw.list.create_list(name).is_some(),
            Some(index) => self.kw.list.rename_list(index, name),
        };
        if done {
            self.kw.undo.clear();
            self.kw.undo_list = None;
            self.save_keyword_list();
        } else {
            self.notice(t("keywords.list_name_refused"));
        }
        done
    }
    fn delete_keyword_list(&mut self, index: usize) {
        if self.kw.list.delete_list(index) {
            self.kw.undo.clear();
            self.kw.undo_list = None;
            self.save_keyword_list();
            self.notice(t("keywords.list_deleted"));
        }
    }
    /// Every keyword the photos in the folders shown carry joins the list in
    /// use, on request (they never join by themselves).
    pub(super) fn add_shown_keywords(&mut self) {
        if self.review_import_running {
            self.notice(t("keywords.still_reading"));
            return;
        }
        let before = self.kw.list.snapshot();
        let sets: Vec<KeywordSet> = self.paths.iter().filter_map(|path| self.kw.photos.get(path).cloned()).collect();
        for set in &sets {
            self.kw.list.absorb(set);
        }
        let added = self.kw.list.paths().len() - before.1.len();
        if added > 0 {
            self.save_keyword_list();
            self.notice(tn("keywords.added_shown", added));
            self.list_changed(before, Vec::new());
        } else {
            self.notice(t("keywords.added_none"));
        }
    }
    /// Move a keyword, with those below it, into another list. The photos
    /// do not change.
    fn move_keyword_to_list(&mut self, keyword: &Keyword, index: usize) {
        let name = self.kw.list.names().get(index).cloned().unwrap_or_default();
        if self.kw.list.move_to_list(keyword, index) {
            self.kw.undo.clear();
            self.kw.undo_list = None;
            self.save_keyword_list();
            self.notice(tf("keywords.moved_to_list", &[("keyword", &shown(keyword)), ("list", &name)]));
        }
    }
    /// A keyword named in the tree goes into the list, not onto a photo.
    pub(super) fn create_keyword(&mut self, parent: Keyword, typed: &str) {
        if typed.trim().is_empty() {
            return;
        }
        let Some(names) = keyword_list::parse(typed) else {
            self.notice(t("keywords.rename_refused"));
            return;
        };
        let mut path = parent.clone();
        path.extend(names);
        let before = self.kw.list.snapshot();
        if self.kw.list.add(&path) {
            self.kw.collapsed.remove(&parent);
            self.save_keyword_list();
            self.list_changed(before, Vec::new());
        } else {
            self.notice(t("keywords.exists"));
        }
    }
    /// "Move" or "Delete" for a change that touches photos.
    pub(super) fn keyword_dialog(&mut self, ctx: &Context) {
        let Some(confirm) = self.kw.confirm.clone() else {
            return;
        };
        let (mut open, mut yes) = (true, false);
        let (title, act, photos) = match &confirm {
            Confirm::Move { photos, .. } => (t("keywords.move_title"), t("keywords.move"), *photos),
            Confirm::Delete { photos, .. } => (t("keywords.delete_title"), t("keywords.delete_button"), *photos),
            Confirm::ListName { list: None, .. } => (t("keywords.list_new_title"), t("keywords.list_create"), 0),
            Confirm::ListName { list: Some(_), .. } => (t("keywords.list_rename_title"), t("keywords.list_rename_button"), 0),
            Confirm::DeleteList { .. } => (t("keywords.list_delete_title"), t("keywords.delete_button"), 0),
        };
        let mut typed = match &confirm {
            Confirm::ListName { name, .. } => name.clone(),
            _ => String::new(),
        };
        // Esc says no, as Cancel does.
        let mut cancel = ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        egui::Window::new(title)
            .id(Id::unique("keyword-dialog"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(420.)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.add_space(3.);
                match &confirm {
                    Confirm::Move { keyword, parent, photos, merge } => {
                        let name = keyword.last().cloned().unwrap_or_default();
                        let question = if parent.is_empty() {
                            tf("keywords.move_top", &[("keyword", &shown(keyword))])
                        } else {
                            tf("keywords.move_into", &[("keyword", &shown(keyword)), ("parent", &shown(parent))])
                        };
                        ui.label(question);
                        if *merge {
                            ui.label(if parent.is_empty() {
                                tf("keywords.merge_top", &[("name", &name)])
                            } else {
                                tf("keywords.merge", &[("parent", &shown(parent)), ("name", &name)])
                            });
                        }
                        if *photos > 0 {
                            ui.label(tn("keywords.move_photos", *photos));
                        }
                    }
                    Confirm::Delete { keyword, photos, below } => {
                        ui.label(tf("keywords.delete_ask", &[("keyword", &shown(keyword))]));
                        if *below > 0 {
                            ui.label(tn("keywords.delete_below", *below));
                        }
                        ui.label(if *photos > 0 { tn("keywords.delete_photos", *photos) } else { t("keywords.delete_none").to_owned() });
                    }
                    Confirm::ListName { focus, .. } => {
                        let field = ui.add(
                            text_field(&mut typed)
                                .id_salt("keyword-list-name")
                                .hint_text(t("keywords.list_name_hint"))
                                .desired_width(f32::INFINITY),
                        );
                        if *focus {
                            field.request_focus();
                        }
                        if field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                            yes = true;
                        }
                    }
                    Confirm::DeleteList { list, keywords } => {
                        let name = self.kw.list.names().get(*list).cloned().unwrap_or_default();
                        ui.label(tf("keywords.list_delete_ask", &[("list", &name)]));
                        ui.label(tn("keywords.list_delete_keywords", *keywords));
                        ui.add_space(6.);
                        ui.label(RichText::new(t("keywords.list_delete_note")).small().color(pal().muted));
                    }
                }
                if photos > 0 {
                    ui.add_space(6.);
                    ui.label(RichText::new(t("keywords.scope")).small().color(pal().muted));
                }
                ui.add_space(12.);
                button_row(ui, |ui| {
                    if ui.add(primary(ui, act)).clicked() {
                        yes = true;
                    }
                    if ui.add(button(t("dialog.cancel"))).clicked() {
                        cancel = true;
                    }
                });
            });
        if yes || cancel || !open {
            self.kw.confirm = None;
        } else if let Some(Confirm::ListName { name, focus, .. }) = self.kw.confirm.as_mut() {
            *name = typed.clone();
            *focus = false;
        }
        if yes {
            match confirm {
                Confirm::Move { keyword, parent, .. } => self.move_keyword(&keyword, &parent),
                Confirm::Delete { keyword, .. } => self.delete_keyword(&keyword),
                Confirm::ListName { list, .. } => {
                    // A name that will not do keeps the dialog open.
                    if !self.name_keyword_list(list, &typed) {
                        self.kw.confirm = Some(Confirm::ListName { list, name: typed, focus: true });
                    }
                }
                Confirm::DeleteList { list, .. } => self.delete_keyword_list(list),
            }
        }
    }

    /// One keyword's row: its lines and arrow, a box to tick it on the
    /// selected photos, its name, which ticks it too and is dragged to
    /// move it, and how many of the folder's photos have it.
    #[allow(clippy::too_many_arguments)]
    fn keyword_row(&mut self, ui: &mut egui::Ui, row: Rect, keyword: &Keyword, lines: &[bool], count: usize, look: &TreeLook, ask: &mut Option<Ask>) {
        let depth = if look.searching { 0 } else { keyword.len() - 1 };
        let left = row.left() + depth as f32 * INDENT;
        let branch = !look.searching && self.kw.list.has_children(keyword);
        let pointer_here = ui.rect_contains_pointer(row);
        // A dragged keyword can go into this one: not into itself or below
        // itself, and not where it is already.
        let fits = look.dragged.is_some_and(|dragged| !keyword.starts_with(dragged) && dragged[..dragged.len() - 1] != keyword[..]);
        let painter = ui.painter();
        let band = row.shrink2(egui::vec2(0., 1.));
        if fits && pointer_here {
            painter.rect(band, 5., pal().accent_tint(40), Stroke::new(1.0_f32, pal().accent), egui::StrokeKind::Inside);
            if look.released {
                if let Some(dragged) = egui::DragAndDrop::take_payload::<Keyword>(ui.ctx()) {
                    *ask = Some(Ask::Move((*dragged).clone(), keyword.clone()));
                }
            }
        } else if pointer_here && look.dragged.is_none() {
            painter.rect_filled(band, 5., pal().tint(14));
        }
        if !look.searching {
            let geometry = tree_lines::Geometry { left: row.left(), indent: INDENT, arrow: ARROW / 2. };
            tree_lines::paint(painter, row, &geometry, lines, branch, left + ARROW + 3., tree_lines::stroke());
        }
        if branch {
            let arrow = Rect::from_min_size(egui::pos2(left, row.top()), egui::vec2(ARROW, ROW));
            let fold = ui.interact(arrow, Id::unique(("keyword-fold", keyword)), Sense::click());
            let open = !self.kw.collapsed.contains(keyword);
            let icon = if open { icons::CHEVRON_DOWN } else { icons::CHEVRON_RIGHT };
            icons::paint(ui.painter(), arrow.center(), icon, 12., if fold.hovered() { pal().text } else { pal().muted });
            if fold.clicked() && !self.kw.collapsed.remove(keyword) {
                self.kw.collapsed.insert(keyword.clone());
            }
        }
        let name = keyword.last().cloned().unwrap_or_default();
        let in_folder = self.kw.counts.get(keyword).copied().unwrap_or(0);
        let count_width = if in_folder > 0 { 34. } else { 0. };
        let check = Rect::from_min_size(egui::pos2(left + ARROW + 2., row.top()), egui::vec2(18., ROW));
        let named = Rect::from_min_max(egui::pos2(check.right() + 3., row.top()), egui::pos2((row.right() - count_width).max(check.right() + 40.), row.bottom()));
        if let Some((_, text, focus)) = self.kw.renaming.as_mut().filter(|(path, _, _)| path == keyword) {
            let field = ui.put(named.shrink2(egui::vec2(0., 1.)), text_field(text).id_salt("keyword-rename"));
            if std::mem::take(focus) {
                field.request_focus();
            } else if field.lost_focus() {
                if ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                    *ask = Some(Ask::Rename(keyword.clone(), text.clone()));
                }
                self.kw.renaming = None;
            }
            return;
        }
        let mut ticked = count > 0 && count == look.total;
        let mixed = count > 0 && count < look.total;
        let tick = ui
            .scope_builder(egui::UiBuilder::new().max_rect(check).layout(egui::Layout::left_to_right(Align::Center)), |ui| {
                ui.add_enabled(look.editable, egui::Checkbox::without_text(&mut ticked).indeterminate(mixed))
            })
            .inner;
        let response = ui.interact(named, Id::unique(("keyword-name", keyword)), Sense::click_and_drag());
        response.dnd_set_drag_payload(keyword.clone());
        let label = if look.searching { shown(keyword) } else { name.clone() };
        let mut job = egui::text::LayoutJob::simple_singleline(label.clone(), FontId::proportional(12.), pal().text);
        job.wrap = egui::text::TextWrapping::truncate_at_width(named.width() - 4.);
        let galley = ui.painter().layout_job(job);
        ui.painter().galley(egui::pos2(named.left(), row.center().y - galley.size().y / 2.), galley, pal().text);
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, look.editable, ticked, &label));
        if tick.changed() || (response.clicked() && look.editable) {
            let give = if tick.changed() { ticked } else { !ticked };
            let step = if give { Step::Add(keyword.clone()) } else { Step::Remove(keyword.clone()) };
            *ask = Some(Ask::Change(vec![step]));
        }
        if in_folder > 0 {
            let at = Rect::from_min_max(egui::pos2(row.right() - count_width, row.top()), row.max);
            let link = ui
                .interact(at, Id::unique(("keyword-count", keyword)), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(tf("keywords.filter_hint", &[("keyword", &name)]));
            let color = if link.hovered() { pal().text } else { pal().muted };
            ui.painter().text(at.right_center() - egui::vec2(4., 0.), egui::Align2::RIGHT_CENTER, lang::count(in_folder), FontId::proportional(theme::TINY), color);
            if link.clicked() {
                *ask = Some(Ask::Filter(name.clone()));
            }
        }
        let lists = self.kw.list.names();
        let active = self.kw.list.active();
        response.context_menu(|ui| {
            popup_style(ui, 200.);
            if self.menu_entry(ui, t("keywords.new_below"), None, false, true) {
                *ask = Some(Ask::StartCreate(keyword.clone()));
            }
            if self.menu_entry(ui, t("keywords.rename"), None, false, true) {
                *ask = Some(Ask::StartRename(keyword.clone()));
            }
            if keyword.len() > 1 && self.menu_entry(ui, t("keywords.top_level"), None, false, true) {
                *ask = Some(Ask::Move(keyword.clone(), Vec::new()));
            }
            if lists.len() > 1 {
                // Built like the other entries, so it is lit like them, also
                // while its lists are shown.
                use egui::containers::menu::SubMenuButton;
                let width = if ui.is_sizing_pass() { 0. } else { ui.available_width() };
                let entry = egui::Button::new(t("keywords.move_to_list"))
                    .right_text(SubMenuButton::arrow_atom(None))
                    .min_size(egui::vec2(width, 0.));
                let backdrop = ui.painter().add(egui::Shape::Noop);
                let (response, lists_shown) = SubMenuButton::from_button(entry).ui(ui, |ui| {
                    popup_style(ui, 160.);
                    for (index, name) in lists.iter().enumerate().filter(|(index, _)| *index != active) {
                        if self.menu_entry(ui, name, None, false, true) {
                            *ask = Some(Ask::MoveToList(keyword.clone(), index));
                        }
                    }
                });
                light_menu_entry(ui, backdrop, &response, lists_shown.is_some());
            }
            ui.separator();
            if self.menu_entry(ui, t("keywords.menu_delete"), None, false, true) {
                *ask = Some(Ask::Delete(keyword.clone()));
            }
            if self.menu_entry_with_hint(ui, t("keywords.forget"), None, false, true, Some(t("keywords.forget_hint"))) {
                *ask = Some(Ask::Forget(keyword.clone()));
            }
        });
    }
    /// The row where a new keyword is named, below `parent`.
    fn keyword_new_row(&mut self, ui: &mut egui::Ui, row: Rect, parent: &Keyword, lines: &[bool], ask: &mut Option<Ask>) {
        let left = row.left() + parent.len() as f32 * INDENT;
        let geometry = tree_lines::Geometry { left: row.left(), indent: INDENT, arrow: ARROW / 2. };
        tree_lines::paint(ui.painter(), row, &geometry, lines, false, left + ARROW + 1., tree_lines::stroke());
        let Some((_, text, focus)) = self.kw.creating.as_mut() else {
            return;
        };
        let place = Rect::from_min_max(egui::pos2(left + ARROW + 2., row.top() + 1.), egui::pos2(row.right() - 2., row.bottom() - 1.));
        let field = ui.put(place, text_field(text).id_salt("keyword-new").hint_text(t("keywords.new_hint")));
        if std::mem::take(focus) {
            field.request_focus();
        } else if field.lost_focus() {
            if ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                *ask = Some(Ask::Create(parent.clone(), text.clone()));
            }
            self.kw.creating = None;
        }
    }

    /// Rename a keyword in the list and in the photos of the open folder.
    pub(super) fn rename_keyword(&mut self, old: &Keyword, name: &str) {
        if !self.keyword_photos_ready(&self.keyword_holders(old)) {
            return;
        }
        let before = self.kw.list.snapshot();
        let Some(renamed) = self.kw.list.rename(old, name) else {
            self.notice(t("keywords.rename_refused"));
            return;
        };
        self.save_keyword_list();
        self.list_changed(before, Vec::new());
        if &renamed == old || !self.settings.preferences.write_xmp {
            return;
        }
        // The open folder's photos only: the keywords read in other folders
        // of the session are known too.
        let mut undo = Vec::new();
        for path in self.keyword_holders(old) {
            let steps = self.kw.photos[&path]
                .paths()
                .iter()
                .filter(|keyword| keyword.starts_with(old))
                .flat_map(|keyword| {
                    let mut moved = renamed.clone();
                    moved.extend_from_slice(&keyword[old.len()..]);
                    [Step::Drop(keyword.clone()), Step::Insert(moved)]
                })
                .collect();
            if let Some(back) = self.change_photo_keywords(&path, &Change(steps)) {
                undo.push((path, back));
            }
        }
        // The old name goes from the list; a photo that is not shown and
        // still has it keeps it.
        self.kw.list.remove(old);
        self.save_keyword_list();
        if !undo.is_empty() {
            self.notice(tn("keywords.renamed", undo.len()));
        }
        self.kw.undo = undo;
    }

    /// Another folder is shown. The keywords read from photos stay for the
    /// session, with the rest of their records; what can be undone does not.
    pub(super) fn keywords_folder_changed(&mut self) {
        self.kw.undo.clear();
        self.kw.counts_dirty = true;
    }
    /// The folder pass read a photo's keywords from its file.
    pub(super) fn keywords_read(&mut self, path: PathBuf, set: KeywordSet) {
        self.kw.photos.insert(path, set);
        self.kw.counts_dirty = true;
    }
    /// A photo's keywords could not be written: say so, and show what the
    /// file really holds.
    pub(super) fn keywords_not_written(&mut self, path: &Path, reason: Option<Refusal>, error: &str) {
        let reason = reason.map_or_else(|| error.to_owned(), |reason| refusal_text(reason).to_owned());
        self.notice(tf("keywords.not_written", &[("file", &file_name(path)), ("reason", &reason)]));
        self.kw.failed.push((file_name(path), reason));
        self.kw.undo.retain(|(photo, _)| photo != path);
        if let Ok(set) = review_xmp::read_keywords(path) {
            self.keywords_are(path, set);
        }
    }

    /// The keyword list's menu → "Read keywords from a folder…": take every
    /// keyword found in a folder and its subfolders into the list, in the
    /// background.
    pub(super) fn read_keywords_from_folder(&mut self) {
        match platform::open_folder() {
            Ok(Some(folder)) => self.read_keywords_from(folder),
            Ok(None) => {}
            Err(error) => self.notice(error),
        }
    }
    /// Take every keyword found in `folder` and its subfolders into the
    /// list, in the background (also from the folder tree's right-click).
    pub(super) fn read_keywords_from(&mut self, folder: PathBuf) {
        let (tx, rx) = mpsc::channel::<FolderKeywords>();
        self.kw.folder_rx = Some(rx);
        self.notice(t("keywords.folder_reading"));
        let ctx = self.ctx.clone();
        let _ = thread::Builder::new().name("keyword-folder".into()).spawn(move || {
            let photos = library::discover_images(&folder, true).unwrap_or_default();
            let total = photos.len();
            for chunk in photos.chunks(64) {
                let found: Vec<KeywordSet> = chunk
                    .iter()
                    .filter_map(|path| review_xmp::read_keywords(path).ok())
                    .filter(|set| !set.is_empty())
                    .collect();
                if tx.send((found, None)).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
            let _ = tx.send((Vec::new(), Some(total)));
            ctx.request_repaint();
        });
    }
    /// Take in what the folder reader has sent.
    pub(super) fn poll_keyword_folder(&mut self) {
        let Some(rx) = self.kw.folder_rx.take() else {
            return;
        };
        let before = self.kw.list.paths().len();
        let mut finished = None;
        let mut grew = false;
        while let Ok((found, done)) = rx.try_recv() {
            for set in &found {
                grew |= self.kw.list.absorb(set);
            }
            finished = finished.or(done);
        }
        // Putting back the list as it was before the last change would now
        // drop what the reader added, so that change can no longer be undone.
        if grew && self.kw.undo_list.is_some() {
            self.kw.undo.clear();
            self.kw.undo_list = None;
        }
        match finished {
            Some(photos) => {
                self.save_keyword_list();
                let total = self.kw.list.paths().len();
                self.notice(tf(
                    "keywords.folder_read",
                    &[("photos", &lang::count(photos)), ("keywords", &lang::count(total))],
                ));
            }
            None => {
                if self.kw.list.paths().len() != before {
                    self.kw.counts_dirty = true;
                }
                self.kw.folder_rx = Some(rx);
            }
        }
    }

    /// Show the Keywords tab and put the keyboard into its entry box.
    pub(super) fn show_keywords(&mut self) {
        if self.focused {
            self.viewer_info = true;
        } else {
            self.set_info(true);
        }
        self.side_tab = SideTab::Keywords;
        self.kw.focus_entry = true;
    }

    /// Information, Keywords and Location: what the right panel shows.
    pub(super) fn side_tabs(&mut self, ui: &mut egui::Ui) {
        let tabs = [SideTab::Information, SideTab::Keywords, SideTab::Location];
        // Each tab says its key where it has one.
        let segments = [
            Segment { key: "side-information", icon: None, label: t("info.tab"), hint: None },
            Segment { key: "side-keywords", icon: None, label: t("keywords.title"), hint: Some(self.hint(t("keywords.title"), Command::Keywords)) },
            Segment { key: "side-location", icon: None, label: t("position.title"), hint: None },
        ];
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.;
            let chosen = tabs.iter().position(|tab| *tab == self.side_tab);
            if let Some(clicked) = segmented(ui, &segments, chosen, true, pal().well) {
                self.side_tab = tabs[clicked];
            }
        });
    }

    fn keyword_counts(&mut self) {
        if !std::mem::take(&mut self.kw.counts_dirty) {
            return;
        }
        let mut counts: HashMap<Keyword, usize> = HashMap::new();
        for path in &self.paths {
            for keyword in self.kw.photos.get(path).into_iter().flat_map(KeywordSet::paths) {
                *counts.entry(keyword.clone()).or_default() += 1;
            }
        }
        self.kw.counts = counts;
    }

    /// The tab itself, in the room the panel has above its rating row.
    pub(super) fn keywords_tab(&mut self, ui: &mut egui::Ui) {
        self.keyword_counts();
        let targets = self.keyword_targets();
        let blocked = self.keywords_blocked(&targets);
        let editable = blocked == Blocked::No;
        // Each selected photo's keywords; unread photos count as having none.
        let sets: Vec<KeywordSet> = targets
            .iter()
            .filter(|path| review_xmp::storage(path) != Storage::LibraryOnly)
            .map(|path| self.keywords_of(path).cloned().unwrap_or_default())
            .collect();
        let having = |keyword: &[String]| sets.iter().filter(|set| set.contains(keyword)).count();
        let mut ask: Option<Ask> = None;

        // Photos whose format has no place for keywords are left out of a
        // change, and the note says so.
        let left_out = targets.len() - sets.len();
        let note = match blocked {
            Blocked::No if left_out > 0 => Some(format!(
                "{}\n{}",
                tf("keywords.for_some", &[("count", &lang::count(sets.len())), ("total", &lang::count(targets.len()))]),
                tn("keywords.unable", left_out)
            )),
            Blocked::No if targets.len() > 1 => Some(tn("keywords.for_photos", targets.len())),
            Blocked::No => None,
            Blocked::NoPhoto => Some(t("keywords.no_photo").to_owned()),
            Blocked::WritingOff => Some(t("keywords.read_only").to_owned()),
            Blocked::Format => Some(t("keywords.format").to_owned()),
            Blocked::Reading => Some(t("keywords.reading").to_owned()),
        };
        if let Some(note) = note {
            ui.label(RichText::new(note).size(theme::SMALL).color(pal().muted));
            ui.add_space(2.);
        }

        // The entry box and what it offers.
        let entry = ui.add_enabled(
            editable,
            text_field(&mut self.kw.entry)
                .id_salt("keyword-entry")
                .hint_text(t("keywords.entry_hint"))
                .desired_width(f32::INFINITY),
        );
        if std::mem::take(&mut self.kw.focus_entry) && editable {
            entry.request_focus();
        }
        if entry.changed() {
            self.kw.highlighted = 0;
        }
        // The keyboard stays in the box after a keyword is given, so Ctrl+Z
        // there takes that keyword back; with text in the box it is the
        // box's own undo.
        if entry.has_focus()
            && self.kw.entry.is_empty()
            && ui.input_mut(|input| input.consume_key(crate::shortcuts::CTRL, egui::Key::Z))
        {
            ask = Some(Ask::Undo);
        }
        let typed = self.kw.entry.trim().to_owned();
        let mut offers: Vec<(Keyword, bool)> =
            self.kw.list.matches(&typed, SUGGESTIONS).into_iter().map(|path| (path, false)).collect();
        if let Some(new) = keyword_list::parse(&typed).filter(|new| !self.kw.list.contains(new)) {
            let same = |path: &Keyword| shown(path).to_lowercase() == shown(&new).to_lowercase();
            if !offers.iter().any(|(path, _)| same(path)) {
                offers.push((new, true));
            }
        }
        if !offers.is_empty() && editable {
            if entry.has_focus() {
                let step = ui.input_mut(|input| {
                    i32::from(input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown))
                        - i32::from(input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp))
                });
                self.kw.highlighted =
                    (self.kw.highlighted as i32 + step).rem_euclid(offers.len() as i32) as usize;
            }
            self.kw.highlighted = self.kw.highlighted.min(offers.len() - 1);
            let mut chosen =
                (entry.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter))).then_some(self.kw.highlighted);
            egui::Frame::new().fill(pal().well).corner_radius(6).inner_margin(4).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 1.;
                for (index, (path, new)) in offers.iter().enumerate() {
                    let text = if *new { tf("keywords.create", &[("keyword", &shown(path))]) } else { shown(path) };
                    let lit = index == self.kw.highlighted;
                    let (rect, row) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 22.), Sense::click());
                    if lit || row.hovered() {
                        let fill = if lit { pal().accent_tint(40) } else { pal().tint(14) };
                        ui.painter().rect_filled(rect, 5., fill);
                    }
                    let color = if lit { pal().accent } else { pal().text };
                    let mut job = egui::text::LayoutJob::simple_singleline(text, FontId::proportional(12.), color);
                    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width() - 14.);
                    let galley = ui.painter().layout_job(job);
                    let at = rect.left_center() + egui::vec2(7., -galley.size().y / 2.);
                    ui.painter().galley(at, galley, color);
                    if row.clicked() {
                        chosen = Some(index);
                    }
                }
            });
            if let Some(index) = chosen {
                ask = Some(Ask::Change(vec![Step::Add(offers[index].0.clone())]));
                self.kw.entry.clear();
                self.kw.focus_entry = true;
            }
        }

        // What the selected photos have, each with a cross to take it away.
        let mut on_photos: Vec<Keyword> = Vec::new();
        for keyword in sets.iter().flat_map(KeywordSet::paths) {
            if !on_photos.contains(keyword) {
                on_photos.push(keyword.clone());
            }
        }
        ui.add_space(6.);
        if on_photos.is_empty() && blocked != Blocked::NoPhoto && blocked != Blocked::Format {
            ui.label(RichText::new(t("keywords.none")).size(theme::SMALL).color(pal().dim));
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(4., 4.);
            for keyword in &on_photos {
                let count = having(keyword);
                let tip = if count < sets.len() {
                    tf(
                        "keywords.on_some",
                        &[("keyword", &shown(keyword)), ("count", &lang::count(count)), ("total", &lang::count(sets.len()))],
                    )
                } else {
                    shown(keyword)
                };
                if keyword_chip(ui, keyword.last().map(String::as_str).unwrap_or_default(), &tip, count < sets.len(), editable) {
                    ask = Some(Ask::Change(vec![Step::Remove(keyword.clone())]));
                }
            }
        });
        if !self.kw.failed.is_empty() {
            ui.add_space(6.);
            egui::Frame::new().fill(pal().well).corner_radius(6).inner_margin(6).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(tn("keywords.failed", self.kw.failed.len())).size(theme::SMALL).strong().color(pal().reject),
                );
                for (file, reason) in self.kw.failed.iter().rev().take(FAILED_SHOWN) {
                    ui.label(RichText::new(format!("{file}: {reason}")).size(theme::SMALL).color(pal().text_soft));
                }
                if ui.link(RichText::new(t("keywords.failed_dismiss")).size(theme::SMALL)).clicked() {
                    self.kw.failed.clear();
                }
            });
        }

        // The whole list, as a tree, below the list in use and its menu.
        ui.add_space(8.);
        ui.separator();
        // A row of the chip's height, so the label shares its middle.
        let (list_row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 30.), Sense::hover());
        let layout = egui::Layout::left_to_right(Align::Center);
        let mut read_folder = false;
        ui.scope_builder(egui::UiBuilder::new().max_rect(list_row).layout(layout), |ui| {
            ui.spacing_mut().item_spacing.x = 6.;
            ui.label(RichText::new(t("keywords.list")).size(12.).color(pal().muted));
            let id = Id::unique("keyword-list-menu");
            let open = egui::Popup::is_id_open(ui.ctx(), id);
            let name = self.kw.list.active_name().to_owned();
            let chip = bar_chip(ui, "keyword-list", None, &name, true, open, 200.);
            if chip.clicked() {
                egui::Popup::toggle_id(ui.ctx(), id);
            }
            let (lists, active) = (self.kw.list.names(), self.kw.list.active());
            popup_below(id, &chip, |ui| {
                popup_style(ui, 230.);
                for (index, name) in lists.iter().enumerate() {
                    if self.menu_entry(ui, name, None, index == active, true) {
                        ask = Some(Ask::UseList(index));
                    }
                }
                ui.separator();
                if self.menu_entry(ui, t("keywords.list_new"), None, false, true) {
                    ask = Some(Ask::NewList);
                }
                if self.menu_entry(ui, t("keywords.list_rename"), None, false, true) {
                    ask = Some(Ask::RenameList);
                }
                if self.menu_entry(ui, t("keywords.list_delete"), None, false, lists.len() > 1) {
                    ask = Some(Ask::DeleteList);
                }
                ui.separator();
                let hint = Some(t("keywords.list_add_shown_hint"));
                if self.menu_entry_with_hint(ui, t("keywords.list_add_shown"), None, false, !self.paths.is_empty(), hint) {
                    ask = Some(Ask::AddShown);
                }
                if self.menu_entry(ui, t("keywords.read_folder"), None, false, true) {
                    read_folder = true;
                }
            });
        });
        if read_folder {
            self.read_keywords_from_folder();
        }
        let dragged = egui::DragAndDrop::payload::<Keyword>(ui.ctx());
        let released = ui.input(|input| input.pointer.any_released());
        // From the right: the button, then the search in what it leaves (a
        // width worked out beforehand would miss the button's own spacing,
        // and the panel would widen a little every frame).
        let (search_row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 28.), Sense::hover());
        let layout = egui::Layout::right_to_left(Align::Center);
        ui.scope_builder(egui::UiBuilder::new().max_rect(search_row).layout(layout), |ui| {
            ui.spacing_mut().item_spacing.x = 2.;
            let new = island_icon(ui, "keyword-new", IslandIcon::TagPlus, t("keywords.new"), true, false);
            #[cfg(test)]
            {
                self.kw.new_at = Some(new.rect.center());
            }
            if new.clicked() {
                ask = Some(Ask::StartCreate(Vec::new()));
            }
            ui.add(
                text_field(&mut self.kw.search)
                    .id_salt("keyword-search")
                    .hint_text(t("keywords.search"))
                    .desired_width(ui.available_width()),
            );
        });
        // While a keyword that is below another is dragged, the search row
        // is where it goes to the top.
        if let Some(dragged) = dragged.as_deref().filter(|dragged| dragged.len() > 1) {
            let over = ui.rect_contains_pointer(search_row);
            let painter = ui.painter();
            painter.rect_filled(search_row, 6., pal().raised);
            let (fill, edge) = if over { (pal().accent_tint(40), pal().accent) } else { (pal().tint(10), pal().tint(50)) };
            painter.rect(search_row, 6., fill, Stroke::new(1.0_f32, edge), egui::StrokeKind::Inside);
            let color = if over { pal().accent } else { pal().text_soft };
            painter.text(search_row.center(), egui::Align2::CENTER_CENTER, t("keywords.drop_top"), FontId::proportional(11.5), color);
            if over && released {
                ask = Some(Ask::Move(dragged.clone(), Vec::new()));
            }
        }
        ui.add_space(2.);
        let searching = !self.kw.search.trim().is_empty();
        let rows: Vec<Keyword> = if searching {
            self.kw.list.matches(&self.kw.search, 200)
        } else {
            let collapsed = &self.kw.collapsed;
            let hidden = |path: &Keyword| (1..path.len()).any(|length| collapsed.contains(&path[..length]));
            self.kw.list.paths().iter().filter(|path| !hidden(path)).cloned().collect()
        };
        // A keyword being named gets its row first under its parent, or at
        // the top for one at the top.
        let mut entries: Vec<Entry> = Vec::new();
        let creating = self.kw.creating.as_ref().map(|(parent, _, _)| parent.clone()).filter(|_| !searching);
        if creating.as_ref().is_some_and(Vec::is_empty) {
            entries.push(Entry::New(Vec::new()));
        }
        for keyword in rows {
            let parent = creating.as_ref().filter(|parent| **parent == keyword).cloned();
            entries.push(Entry::Keyword(keyword));
            if let Some(parent) = parent {
                entries.push(Entry::New(parent));
            }
        }
        let depths: Vec<usize> = entries.iter().map(Entry::depth).collect();
        let lines = if searching { vec![Vec::new(); entries.len()] } else { tree_lines::continuing(&depths) };
        let tally: Vec<usize> = entries
            .iter()
            .map(|entry| match entry {
                Entry::Keyword(keyword) => having(keyword),
                Entry::New(_) => 0,
            })
            .collect();
        let look = TreeLook { searching, editable, total: sets.len(), dragged: dragged.as_deref(), released };
        egui::ScrollArea::vertical().id_salt("keyword-tree").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            if self.kw.list.paths().is_empty() && creating.is_none() {
                ui.label(RichText::new(t("keywords.list_empty")).size(theme::SMALL).color(pal().dim));
            } else if entries.is_empty() {
                ui.label(RichText::new(t("keywords.no_match")).size(theme::SMALL).color(pal().dim));
            }
            // A keyword dragged near the top or the bottom scrolls the tree.
            if let (Some(_), Some(pointer)) = (look.dragged, ui.ctx().pointer_hover_pos()) {
                let clip = ui.clip_rect();
                if clip.contains(pointer) {
                    let step = if pointer.y < clip.top() + 24. {
                        6.
                    } else if pointer.y > clip.bottom() - 24. {
                        -6.
                    } else {
                        0.
                    };
                    if step != 0. {
                        ui.scroll_with_delta(egui::vec2(0., step));
                        ui.ctx().request_repaint();
                    }
                }
            }
            for (index, entry) in entries.iter().enumerate() {
                let (row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), ROW), Sense::hover());
                match entry {
                    Entry::Keyword(keyword) => self.keyword_row(ui, row, keyword, &lines[index], tally[index], &look, &mut ask),
                    Entry::New(parent) => self.keyword_new_row(ui, row, parent, &lines[index], &mut ask),
                }
            }
        });
        // What is dragged follows the pointer.
        if let (Some(dragged), Some(pointer)) = (look.dragged, ui.ctx().pointer_interact_pos()) {
            let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::unique("keyword-dragged")));
            let galley = painter.layout_no_wrap(shown(dragged), FontId::proportional(12.), pal().text);
            let rect = Rect::from_min_size(pointer + egui::vec2(14., 8.), galley.size() + egui::vec2(16., 8.));
            painter.rect(rect, 6., pal().raised, Stroke::new(1.0_f32, pal().tint(50)), egui::StrokeKind::Inside);
            painter.galley(rect.min + egui::vec2(8., 4.), galley, pal().text);
        }

        match ask {
            Some(Ask::Change(steps)) => self.change_keywords(steps),
            Some(Ask::Filter(name)) => {
                self.ensure_index();
                self.filter_by_metadata("keywords", &name, "is");
            }
            Some(Ask::Rename(keyword, name)) => self.rename_keyword(&keyword, &name),
            Some(Ask::StartRename(keyword)) => {
                let name = keyword.last().cloned().unwrap_or_default();
                self.kw.creating = None;
                self.kw.renaming = Some((keyword, name, true));
            }
            Some(Ask::Move(keyword, parent)) => self.ask_move_keyword(keyword, parent),
            Some(Ask::Delete(keyword)) => self.ask_delete_keyword(keyword),
            Some(Ask::StartCreate(parent)) => {
                self.kw.collapsed.remove(&parent);
                self.kw.search.clear();
                self.kw.renaming = None;
                self.kw.creating = Some((parent, String::new(), true));
            }
            Some(Ask::Create(parent, name)) => self.create_keyword(parent, &name),
            Some(Ask::Undo) => self.undo_keywords(),
            Some(Ask::Forget(keyword)) => {
                let before = self.kw.list.snapshot();
                self.kw.list.remove(&keyword);
                self.save_keyword_list();
                self.list_changed(before, Vec::new());
            }
            Some(Ask::UseList(index)) => self.use_keyword_list(index),
            Some(Ask::NewList) => self.kw.confirm = Some(Confirm::ListName { list: None, name: String::new(), focus: true }),
            Some(Ask::RenameList) => {
                let (list, name) = (self.kw.list.active(), self.kw.list.active_name().to_owned());
                self.kw.confirm = Some(Confirm::ListName { list: Some(list), name, focus: true });
            }
            Some(Ask::DeleteList) => {
                let (list, keywords) = (self.kw.list.active(), self.kw.list.paths().len());
                self.kw.confirm = Some(Confirm::DeleteList { list, keywords });
            }
            Some(Ask::AddShown) => self.add_shown_keywords(),
            Some(Ask::MoveToList(keyword, index)) => self.move_keyword_to_list(&keyword, index),
            None => {}
        }
    }

    #[cfg(test)]
    pub(super) fn kw_entry_is_empty(&self) -> bool {
        self.kw.entry.is_empty()
    }
    /// For the screenshots: text in the entry box, as if typed.
    pub(super) fn capture_keyword_entry(&mut self, text: &str) {
        self.kw.entry = text.to_owned();
        self.kw.focus_entry = !text.is_empty();
    }
    /// Sample keywords for the screenshots, where photo files are not read.
    pub(super) fn capture_sample_keywords(&mut self) {
        let sample = [
            &["Building", "Building/Lighthouse"][..],
            &["Building", "Building/Barn", "Coast"],
            &["Coast", "Coast/Cliffs"],
            &["Building", "Building/Church", "Evening light"],
            &[],
            &["Coast"],
        ];
        for (index, path) in self.paths.clone().iter().enumerate() {
            let mut set = KeywordSet::default();
            for keyword in sample[index % sample.len()] {
                set.add(&keyword.split('/').map(str::to_owned).collect::<Vec<_>>());
            }
            self.kw.list.absorb(&set);
            self.kw.photos.insert(path.clone(), set);
        }
        for keyword in ["Building/Bridge", "Nature/Forest/Birch", "Nature/Lake"] {
            self.kw.list.add(&keyword.split('/').map(str::to_owned).collect::<Vec<_>>());
        }
        self.kw.counts_dirty = true;
    }
}

/// A keyword on the selected photos: its name and a cross that takes it
/// away. Dimmer when only some of the photos have it. Returns whether the
/// cross was clicked.
fn keyword_chip(ui: &mut egui::Ui, name: &str, tip: &str, partial: bool, removable: bool) -> bool {
    let color = if partial { pal().muted } else { pal().text };
    let galley = ui.painter().layout_no_wrap(name.to_owned(), FontId::proportional(12.), color);
    let cross = if removable { 18. } else { 6. };
    let size = egui::vec2((galley.size().x + 10. + cross).min(ui.available_width().max(60.)), 22.);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let response = response.on_hover_text(tip);
    let fill = if partial { Color32::TRANSPARENT } else { pal().tint(14) };
    ui.painter().rect(rect, 11., fill, Stroke::new(1.0_f32, pal().tint(if partial { 40 } else { 14 })), egui::StrokeKind::Inside);
    let text = rect.left_center() + egui::vec2(9., -galley.size().y / 2.);
    ui.painter().with_clip_rect(rect.with_max_x(rect.right() - cross)).galley(text, galley, color);
    if !removable {
        return false;
    }
    let center = egui::pos2(rect.right() - 11., rect.center().y);
    let hit = Rect::from_center_size(center, egui::vec2(18., 20.));
    let remove = ui.interact(hit, response.id.with("remove"), Sense::click()).on_hover_text(t("keywords.remove"));
    let stroke = Stroke::new(1.3_f32, if remove.hovered() { pal().reject } else { pal().muted });
    for (from, to) in [((-3., -3.), (3., 3.)), ((-3., 3.), (3., -3.))] {
        ui.painter().line_segment([center + egui::vec2(from.0, from.1), center + egui::vec2(to.0, to.1)], stroke);
    }
    remove.clicked()
}
