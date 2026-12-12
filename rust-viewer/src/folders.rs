//! The folder tree: a panel on the left with the folders you add to it and,
//! under each, its subfolders. A click opens a folder's photos, with those
//! of the folders inside it unless that is switched off; Ctrl+click shows
//! the photos of several folders together.
//!
//! Nothing is read until it is asked for. A folder's subfolders are listed
//! when it is opened in the tree, on a thread of their own, so a slow or
//! unplugged drive never holds up the window; drawing the tree touches no
//! disk at all. What was listed is kept until the folder is opened in the
//! tree again, which lists it afresh.

use super::*;
use crate::persistence::FOLDERS_WIDTH;
use crate::tree_lines;

const ROW: f32 = 26.;
const INDENT: f32 = 16.;
/// The arrow's room at a row's indented left edge; the folder follows it.
/// One indent on, a subfolder's arrow sits under the folder's icon.
const ARROW: f32 = 16.;

/// A folder inside a folder of the tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Child {
    pub path: PathBuf,
    pub name: String,
    /// It has folders of its own, so it can be opened in the tree.
    pub parent: bool,
}

use library::listed_folder as listed;
/// The folders in `folder`, in order of name. One that cannot be read is
/// left out; only `folder` itself failing is an error.
pub(super) fn subfolders(folder: &Path) -> std::io::Result<Vec<Child>> {
    let mut children: Vec<Child> = std::fs::read_dir(folder)?
        .flatten()
        .filter(listed)
        .map(|entry| {
            let path = entry.path();
            let parent = std::fs::read_dir(&path).is_ok_and(|inside| inside.flatten().any(|entry| listed(&entry)));
            Child { name: entry.file_name().to_string_lossy().into_owned(), path, parent }
        })
        .collect();
    children.sort_by(|a, b| library::natural_compare(&a.name, &b.name));
    Ok(children)
}

type Listed = (PathBuf, Option<Vec<Child>>);

pub(super) struct FoldersUi {
    /// The subfolders of each folder that was opened in the tree; `None`
    /// for one that could not be read.
    listings: HashMap<PathBuf, Option<Vec<Child>>>,
    reading: HashSet<PathBuf>,
    /// The folders that are open in the tree, showing their subfolders.
    open: HashSet<PathBuf>,
    tx: Sender<Listed>,
    rx: Receiver<Listed>,
    /// The folder whose photos are shown; of several, the first.
    pub current: Option<PathBuf>,
    /// Every folder that was opened to show what is shown.
    pub chosen: Vec<PathBuf>,
    /// Folders inside a chosen one whose photos (and those of the folders
    /// inside them) are not shown with it.
    pub left_out: Vec<PathBuf>,
    /// The folder last clicked or Ctrl+clicked in the tree, where a
    /// Shift+click's run of folders starts.
    anchor: Option<PathBuf>,
    /// The shown folders are being read again: the view stays as it is.
    pub again: bool,
    /// The folder being opened was clicked in the tree.
    pub from_tree: bool,
    /// The shown folder's row is to be scrolled into view, once it is there.
    reveal: bool,
    /// Where the subfolder switch was drawn last, for the tests.
    #[cfg(test)]
    pub subfolders_at: Option<Pos2>,
    /// The middle of the preparer's ring, while it is drawn: the
    /// screenshots rest the pointer on it.
    pub ring_at: Option<Pos2>,
}
impl Default for FoldersUi {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            listings: HashMap::new(),
            reading: HashSet::new(),
            open: HashSet::new(),
            tx,
            rx,
            current: None,
            chosen: Vec::new(),
            left_out: Vec::new(),
            anchor: None,
            again: false,
            from_tree: false,
            reveal: false,
            #[cfg(test)]
            subfolders_at: None,
            ring_at: None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Arrow {
    /// No folders inside.
    None,
    Closed,
    Open,
    /// Open, and its folders are being read.
    Reading,
    /// Open, and it could not be read.
    Failed,
}
struct Row {
    path: PathBuf,
    name: String,
    depth: usize,
    root: bool,
    arrow: Arrow,
    /// For each level down to this row: whether its tree line runs on below.
    more: Vec<bool>,
}
enum Act {
    Show(PathBuf),
    /// Show its photos beside those that are shown, or no longer.
    Also(PathBuf),
    /// Shift+click on the row at this place in the tree: the folders from
    /// the last one clicked to it; with Ctrl, added to those shown.
    Run(usize, bool),
    Toggle(PathBuf),
    Remove(PathBuf),
    Explorer(PathBuf),
    /// Take the keywords of the photos in it into the keyword list.
    ReadKeywords(PathBuf),
}

impl PhotoApp {
    pub(super) fn folders_showing(&self) -> bool {
        self.settings.browsing.folders
    }
    pub(super) fn toggle_folders(&mut self) {
        self.settings.browsing.folders = !self.settings.browsing.folders;
        self.save_settings();
        if self.settings.browsing.folders {
            self.folders_reveal();
        }
    }
    /// Lists `folder`'s subfolders in the background.
    fn folders_list(&mut self, folder: &Path) {
        if !self.folders.reading.insert(folder.to_path_buf()) {
            return;
        }
        let (folder, tx, ctx) = (folder.to_path_buf(), self.folders.tx.clone(), self.ctx.clone());
        let _ = thread::Builder::new().name("folder-tree".into()).spawn(move || {
            let children = subfolders(&folder).ok();
            if tx.send((folder, children)).is_ok() {
                ctx.request_repaint();
            }
        });
    }
    /// Each frame: the listings that were read.
    pub(super) fn poll_folders(&mut self) {
        while let Ok((folder, children)) = self.folders.rx.try_recv() {
            self.folders.reading.remove(&folder);
            self.folders.listings.insert(folder, children);
        }
    }
    /// Opens or closes a folder in the tree. Opening lists it afresh.
    fn folders_toggle(&mut self, folder: &Path) {
        if !self.folders.open.remove(folder) {
            self.folders.open.insert(folder.to_path_buf());
            self.folders_list(folder);
        }
    }
    /// The folder whose photos are shown changed: the tree opens down to it.
    pub(super) fn folders_reveal(&mut self) {
        let Some(current) = self.folders.current.clone() else {
            return;
        };
        if !self.folders_showing() {
            return;
        }
        let roots: Vec<PathBuf> = self.settings.browsing.roots.iter().map(PathBuf::from).collect();
        for root in roots.iter().filter(|root| current.starts_with(root) && current != **root) {
            // The root and every folder between it and the shown one.
            let mut above: Vec<&Path> = current.ancestors().skip(1).take_while(|folder| folder.starts_with(root)).collect();
            above.reverse();
            for folder in above {
                if self.folders.open.insert(folder.to_path_buf()) || !self.folders.listings.contains_key(folder) {
                    self.folders_list(folder);
                }
            }
        }
        self.folders.reveal = true;
    }
    /// A folder clicked in the tree: its photos are shown. It does not join
    /// the recent folders (a walk through the tree would fill them).
    fn open_from_tree(&mut self, folder: PathBuf) {
        // A folder that is clicked comes whole.
        if !self.positions_wait() {
            self.folders.left_out.clear();
        }
        self.folders.anchor = Some(folder.clone());
        self.folders.from_tree = true;
        self.open_paths(vec![folder], false);
        self.folders.from_tree = false;
    }
    /// Whether this folder's photos are among the shown ones.
    pub(super) fn folder_shown(&self, folder: &Path) -> bool {
        library::folder_shown(folder, &self.folders.chosen, &self.folders.left_out, self.settings.browsing.subfolders)
    }
    /// A folder Ctrl+clicked in the tree: its photos join the shown ones, or
    /// leave them. A folder inside a shown one is left out of it, and comes
    /// back with the next Ctrl+click. One chosen folder always stays. The
    /// view stays as it is.
    fn also_from_tree(&mut self, folder: PathBuf) {
        let folder = library::absolute_path(&folder).unwrap_or(folder);
        self.folders.anchor = Some(folder.clone());
        let inside = self.settings.browsing.subfolders;
        let (mut chosen, mut left_out) = (self.folders.chosen.clone(), self.folders.left_out.clone());
        // Positions that wait are asked about first; the click is made again after that.
        if !self.positions_wait() {
            let shown = library::folder_shown(&folder, &chosen, &left_out, inside);
            // Without its own mark the folder is what the folders around it
            // make it; if that is what it was, it gets the opposite mark.
            chosen.retain(|other| *other != folder);
            left_out.retain(|other| *other != folder);
            if library::folder_shown(&folder, &chosen, &left_out, inside) == shown {
                if shown { &mut left_out } else { &mut chosen }.push(folder);
            }
            if chosen.is_empty() {
                return;
            }
            self.folders.left_out = left_out;
        }
        self.folders.from_tree = true;
        self.folders.again = true;
        self.open_paths(chosen, false);
        self.folders.from_tree = false;
        self.folders.again = false;
    }
    /// Shift+click on the row at `index`: the folders from the last one
    /// clicked down or up to this one, as the tree lists them now, are
    /// shown; with Ctrl they join those shown. The view stays as it is.
    /// Without a folder clicked before, it is a plain click.
    fn run_from_tree(&mut self, index: usize, add: bool) {
        let rows = self.folder_rows();
        let Some(clicked) = rows.get(index).map(|row| row.path.clone()) else {
            return;
        };
        // The anchor's row nearest to the clicked one (a folder can have two rows).
        let anchor = self.folders.anchor.as_ref().and_then(|anchor| {
            rows.iter().enumerate().filter(|(_, row)| row.path == *anchor).map(|(at, _)| at).min_by_key(|at| at.abs_diff(index))
        });
        let Some(anchor) = anchor else {
            self.open_from_tree(clicked);
            return;
        };
        let mut run: Vec<PathBuf> = Vec::new();
        for row in &rows[anchor.min(index)..=anchor.max(index)] {
            if !run.contains(&row.path) {
                run.push(row.path.clone());
            }
        }
        if self.positions_wait() {
            // Asked about first; the click is made again after that.
            self.folders.from_tree = true;
            self.open_paths(run, false);
            self.folders.from_tree = false;
            return;
        }
        let chosen = if add {
            let mut chosen = self.folders.chosen.clone();
            chosen.extend(run.iter().filter(|folder| !self.folders.chosen.contains(folder)).cloned());
            self.folders.left_out.retain(|left| !run.contains(left));
            chosen
        } else {
            self.folders.left_out.clear();
            run
        };
        self.folders.from_tree = true;
        self.folders.again = true;
        self.open_paths(chosen, false);
        self.folders.from_tree = false;
        self.folders.again = false;
    }
    /// Whether a folder's photos come with those of the folders inside it.
    pub(super) fn toggle_subfolders(&mut self) {
        self.settings.browsing.subfolders = !self.settings.browsing.subfolders;
        self.save_settings();
        self.reopen_folders();
    }
    /// Read the shown folders again. The shown photo, the view and the
    /// filter stay.
    fn reopen_folders(&mut self) {
        if self.folders.chosen.is_empty() || self.positions_wait() {
            return;
        }
        let filter = self.filter.clone();
        self.folders.from_tree = true;
        self.folders.again = true;
        self.open_paths(self.folders.chosen.clone(), false);
        self.folders.from_tree = false;
        self.folders.again = false;
        self.filter = filter;
    }
    /// Folders that were opened (File → Open folder…, a recent folder, one
    /// dropped on the window or opened from Explorer) join the tree, shown
    /// open, unless they lie in a folder that is in it already. A photo
    /// opened on its own does not bring its folder.
    pub(super) fn folders_adopt(&mut self, opened: &[PathBuf]) {
        let mut added = false;
        for folder in opened.iter().filter(|path| path.is_dir()) {
            if self.settings.browsing.in_tree(folder) || !self.settings.browsing.add_root(&folder.to_string_lossy()) {
                continue;
            }
            added = true;
            self.folders.open.insert(folder.clone());
            self.folders_list(folder);
        }
        if added {
            self.save_settings();
            self.tree_changed(None);
        }
    }
    /// Asks for a folder and adds it to the tree.
    fn folders_add(&mut self) {
        match platform::open_folder() {
            Ok(Some(folder)) => {
                let folder = library::absolute_path(&folder).unwrap_or(folder);
                if self.settings.browsing.add_root(&folder.to_string_lossy()) {
                    self.save_settings();
                    self.tree_changed(None);
                }
                // Shown open, also when it was in the tree already.
                self.folders.open.insert(folder.clone());
                self.folders_list(&folder);
            }
            Ok(None) => (),
            Err(error) => self.notice(error),
        }
    }
    /// The tree as the rows it shows now, from the top.
    fn folder_rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        // Depth first; a stack of what is still to come, the next on top.
        let mut waiting: Vec<(PathBuf, String, usize, bool, bool)> = self
            .settings
            .browsing
            .roots
            .iter()
            .rev()
            .map(|root| {
                let path = PathBuf::from(root);
                // A drive has no name of its own.
                let name = Some(file_name(&path)).filter(|name| !name.is_empty()).unwrap_or_else(|| root.clone());
                (path, name, 0, true, true)
            })
            .collect();
        while let Some((path, name, depth, root, parent)) = waiting.pop() {
            let open = self.folders.open.contains(&path);
            let arrow = match (open, self.folders.listings.get(&path)) {
                (true, Some(Some(children))) if children.is_empty() => Arrow::None,
                (true, Some(Some(children))) => {
                    waiting.extend(children.iter().rev().map(|child| (child.path.clone(), child.name.clone(), depth + 1, false, child.parent)));
                    Arrow::Open
                }
                (true, Some(None)) => Arrow::Failed,
                (true, None) => Arrow::Reading,
                // A folder of the list that was read and has none inside.
                (false, Some(Some(children))) if children.is_empty() => Arrow::None,
                (false, _) if parent => Arrow::Closed,
                (false, _) => Arrow::None,
            };
            rows.push(Row { path, name, depth, root, arrow, more: Vec::new() });
        }
        let depths: Vec<usize> = rows.iter().map(|row| row.depth).collect();
        for (row, more) in rows.iter_mut().zip(tree_lines::continuing(&depths)) {
            row.more = more;
        }
        rows
    }
    pub(super) fn folders_panel(&mut self, root: &mut egui::Ui) {
        let width = self.settings.browsing.folders_width.clamp(FOLDERS_WIDTH.0, FOLDERS_WIDTH.1);
        let mut act = None;
        let mut add = false;
        let mut subfolders = false;
        // The preparer's progress, beside the panel's title.
        let preparing = self.prepare_status();
        self.prepare_shown.store(true, Ordering::Relaxed);
        let panel = egui::Panel::left("folders")
            .default_size(width)
            .size_range(FOLDERS_WIDTH.0..=FOLDERS_WIDTH.1)
            .resizable(true)
            .frame(egui::Frame::new().fill(pal().raised).inner_margin(panel_padding(8, 8, PanelEdge::Right)))
            .show(root, |ui| {
                // One row of the buttons' height, so the title sits on their middle.
                let (header, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 28.), Sense::hover());
                let layout = egui::Layout::left_to_right(Align::Center);
                ui.scope_builder(egui::UiBuilder::new().max_rect(header).layout(layout), |ui| {
                    ui.add_space(6.);
                    ui.label(RichText::new(t("folders.title")).size(12.).strong());
                    let label = preparing.as_ref().map_or("", |(_, line)| line.as_str());
                    let ring = controls::progress_ring(ui, preparing.as_ref().map(|(ring, _)| *ring), label);
                    self.folders.ring_at = preparing.is_some().then(|| ring.rect.center());
                    match &preparing {
                        // A full store stops the preparing: the hint's "carries on" would not hold.
                        Some((controls::Ring::Halted, _)) => {
                            ring.on_hover_text(label);
                        }
                        Some(_) => {
                            ring.on_hover_text(format!("{label}\n{}", t("folders.prepare_hint")));
                        }
                        None => {}
                    }
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 2.;
                        add = island_icon(ui, "folders-add", IslandIcon::FolderPlus, t("folders.add"), true, false).clicked();
                        let inside = self.settings.browsing.subfolders;
                        let tip = format!("{}\n{}", t("folders.subfolders"), t("folders.subfolders_hint"));
                        let switch = island_icon(ui, "folders-subfolders", IslandIcon::Subfolders, &tip, true, inside);
                        #[cfg(test)]
                        {
                            self.folders.subfolders_at = Some(switch.rect.center());
                        }
                        subfolders = switch.clicked();
                    });
                });
                ui.add_space(4.);
                let rows = self.folder_rows();
                if rows.is_empty() {
                    ui.add_space(6.);
                    ui.horizontal_wrapped(|ui| {
                        ui.add_space(6.);
                        ui.label(RichText::new(t("folders.empty")).size(12.).color(pal().muted));
                    });
                    return;
                }
                let mut area = egui::ScrollArea::vertical().id_salt("folders-scroll").auto_shrink(false);
                if self.folders.reveal {
                    match rows.iter().position(|row| Some(&row.path) == self.folders.current.as_ref()) {
                        // A third of the way down, so the folders above show.
                        Some(index) => {
                            self.folders.reveal = false;
                            area = area.vertical_scroll_offset((index as f32 * ROW - ui.available_height() / 3.).max(0.));
                        }
                        // Not listed yet, or not in the tree at all.
                        None => self.folders.reveal = !self.folders.reading.is_empty(),
                    }
                }
                ui.spacing_mut().item_spacing.y = 0.;
                area.show_rows(ui, ROW, rows.len(), |ui, range| {
                    for (index, row) in rows.iter().enumerate().take(range.end).skip(range.start) {
                        self.folder_row(ui, index, row, &mut act);
                    }
                });
            });
        // The width the panel was dragged to, once the mouse lets go.
        let shown = panel.response.rect.width();
        if (shown - self.settings.browsing.folders_width).abs() > 0.5 && !root.ctx().input(|input| input.pointer.any_down()) {
            self.settings.browsing.folders_width = shown.clamp(FOLDERS_WIDTH.0, FOLDERS_WIDTH.1);
            self.save_settings();
        }
        if add {
            self.folders_add();
        }
        if subfolders {
            self.toggle_subfolders();
        }
        match act {
            Some(Act::Show(folder)) => self.open_from_tree(folder),
            Some(Act::Also(folder)) => self.also_from_tree(folder),
            Some(Act::Run(index, add)) => self.run_from_tree(index, add),
            Some(Act::Toggle(folder)) => self.folders_toggle(&folder),
            Some(Act::Remove(folder)) => {
                let name = folder.to_string_lossy();
                self.settings.browsing.roots.retain(|root| *root != name);
                self.save_settings();
                // What was kept for it goes, unless the tree still covers it.
                self.tree_changed(Some(folder));
            }
            Some(Act::ReadKeywords(folder)) => self.read_keywords_from(folder),
            Some(Act::Explorer(folder)) => {
                let _ = std::process::Command::new("explorer.exe").arg(&folder).spawn();
            }
            None => (),
        }
    }
    fn folder_row(&self, ui: &mut egui::Ui, index: usize, row: &Row, act: &mut Option<Act>) {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), ROW), Sense::hover());
        // By its place: a folder added to the tree that also lies inside
        // another one added to it has two rows.
        let response = ui.interact(rect, Id::unique(("folder-row", index)), Sense::click());
        let current = self.folders.chosen.contains(&row.path);
        // A folder inside a shown one: its photos are shown with it, unless
        // it (or one around it) was left out.
        let shown = self.folder_shown(&row.path);
        let inside = !current && shown;
        let fill = if current {
            pal().accent_tint(40)
        } else if response.hovered() {
            pal().tint(18)
        } else if inside {
            pal().accent_tint(14)
        } else {
            Color32::TRANSPARENT
        };
        let painter = ui.painter();
        painter.rect_filled(rect.shrink2(egui::vec2(0., 1.)), 6., fill);
        if response.has_focus() {
            painter.rect_stroke(rect.shrink2(egui::vec2(0., 1.)), 6., Stroke::new(1.0_f32, pal().accent), egui::StrokeKind::Inside);
        }
        let left = rect.left() + 2. + row.depth as f32 * INDENT;
        let arrow = Rect::from_min_size(egui::pos2(left, rect.top()), egui::vec2(ARROW, ROW));
        // The line ends a little before the arrow (so the two do not read
        // as one arrow), or at the folder where there is none.
        // The line ends just before the folder.
        let reach = arrow.right() + 1.;
        let geometry = tree_lines::Geometry { left: rect.left() + 2., indent: INDENT, arrow: ARROW / 2. };
        tree_lines::paint(painter, rect, &geometry, &row.more, row.arrow != Arrow::None, reach, tree_lines::stroke());
        let soft = if row.arrow == Arrow::Failed { pal().disabled } else { pal().muted };
        match row.arrow {
            Arrow::Closed => icons::paint(painter, arrow.center(), icons::CHEVRON_RIGHT, 12., soft),
            Arrow::Open | Arrow::Failed => icons::paint(painter, arrow.center(), icons::CHEVRON_DOWN, 12., soft),
            Arrow::Reading => {
                painter.text(arrow.center(), egui::Align2::CENTER_CENTER, "…", FontId::proportional(12.), soft);
            }
            Arrow::None => (),
        }
        let color = if current {
            pal().accent
        } else if row.arrow == Arrow::Failed {
            pal().disabled
        } else {
            pal().text
        };
        icons::paint(painter, egui::pos2(arrow.right() + 9.5, rect.center().y), icons::FOLDER, 15., if current { pal().accent } else { soft });
        let text = arrow.right() + 21.;
        let mut job = egui::text::LayoutJob::simple_singleline(row.name.clone(), FontId::proportional(12.5), color);
        job.wrap = egui::text::TextWrapping::truncate_at_width((rect.right() - text - 6.).max(20.));
        let galley = painter.layout_job(job);
        painter.galley(egui::pos2(text, rect.center().y - galley.size().y / 2.), galley, color);

        // The arrow opens and closes the folder in the tree, as a
        // double-click anywhere on the row does; a click shows its photos.
        let on_arrow = row.arrow != Arrow::None && response.interact_pointer_pos().is_some_and(|pointer| arrow.expand2(egui::vec2(3., 0.)).contains(pointer));
        if response.double_clicked() && row.arrow != Arrow::None && !on_arrow {
            *act = Some(Act::Toggle(row.path.clone()));
        } else if response.clicked() {
            let (also, run) = ui.input(|input| (input.modifiers.command || input.modifiers.ctrl, input.modifiers.shift));
            *act = Some(if on_arrow {
                Act::Toggle(row.path.clone())
            } else if run {
                Act::Run(index, also)
            } else if also {
                Act::Also(row.path.clone())
            } else {
                Act::Show(row.path.clone())
            });
        }
        let name = row.name.clone();
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
        let hint = if row.arrow == Arrow::Failed {
            format!("{}\n{}", row.path.display(), t("folders.failed"))
        } else {
            row.path.display().to_string()
        };
        let response = response.on_hover_text(hint);
        response.context_menu(|ui| {
            ui.set_min_width(200.);
            if self.menu_item(ui, t("folders.open"), None, false) {
                *act = Some(Act::Show(row.path.clone()));
            }
            // What Ctrl+click does, for those who do not know it.
            let only = current && self.folders.chosen.len() == 1;
            let (label, able) = if shown { (t("folders.leave"), !only) } else { (t("folders.also"), !self.folders.chosen.is_empty()) };
            if self.menu_entry(ui, label, None, false, able) {
                *act = Some(Act::Also(row.path.clone()));
            }
            if self.menu_item(ui, t("menu.explorer"), None, false) {
                *act = Some(Act::Explorer(row.path.clone()));
            }
            ui.separator();
            if self.menu_item(ui, t("folders.read_keywords"), None, false) {
                *act = Some(Act::ReadKeywords(row.path.clone()));
            }
            if row.root {
                ui.separator();
                if self.menu_item(ui, t("folders.remove"), None, false) {
                    *act = Some(Act::Remove(row.path.clone()));
                }
            }
        });
    }
    /// For the screenshots: a tree of made-up folders, read from no disk.
    pub(super) fn capture_sample_folders(&mut self) {
        let root = PathBuf::from(r"D:\Photos");
        let children = |folder: &Path, names: &[(&str, bool)]| {
            names.iter().map(|(name, parent)| Child { path: folder.join(name), name: (*name).to_owned(), parent: *parent }).collect::<Vec<_>>()
        };
        let year = root.join("2026");
        self.settings.browsing.roots = vec![root.to_string_lossy().into_owned(), r"E:\Scans".into()];
        self.settings.browsing.folders = true;
        self.folders.listings.insert(root.clone(), Some(children(&root, &[("2024", true), ("2025", true), ("2026", true), ("Family", false)])));
        self.folders.listings.insert(year.clone(), Some(children(&year, &[("03 Harz", false), ("07 Rügen", false), ("11 Iceland", false)])));
        self.folders.open = HashSet::from([root, year.clone()]);
        self.folders.current = Some(year.join("11 Iceland"));
        self.folders.chosen = self.folders.current.clone().into_iter().collect();
        self.prepare_sample = Some(crate::prepare::Progress {
            state: crate::prepare::State::Preparing,
            phase: crate::prepare::Phase::Thumbnails,
            done: 1284,
            total: 3907,
            ..Default::default()
        });
    }
    #[cfg(test)]
    pub(super) fn folders_close_all(&mut self) {
        self.folders.open.clear();
    }
    #[cfg(test)]
    pub(super) fn folders_open(&self) -> Vec<String> {
        let mut open: Vec<String> = self.folders.open.iter().map(|folder| folder.to_string_lossy().into_owned()).collect();
        open.sort();
        open
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subfolders_are_listed_in_order_and_say_whether_they_have_their_own() {
        let root = std::env::temp_dir().join(format!("photo-viewer-tree-{}", std::process::id()));
        for folder in ["2024/10 Harz", "2024/2 Rügen", "2023", "empty"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        std::fs::write(root.join("a photo.jpg"), b"").unwrap();
        let children = subfolders(&root).unwrap();
        let listed: Vec<(&str, bool)> = children.iter().map(|child| (child.name.as_str(), child.parent)).collect();
        assert_eq!(listed, [("2023", false), ("2024", true), ("empty", false)]);
        assert_eq!(children[1].path, root.join("2024"));
        let inside: Vec<String> = subfolders(&root.join("2024")).unwrap().into_iter().map(|child| child.name).collect();
        assert_eq!(inside, ["2 Rügen", "10 Harz"], "numbers in order of their value");
        assert!(subfolders(&root.join("missing")).is_err());
        let _ = std::fs::remove_dir_all(root);
    }
}
