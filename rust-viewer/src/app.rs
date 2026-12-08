use crate::{
    chrome::{ChromeVisibility, IslandLayout},
    decode,
    dialogs::{Action, Dialogs},
    filters::PhotoFilter,
    lang::{self, t, tf, tn},
    library::{self, ReviewStore},
    loading::{Loader, Stage},
    metadata::metadata_sections,
    persistence::SettingsStore,
    platform,
    review_xmp::{self, FileReview, Storage},
    selection::{Click, Selection},
    shortcuts::{self, Command, EditorResult, Keymap},
    theme::{translucent, white_alpha},
    transfer,
    types::{Decoded, Metadata},
    view::{Sizing, View},
};
use eframe::egui::{
    self, Align, Color32, Context, FontId, Id, Pos2, Rect, RichText, Sense, Stroke, TextureHandle,
    TextureOptions, Vec2,
};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

const ACCENT: Color32 = Color32::from_rgb(213, 160, 121);
const MUTED: Color32 = Color32::from_rgb(143, 150, 161);
const FOLDER_POPUP: &str = "top-bar-folder-menu";
const MORE_POPUP: &str = "top-bar-more-menu";
/// The filmstrip's smallest and largest height, in points.
const FILMSTRIP_HEIGHT: (f32, f32) = (120., 300.);
/// The GPS badge on a filmstrip thumbnail: a square of this side, in points.
const GPS_BADGE_SIZE: f32 = 16.;
const PICK_COLOR: Color32 = Color32::from_rgb(146, 200, 161);
const REJECT_COLOR: Color32 = Color32::from_rgb(219, 150, 147);
type ScanResult = (u64, Result<Vec<PathBuf>, String>, Option<PathBuf>);
type MetaResult = (u64, PathBuf, Metadata);
type InformationResult = (PathBuf, Result<Metadata, String>);
type ReviewJob = (PathBuf, u8, String);
type ReviewWritten = (PathBuf, Result<Storage, String>);
type ReviewImport = (u64, Vec<(PathBuf, FileReview)>, bool);
type TransferResult = (transfer::Mode, PathBuf, transfer::Report);

/// What the folder view's main area shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FolderView {
    Photo,
    Statistics,
    Map,
}

pub struct PhotoApp {
    ctx: Context,
    settings: SettingsStore,
    reviews: ReviewStore,
    loader: Loader,
    paths: Vec<PathBuf>,
    visible: Vec<PathBuf>,
    current: Option<PathBuf>,
    token: u64,
    image: Option<Arc<Decoded>>,
    stage: Option<Stage>,
    texture: Option<TextureHandle>,
    thumbs: HashMap<PathBuf, TextureHandle>,
    thumb_order: VecDeque<PathBuf>,
    view: View,
    focused: bool,
    fullscreen: bool,
    info: bool,
    viewer_info: bool,
    metadata_search: String,
    information_request: Sender<PathBuf>,
    information_rx: Receiver<InformationResult>,
    information_cache: HashMap<PathBuf, Result<Metadata, String>>,
    information_order: VecDeque<PathBuf>,
    information_pending: Option<PathBuf>,
    distraction: bool,
    chrome: ChromeVisibility,
    chrome_rect: Option<Rect>,
    chrome_more_rect: Option<Rect>,
    chrome_menu_open: bool,
    canvas_rect: Rect,
    last_pointer: Option<Pos2>,
    pointer_at: Instant,
    current_started: Instant,
    preview_due: Option<Instant>,
    full_pending: bool,
    detail_unavailable: bool,
    scroll_to_current: bool,
    /// The wheel last turned in notches (a mouse), not pixels (a touchpad).
    wheel_in_lines: bool,
    /// The filmstrip's height while its top edge is dragged; saved on release.
    filmstrip_live: Option<f32>,
    /// Where the filmstrip is this frame (none while it is hidden).
    filmstrip_rect: Option<Rect>,
    movie_paused: bool,
    movie_frame: usize,
    movie_due: Instant,
    slideshow: bool,
    slide_due: Instant,
    filter: PhotoFilter,
    dialogs: Dialogs,
    metadata: HashMap<PathBuf, Metadata>,
    meta_token: Arc<AtomicU64>,
    meta_tx: Sender<MetaResult>,
    meta_rx: Receiver<MetaResult>,
    meta_total: usize,
    meta_done: usize,
    scan_tx: Sender<ScanResult>,
    scan_rx: Receiver<ScanResult>,
    scan_token: u64,
    ipc_rx: Receiver<Vec<PathBuf>>,
    message: String,
    message_until: Instant,
    error: String,
    help: bool,
    capture: Option<Capture>,
    first_painted: Option<f64>,
    measurement: Option<crate::measurement::Measurement>,
    keymap: Keymap,
    shortcut_editor: shortcuts::Editor,
    /// Photo files are only written in normal use, never in tests or verification.
    files_writable: bool,
    review_writer: Sender<ReviewJob>,
    review_written: Receiver<ReviewWritten>,
    review_import_token: Arc<AtomicU64>,
    review_import_tx: Sender<ReviewImport>,
    review_import_rx: Receiver<ReviewImport>,
    review_import_changed: bool,
    /// Direction of the last previous/next step, for neighbor preloading.
    last_step: isize,
    /// Height of the information panel's rating row, measured each frame.
    rating_block_height: f32,
    /// F11: the window is fullscreen but keeps its layout (`fullscreen` is F,
    /// the photo-only fullscreen).
    window_fullscreen: bool,
    /// Distinct values per field, for the filter's suggestions and editors.
    facets: crate::filters::Facets,
    facets_dirty: bool,
    facets_built: Instant,
    /// The filter bar, the filter search, and the presets menu.
    fui: filter_bar::FilterUi,
    /// The window's restored (not maximized) size and physical position, and
    /// whether it is maximized; saved on exit and restored at the next start.
    window_normal_size: Option<Vec2>,
    window_normal_position: Option<[f32; 2]>,
    window_maximized: bool,
    window_scale: f32,
    /// Lightroom's Compare view (C), while it is open.
    compare: Option<compare::Compare>,
    /// Compare's Link Focus: both sides share zoom and position.
    compare_linked: bool,
    folder_view: FolderView,
    stats: stats::StatsUi,
    map: map::MapUi,
    /// Photos selected beside the current one (Ctrl/Shift+click).
    selection: Selection,
    /// What the open filmstrip right-click menu acts on.
    menu_targets: Vec<PathBuf>,
    transfer_tx: Sender<TransferResult>,
    transfer_rx: Receiver<TransferResult>,
    /// A copy or move is running in the background; for a move, the photos
    /// it is taking away (they cannot be rated until it is done).
    transferring: Option<HashSet<PathBuf>>,
    /// The thumbnail clicked last, so a double-click needs both clicks on it.
    last_tile_click: Option<PathBuf>,
    /// Set while the window is starting; see [`Startup`].
    startup: Option<Startup>,
}

/// How many frames the window draws at its final size before it is shown.
const STARTUP_FRAMES: u8 = 3;
/// The window is shown after this long even if those frames have not come.
const STARTUP_LIMIT: Duration = Duration::from_millis(500);

/// The start of the window. It is created at its restored size and kept out of
/// sight; it is maximized if it was maximized last time, and shown once it has
/// drawn at its final size. A window created maximized is displayed empty and
/// white for a moment before the first frame.
struct Startup {
    /// Shows the window when dropped. `None` if Windows refused to cloak it.
    _cloak: Option<platform::StartupCloak>,
    maximize: bool,
    asked: bool,
    frames: u8,
    began: Option<Instant>,
}
impl Startup {
    fn new(maximize: bool) -> Self {
        Self {
            _cloak: platform::StartupCloak::begin(),
            maximize,
            asked: false,
            frames: 0,
            began: None,
        }
    }
}

impl PhotoApp {
    fn new(
        ctx: Context,
        settings: SettingsStore,
        reviews: ReviewStore,
        ipc_rx: Receiver<Vec<PathBuf>>,
        paths: Vec<PathBuf>,
        capture: Option<Capture>,
    ) -> Self {
        configure(&ctx);
        let (scan_tx, scan_rx) = mpsc::channel();
        let (meta_tx, meta_rx) = mpsc::channel();
        let (information_request, requests) = mpsc::channel::<PathBuf>();
        let (information_tx, information_rx) = mpsc::channel();
        let information_ctx = ctx.clone();
        thread::spawn(move || {
            while let Ok(mut path) = requests.recv() {
                // Rapid navigation keeps only the latest queued information request.
                while let Ok(latest) = requests.try_recv() {
                    path = latest;
                }
                let result = decode::read_metadata_full(&path);
                if information_tx.send((path, result)).is_err() {
                    break;
                }
                information_ctx.request_repaint();
            }
        });
        // Ratings are written to photos off the UI thread. Rapid changes to
        // one photo collapse into a single write of the latest value.
        let (review_writer, review_jobs) = mpsc::channel::<ReviewJob>();
        let (written_tx, review_written) = mpsc::channel();
        let writer_ctx = ctx.clone();
        let _ = thread::Builder::new()
            .name("review-writer".into())
            .spawn(move || {
                while let Ok(job) = review_jobs.recv() {
                    let mut pending = vec![job];
                    thread::sleep(Duration::from_millis(150));
                    while let Ok(job) = review_jobs.try_recv() {
                        pending.retain(|(path, _, _)| path != &job.0);
                        pending.push(job);
                    }
                    for (path, rating, flag) in pending {
                        let result = review_xmp::write_review(&path, rating, &flag)
                            .map_err(|e| e.to_string());
                        if written_tx.send((path, result)).is_err() {
                            return;
                        }
                        writer_ctx.request_repaint();
                    }
                }
            });
        let (review_import_tx, review_import_rx) = mpsc::channel();
        let (transfer_tx, transfer_rx) = mpsc::channel();
        crate::decode::RAW_DEVELOP.store(
            settings.preferences.raw_develop,
            Ordering::Relaxed,
        );
        let keymap = Keymap::new(&settings.preferences.shortcuts);
        let now = Instant::now();
        let mut app = Self {
            keymap,
            shortcut_editor: shortcuts::Editor::default(),
            files_writable: false,
            review_writer,
            review_written,
            review_import_token: Arc::new(AtomicU64::new(0)),
            review_import_tx,
            review_import_rx,
            review_import_changed: false,
            last_step: 1,
            rating_block_height: 70.,
            window_fullscreen: false,
            facets: crate::filters::Facets::default(),
            facets_dirty: true,
            facets_built: now,
            fui: filter_bar::FilterUi::default(),
            window_normal_size: None,
            window_normal_position: settings.window_position,
            window_maximized: settings.window_maximized,
            window_scale: settings.window_scale,
            compare: None,
            compare_linked: true,
            folder_view: FolderView::Photo,
            stats: stats::StatsUi::default(),
            map: map::MapUi::default(),
            selection: Selection::default(),
            menu_targets: Vec::new(),
            transfer_tx,
            transfer_rx,
            transferring: None,
            last_tile_click: None,
            startup: None,
            ctx: ctx.clone(),
            loader: Loader::new(ctx),
            settings,
            reviews,
            paths: Vec::new(),
            visible: Vec::new(),
            current: None,
            token: 0,
            image: None,
            stage: None,
            texture: None,
            thumbs: HashMap::new(),
            thumb_order: VecDeque::new(),
            view: View::default(),
            focused: false,
            fullscreen: false,
            info: true,
            viewer_info: false,
            metadata_search: String::new(),
            information_request,
            information_rx,
            information_cache: HashMap::new(),
            information_order: VecDeque::new(),
            information_pending: None,
            distraction: false,
            chrome: ChromeVisibility::default(),
            chrome_rect: None,
            chrome_more_rect: None,
            chrome_menu_open: false,
            canvas_rect: Rect::NOTHING,
            last_pointer: None,
            pointer_at: now,
            current_started: now,
            preview_due: None,
            full_pending: false,
            detail_unavailable: false,
            scroll_to_current: false,
            wheel_in_lines: false,
            filmstrip_live: None,
            filmstrip_rect: None,
            movie_paused: false,
            movie_frame: 0,
            movie_due: now,
            slideshow: false,
            slide_due: now,
            filter: PhotoFilter::default(),
            dialogs: Dialogs::default(),
            metadata: HashMap::new(),
            meta_token: Arc::new(AtomicU64::new(0)),
            meta_tx,
            meta_rx,
            meta_total: 0,
            meta_done: 0,
            scan_tx,
            scan_rx,
            scan_token: 0,
            ipc_rx,
            message: String::new(),
            message_until: now,
            error: String::new(),
            help: false,
            capture,
            first_painted: None,
            measurement: None,
        };
        if let Some(warning) = app
            .reviews
            .load_warning
            .clone()
            .or(app.settings.load_warning.clone())
        {
            app.notice(warning);
        }
        if !paths.is_empty() {
            app.open_paths(paths, true);
        }
        app
    }
    fn notice(&mut self, message: impl Into<String>) {
        self.message = message.into();
        self.message_until = Instant::now() + Duration::from_secs(4);
        self.ctx.request_repaint();
    }
    fn clear_selection(&mut self) {
        self.compare = None;
        self.loader.cancel();
        self.token += 1;
        self.current = None;
        self.image = None;
        self.texture = None;
        self.stage = None;
        self.preview_due = None;
        self.full_pending = false;
        self.detail_unavailable = false;
        self.error.clear();
    }
    fn accepts_completion(&self, result: &crate::loading::Completion) -> bool {
        result.token == self.token
            && self.current.as_ref() == Some(&result.path)
            && !self.stage.is_some_and(|stage| stage > result.stage)
    }
    fn save_settings(&mut self) {
        if let Err(e) = self.settings.save() {
            self.notice(tf("notice.preferences_failed", &[("error", &e.to_string())]));
        }
    }
    fn open_dialog(&mut self, folder: bool) {
        if folder {
            match platform::open_folder() {
                Ok(Some(p)) => {
                    self.browser();
                    self.open_paths(vec![p], false);
                }
                Ok(None) => (),
                Err(e) => self.notice(e),
            }
        } else {
            match platform::open_files() {
                Ok(p) if !p.is_empty() => self.open_paths(p, true),
                Ok(_) => (),
                Err(e) => self.notice(e),
            }
        }
    }
    fn open_paths(&mut self, paths: Vec<PathBuf>, external: bool) {
        let paths: Vec<_> = paths
            .into_iter()
            .filter(|p| p.exists())
            .map(|p| library::absolute_path(&p).unwrap_or(p))
            .collect();
        if paths.is_empty() {
            self.notice(t("notice.no_images"));
            return;
        }
        self.slideshow = false;
        self.end_compare();
        self.selection.clear();
        self.filter = PhotoFilter::default();
        self.fui.palette_open = false;
        self.fui.editing = None;
        self.fui.token = None;
        self.fui.active_preset = None;
        self.fui.held = None;
        self.fui.hints.clear();
        self.meta_token.fetch_add(1, Ordering::Relaxed);
        self.meta_total = 0;
        self.meta_done = 0;
        self.scan_token += 1;
        let first = paths[0].clone();
        let selected = if first.is_file() && library::is_image(&first) {
            Some(first.clone())
        } else {
            None
        };
        if external && selected.is_some() {
            self.focused = self.settings.preferences.external_focused;
            self.viewer_info = false;
            if self.settings.preferences.start_fullscreen {
                self.set_fullscreen(true);
            }
        }
        if let Some(p) = selected.clone() {
            self.paths = vec![p.clone()];
            self.visible = self.paths.clone();
            self.select(p);
        }
        if let Some(parent) = if first.is_dir() {
            Some(first.clone())
        } else {
            first.parent().map(Path::to_path_buf)
        } {
            self.settings.remember_folder(&parent.to_string_lossy());
        }
        let tx = self.scan_tx.clone();
        let context = self.ctx.clone();
        let token = self.scan_token;
        thread::spawn(move || {
            let result = (|| {
                let mut files = Vec::new();
                if paths.len() == 1 {
                    if first.is_dir() {
                        files =
                            library::discover_images(&first, false).map_err(|e| e.to_string())?;
                    } else {
                        files = library::discover_siblings(&first).map_err(|e| e.to_string())?;
                    }
                } else {
                    for p in paths {
                        if p.is_dir() {
                            files.extend(
                                library::discover_images(&p, false).map_err(|e| e.to_string())?,
                            );
                        } else if library::is_image(&p) {
                            files.push(p);
                        }
                    }
                }
                let mut seen = HashSet::new();
                files.retain(|p| seen.insert(p.clone()));
                Ok(files)
            })();
            let _ = tx.send((token, result, selected));
            context.request_repaint();
        });
    }
    fn neighbors(&self) -> Vec<PathBuf> {
        let Some(i) = self
            .current
            .as_ref()
            .and_then(|p| self.visible.iter().position(|x| x == p))
        else {
            return vec![];
        };
        let mut p = Vec::new();
        for delta in [1, -1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, -2, -3, -4] {
            let j = i as isize + delta;
            if j >= 0 && (j as usize) < self.visible.len() {
                p.push(self.visible[j as usize].clone());
            }
        }
        p
    }
    fn select_index(&mut self, index: usize) {
        if let Some(path) = self.visible.get(index).cloned() {
            self.select(path);
        }
    }
    fn select(&mut self, path: PathBuf) {
        // A photo outside a multiple selection becomes the only selected one.
        if !self.selection.contains(&path) {
            self.selection.clear();
        }
        if self.current.as_ref() == Some(&path) {
            return;
        }
        if let Some(held) = self.fui.held.take_if(|held| *held != path) {
            // The selection moves on: a photo kept in view after its rating
            // or flag changed now leaves the filtered list.
            let today = crate::filters::today();
            if !self.filter.matches(&self.photo(&held), &today) {
                self.visible.retain(|p| *p != held);
            }
        }
        self.current = Some(path.clone());
        self.token += 1;
        self.image = None;
        self.stage = None;
        self.texture = None;
        self.error.clear();
        self.movie_paused = false;
        self.movie_frame = 0;
        self.full_pending = false;
        self.detail_unavailable = false;
        self.first_painted = None;
        self.current_started = Instant::now();
        self.scroll_to_current = true;
        // Coalesces key repeat while flipping quickly; preloaded photos skip it.
        self.preview_due = Some(Instant::now() + Duration::from_millis(90));
        let mode = if self.focused || self.fullscreen {
            self.preferred_sizing()
        } else {
            Sizing::Fit
        };
        self.view.reset([1, 1], mode);
        if let Some((stage, data)) = self.loader.select(&path, self.token, &self.neighbors()) {
            // A preloaded screen-sized preview is final for Fit and Fill.
            if stage == Stage::Preview && self.loader.is_ready(&data) {
                self.preview_due = None;
            }
            self.display(stage, data);
        }
        self.ctx
            .send_viewport_cmd(egui::ViewportCommand::Title(format!(
                "{} · Photo viewer",
                file_name(&path)
            )));
        self.ctx.request_repaint();
    }
    fn navigate(&mut self, step: isize) {
        // While comparing, the arrow keys step the candidate; the select stays.
        if self.comparing() {
            self.step_candidate(step);
            return;
        }
        // As in Lightroom, stepping leaves a multiple selection.
        self.selection.clear();
        self.last_step = step;
        let Some(i) = self
            .current
            .as_ref()
            .and_then(|p| self.visible.iter().position(|x| x == p))
        else {
            return;
        };
        let j = i as isize + step;
        if j >= 0 && (j as usize) < self.visible.len() {
            self.select_index(j as usize);
        }
    }
    fn display(&mut self, stage: Stage, data: Arc<Decoded>) {
        if self.stage.is_some_and(|s| s > stage) {
            return;
        }
        self.view.original = data.original_size;
        self.texture = Some(self.ctx.load_texture(
            "selected-photo",
            color_image(&data.pixels, data.width, data.height),
            TextureOptions::LINEAR,
        ));
        self.stage = Some(stage);
        self.full_pending = false;
        self.movie_frame = 0;
        self.movie_due = Instant::now()
            + Duration::from_millis(data.frames.first().map_or(100, |f| f.delay_ms).max(10) as u64);
        self.image = Some(data);
        if stage != Stage::Thumbnail {
            self.boost_neighbors();
        }
    }
    /// Preload the photos the user will most likely open next, at screen size:
    /// two ahead in the browsing direction and one behind.
    fn boost_neighbors(&self) {
        // While comparing, the candidate is the photo that moves.
        let anchor = self.compare.as_ref().map(|c| &c.candidate).or(self.current.as_ref());
        let Some(index) = anchor.and_then(|p| self.visible.iter().position(|x| x == p)) else {
            return;
        };
        let steps: [isize; 3] = if self.last_step >= 0 { [1, -1, 2] } else { [-1, 1, -2] };
        let paths: Vec<PathBuf> = steps
            .iter()
            .filter_map(|step| {
                let j = index as isize + step;
                (j >= 0).then(|| self.visible.get(j as usize)).flatten().cloned()
            })
            .collect();
        self.loader.boost(&paths);
    }
    fn ensure_thumb(&mut self, path: &Path) -> Option<egui::TextureId> {
        if let Some(t) = self.thumbs.get(path) {
            return Some(t.id());
        }
        if let Some(data) = self.loader.thumbnail(path) {
            self.store_thumb(path.to_path_buf(), &data);
            return self.thumbs.get(path).map(TextureHandle::id);
        }
        self.loader.request_thumbnail(path);
        None
    }
    fn store_thumb(&mut self, path: PathBuf, data: &Decoded) {
        let rgba = color_image(&data.pixels, data.width, data.height);
        if let Some(t) = self.thumbs.get_mut(&path) {
            t.set(rgba, TextureOptions::LINEAR);
        } else {
            self.thumbs.insert(
                path.clone(),
                self.ctx.load_texture(
                    format!("thumb-{}", path.display()),
                    rgba,
                    TextureOptions::LINEAR,
                ),
            );
        }
        self.thumb_order.retain(|p| p != &path);
        self.thumb_order.push_back(path);
        while self.thumb_order.len() > 192 {
            if let Some(old) = self.thumb_order.pop_front() {
                self.thumbs.remove(&old);
            }
        }
    }
    fn poll(&mut self) {
        while let Ok((path, metadata)) = self.information_rx.try_recv() {
            if self.information_pending.as_ref() == Some(&path) {
                self.information_pending = None;
            }
            self.information_order.retain(|p| p != &path);
            self.information_order.push_back(path.clone());
            self.information_cache.insert(path, metadata);
            while self.information_order.len() > 32 {
                if let Some(old) = self.information_order.pop_front() {
                    self.information_cache.remove(&old);
                }
            }
        }
        while let Ok((path, result)) = self.review_written.try_recv() {
            match result {
                // The panel re-reads the file so its XMP section shows the new values.
                Ok(Storage::Embedded | Storage::Sidecar) => {
                    self.information_cache.remove(&path);
                }
                Ok(Storage::LibraryOnly) => {}
                Err(error) => self.notice(tf(
                    "notice.rating_not_in_file",
                    &[("file", &file_name(&path)), ("error", &error)],
                )),
            }
        }
        while let Ok((token, found, done)) = self.review_import_rx.try_recv() {
            if token != self.review_import_token.load(Ordering::Relaxed) {
                continue;
            }
            for (path, review) in found {
                self.review_import_changed |=
                    self.reviews
                        .merge_from_file(&path, review.rating, review.flag);
            }
            if done && std::mem::take(&mut self.review_import_changed) {
                if let Err(error) = self.reviews.persist() {
                    self.notice(tf("notice.import_failed", &[("error", &error.to_string())]));
                }
                if self.filter.active() {
                    self.apply_filter(None);
                }
            }
        }
        while let Ok(paths) = self.ipc_rx.try_recv() {
            if !paths.is_empty() {
                self.open_paths(paths, true);
            }
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        while let Ok((token, result, preferred)) = self.scan_rx.try_recv() {
            if token != self.scan_token {
                continue;
            }
            match result {
                Ok(paths) if !paths.is_empty() => {
                    self.paths = paths;
                    // Keep the metadata index to this folder's photos.
                    let current: HashSet<&PathBuf> = self.paths.iter().collect();
                    self.metadata.retain(|path, _| current.contains(path));
                    self.facets_dirty = true;
                    self.apply_filter(preferred);
                    self.import_file_reviews();
                    if self.fui.palette_open || self.fui.editing.is_some() || self.settings.preferences.gps_markers {
                        self.ensure_index();
                    }
                }
                Ok(_) => {
                    self.clear_selection();
                    self.paths.clear();
                    self.visible.clear();
                    self.notice(t("notice.no_supported"));
                }
                Err(e) => self.notice(tf("notice.folder_failed", &[("error", &e)])),
            }
        }
        while let Ok(result) = self.loader.receiver.try_recv() {
            if let Ok(data) = &result.result {
                if result.stage == Stage::Thumbnail {
                    self.store_thumb(result.path.clone(), data);
                }
            }
            let Some(result) = self.candidate_completion(result) else {
                continue;
            };
            if !self.accepts_completion(&result) {
                continue;
            }
            match result.result {
                Ok(data) => self.display(result.stage, data),
                Err(e) => {
                    if result.stage != Stage::Thumbnail {
                        self.full_pending = false;
                        if result.stage == Stage::Full {
                            self.detail_unavailable = true;
                        }
                        if self.image.is_none() {
                            self.error = e
                        } else {
                            self.notice(tf("notice.detail_failed", &[("error", &e)]));
                        }
                    }
                }
            }
        }
        let mut changed = false;
        while let Ok((generation, path, data)) = self.meta_rx.try_recv() {
            self.metadata.insert(path, data);
            self.facets_dirty = true;
            if generation == self.meta_token.load(Ordering::Relaxed) {
                self.meta_done += 1;
                changed = true;
            }
        }
        if changed && self.filter.needs_metadata() {
            self.apply_filter(None);
        }
        if self.preview_due.is_some_and(|t| Instant::now() >= t) {
            self.preview_due = None;
            if self.stage != Some(Stage::Full) {
                if let Some(p) = &self.current {
                    self.loader.request_preview(p, self.token);
                }
            }
        }
        if let Some(data) = self.image.clone() {
            if self.stage != Some(Stage::Thumbnail)
                && data.preview
                && !self.full_pending
                && !self.detail_unavailable
                && self.view.zoom * data.original_size[0] as f32 * self.ctx.pixels_per_point()
                    > data.width as f32 * 1.15
            {
                if let Some(p) = &self.current {
                    self.full_pending = true;
                    self.loader.request_full(p, self.token);
                }
            }
            if !self.movie_paused && data.frames.len() > 1 && Instant::now() >= self.movie_due {
                self.movie_frame = (self.movie_frame + 1) % data.frames.len();
                let frame = &data.frames[self.movie_frame];
                if let Some(texture) = self.texture.as_mut() {
                    texture.set(
                        color_image(&frame.pixels, frame.width, frame.height),
                        TextureOptions::LINEAR,
                    );
                }
                self.movie_due =
                    Instant::now() + Duration::from_millis(frame.delay_ms.max(10) as u64);
            }
        }
        while let Ok((mode, destination, report)) = self.transfer_rx.try_recv() {
            self.transferring = None;
            self.transfer_done(mode, &destination, report);
        }
        self.compare_poll();
        if self.slideshow && Instant::now() >= self.slide_due && self.image.is_some() {
            if let Some(i) = self
                .current
                .as_ref()
                .and_then(|p| self.visible.iter().position(|x| x == p))
            {
                self.selection.clear();
                self.select_index((i + 1) % self.visible.len());
            }
            self.slide_due = Instant::now()
                + Duration::from_secs(self.settings.preferences.slideshow_seconds as u64);
        }
    }
    fn apply_filter(&mut self, preferred: Option<PathBuf>) {
        let target = self.current.clone().or(preferred);
        let today = crate::filters::today();
        // A photo kept in view after its rating or flag changed stays until
        // the selection moves on, unless it matches again.
        if !self.filter.active()
            || self
                .fui
                .held
                .as_ref()
                .is_some_and(|held| self.filter.matches(&self.photo(held), &today))
        {
            self.fui.held = None;
        }
        let visible: Vec<PathBuf> = self
            .paths
            .iter()
            .filter(|p| self.fui.held.as_ref() == Some(*p) || self.filter.matches(&self.photo(p), &today))
            .cloned()
            .collect();
        self.visible = visible;
        self.selection.retain(&self.visible);
        if !self.visible.is_empty() {
            let path = target
                .clone()
                .filter(|p| self.visible.contains(p))
                .unwrap_or_else(|| self.nearest_visible(target.as_ref()));
            self.select(path);
            // Folder discovery can finish after the selected image has already
            // opened. Warm neighbors even when select() correctly keeps it.
            self.loader.prefetch(&self.neighbors());
        } else {
            self.loader.cancel();
            self.token += 1;
            self.preview_due = None;
            self.current = None;
            self.image = None;
            self.texture = None;
            self.stage = None;
            self.error = if self.meta_done < self.meta_total {
                t("filter.empty.reading")
            } else {
                t("filter.empty.title")
            }
            .into();
        }
        self.refresh_hints();
        self.scroll_to_current = true;
    }
    /// The shown photo that follows `from` in the folder, or at the end of
    /// the folder the one before it: where the selection goes when its photo
    /// is filtered out.
    fn nearest_visible(&self, from: Option<&PathBuf>) -> PathBuf {
        let shown: HashSet<&PathBuf> = self.visible.iter().collect();
        from.and_then(|path| self.paths.iter().position(|p| p == path))
            .and_then(|at| {
                self.paths[at..]
                    .iter()
                    .find(|p| shown.contains(p))
                    .or_else(|| self.paths[..at].iter().rev().find(|p| shown.contains(p)))
            })
            .unwrap_or(&self.visible[0])
            .clone()
    }
    /// Apply a finished filter (presets, menus): values are trimmed and
    /// unfinished rules dropped.
    fn set_filter(&mut self, filter: PhotoFilter) {
        self.set_filter_live(filter.normalized());
    }
    /// Apply a filter while it is being edited, exactly as typed.
    fn set_filter_live(&mut self, filter: PhotoFilter) {
        self.filter = filter;
        self.fui.held = None;
        if !self.filter.has_rules() {
            self.fui.active_preset = None;
        }
        if self.filter.needs_metadata() {
            self.ensure_index();
        }
        self.apply_filter(None);
    }
    /// After a rating or flag change: suggestions are recounted, and a photo
    /// that no longer matches the filter stays in view until the selection
    /// moves on, so a slip of the finger can be corrected.
    fn review_changed(&mut self, path: &Path) {
        self.facets_dirty = true;
        if !self.filter.active() {
            return;
        }
        let today = crate::filters::today();
        if self.filter.matches(&self.photo(path), &today) {
            if self.fui.held.as_deref() == Some(path) {
                self.fui.held = None;
            }
        } else if self.visible.iter().any(|p| p == path) {
            self.fui.held = Some(path.to_path_buf());
        }
    }
    /// Read the metadata of every photo in the folder in the background, once,
    /// for metadata rules and the Filter panel's suggestions. Photos appear in
    /// filtered results as they are read.
    fn ensure_index(&mut self) {
        if self.meta_done < self.meta_total {
            return;
        }
        let missing: Vec<_> = self
            .paths
            .iter()
            .filter(|p| !self.metadata.contains_key(*p))
            .cloned()
            .collect();
        if missing.is_empty() {
            return;
        }
        let generation = self.meta_token.fetch_add(1, Ordering::Relaxed) + 1;
        self.meta_done = 0;
        self.meta_total = missing.len();
        let epoch = self.meta_token.clone();
        let tx = self.meta_tx.clone();
        let ctx = self.ctx.clone();
        let _ = thread::Builder::new()
            .name("metadata-index".into())
            .spawn(move || {
                for path in missing {
                    if epoch.load(Ordering::Relaxed) != generation {
                        break;
                    }
                    let data = decode::read_metadata_full(&path).unwrap_or_default();
                    if tx.send((generation, path, data)).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            });
    }
    /// A running move is taking `path` away: a rating written now would land
    /// at its old place.
    fn moving(&mut self, path: &Path) -> bool {
        let moving = self.transferring.as_ref().is_some_and(|photos| photos.contains(path));
        if moving {
            self.notice(t("transfer.busy"));
        }
        moving
    }
    fn set_rating(&mut self, rating: u8) {
        if let Some(p) = self.review_target().filter(|p| !self.moving(p)) {
            let before = self.reviews.rating(&p);
            match self.reviews.set_rating(&p, rating) {
                Ok(()) => {
                    if before != rating {
                        self.write_review_to_file(&p);
                    }
                    self.review_changed(&p);
                }
                Err(e) => self.notice(tf("notice.rating_failed", &[("error", &e.to_string())])),
            }
        }
    }
    fn set_flag(&mut self, flag: &str) {
        if let Some(p) = self.review_target().filter(|p| !self.moving(p)) {
            let before = self.reviews.flag(&p).to_owned();
            match self.reviews.set_flag(&p, flag) {
                Ok(()) => {
                    if before != flag {
                        self.write_review_to_file(&p);
                    }
                    self.review_changed(&p);
                }
                Err(e) => self.notice(tf("notice.flag_failed", &[("error", &e.to_string())])),
            }
        }
    }
    fn adjust_rating(&mut self, step: i8) {
        if let Some(p) = self.review_target() {
            let rating = (self.reviews.rating(&p) as i8 + step).clamp(0, 5) as u8;
            self.set_rating(rating);
        }
    }
    /// Lightroom's flag order: reject → none → pick.
    fn adjust_flag(&mut self, step: i8) {
        if let Some(p) = self.review_target() {
            let level = match self.reviews.flag(&p) {
                "reject" => -1,
                "pick" => 1,
                _ => 0,
            };
            let flag = match (level + step).clamp(-1, 1) {
                -1 => "reject",
                1 => "pick",
                _ => "none",
            };
            self.set_flag(flag);
        }
    }
    /// Apply a review change, then continue with the photo that followed the
    /// current one. A photo the filter now hides leaves the list as the
    /// selection moves on.
    fn review_and_next(&mut self, change: impl FnOnce(&mut Self)) {
        // While comparing with the candidate active, the candidate moves on.
        if self.compare_active() == compare::Side::Candidate {
            change(self);
            self.step_candidate(1);
            return;
        }
        let next = self
            .current
            .as_ref()
            .and_then(|p| self.visible.iter().position(|x| x == p))
            .and_then(|i| self.visible.get(i + 1))
            .cloned();
        self.selection.clear();
        change(self);
        if let Some(next) = next {
            self.select(next);
        }
    }
    fn write_review_to_file(&mut self, path: &Path) {
        if !self.files_writable
            || !self.settings.preferences.write_xmp
            || review_xmp::storage(path) == Storage::LibraryOnly
        {
            return;
        }
        let _ = self.review_writer.send((
            path.to_path_buf(),
            self.reviews.rating(path),
            self.reviews.flag(path).to_owned(),
        ));
    }
    /// Read ratings and flags already stored in the photos (for example by
    /// Lightroom) so stars, filters, and the filmstrip reflect them.
    fn import_file_reviews(&mut self) {
        let token = self.review_import_token.fetch_add(1, Ordering::Relaxed) + 1;
        if !self.files_writable || !self.settings.preferences.write_xmp {
            return;
        }
        let paths: Vec<_> = self
            .paths
            .iter()
            .filter(|p| review_xmp::storage(p) != Storage::LibraryOnly)
            .cloned()
            .collect();
        if paths.is_empty() {
            return;
        }
        let epoch = self.review_import_token.clone();
        let tx = self.review_import_tx.clone();
        let ctx = self.ctx.clone();
        let _ = thread::Builder::new()
            .name("review-import".into())
            .spawn(move || {
                let chunks: Vec<_> = paths.chunks(48).collect();
                let last = chunks.len().saturating_sub(1);
                for (index, chunk) in chunks.into_iter().enumerate() {
                    if epoch.load(Ordering::Relaxed) != token {
                        return;
                    }
                    let found = chunk
                        .iter()
                        .filter_map(|p| {
                            review_xmp::read_review(p)
                                .ok()
                                .filter(|r| !r.is_empty())
                                .map(|r| (p.clone(), r))
                        })
                        .collect();
                    if tx.send((token, found, index == last)).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            });
    }
    fn export(&mut self) {
        if self.paths.is_empty() {
            return;
        }
        match platform::save_csv_path() {
            Ok(Some(path)) => match self.reviews.export_csv(&self.paths, &path) {
                Ok(()) => self.notice(t("notice.exported")),
                Err(e) => self.notice(e.to_string()),
            },
            Ok(None) => (),
            Err(e) => self.notice(e),
        }
    }
    /// Show or hide the GPS badge on the filmstrip's thumbnails. The photos'
    /// positions are read in the background the first time.
    fn toggle_gps_markers(&mut self) {
        let show = !self.settings.preferences.gps_markers;
        self.settings.preferences.gps_markers = show;
        self.save_settings();
        if show {
            self.ensure_index();
        }
    }
    /// The photos Copy to folder and Move to folder act on: the selection in
    /// the folder view, the photo shown in the photo view or while comparing.
    fn transfer_targets(&self) -> Vec<PathBuf> {
        if self.comparing() || self.focused || self.fullscreen || self.distraction {
            self.review_target().into_iter().collect()
        } else {
            self.selection.selected(&self.visible, self.current.as_ref())
        }
    }
    /// Ask where to, then copy or move `photos` there in the background.
    fn transfer(&mut self, mode: transfer::Mode, photos: Vec<PathBuf>) {
        if photos.is_empty() {
            return;
        }
        if self.transferring.is_some() {
            self.notice(t("transfer.busy"));
            return;
        }
        let count = tn("filter.photos", photos.len());
        let (title, button, working) = match mode {
            transfer::Mode::Copy => ("transfer.copy_title", "transfer.copy_button", "transfer.copying"),
            transfer::Mode::Move => ("transfer.move_title", "transfer.move_button", "transfer.moving"),
        };
        let destination = match platform::destination_folder(&tf(title, &[("photos", &count)]), t(button)) {
            Ok(Some(folder)) => library::absolute_path(&folder).unwrap_or(folder),
            Ok(None) => return,
            Err(e) => {
                self.notice(e);
                return;
            }
        };
        self.transferring = Some(match mode {
            transfer::Mode::Move => photos.iter().cloned().collect(),
            transfer::Mode::Copy => HashSet::new(),
        });
        self.notice(tf(working, &[("photos", &count)]));
        let tx = self.transfer_tx.clone();
        let ctx = self.ctx.clone();
        let _ = thread::Builder::new()
            .name("photo-transfer".into())
            .spawn(move || {
                let report = transfer::run(mode, &photos, &destination);
                let _ = tx.send((mode, destination, report));
                ctx.request_repaint();
            });
    }
    /// A copy or move finished: ratings follow the photos, moved photos leave
    /// the folder view, and a notice says what happened.
    fn transfer_done(&mut self, mode: transfer::Mode, destination: &Path, report: transfer::Report) {
        let moving = mode == transfer::Mode::Move;
        let mut carried = false;
        for (from, to) in &report.done {
            carried |= self.reviews.carry(from, to, moving);
        }
        if carried {
            if let Err(error) = self.reviews.persist() {
                self.notice(tf("notice.rating_failed", &[("error", &error.to_string())]));
            }
        }
        if moving && !report.done.is_empty() {
            let gone: HashSet<PathBuf> = report.done.iter().map(|(from, _)| from.clone()).collect();
            // Where the selection goes when its photo left: the next photo
            // that stayed, else the one before it.
            let next = self.current.as_ref().filter(|c| gone.contains(*c)).and_then(|current| {
                let at = self.visible.iter().position(|p| p == current)?;
                self.visible[at..]
                    .iter()
                    .chain(self.visible[..at].iter().rev())
                    .find(|p| !gone.contains(*p))
                    .cloned()
            });
            let candidate_gone = self.compare.as_ref().is_some_and(|c| gone.contains(&c.candidate));
            if candidate_gone || self.current.as_ref().is_some_and(|c| gone.contains(c)) {
                self.end_compare();
            }
            if self.current.as_ref().is_some_and(|c| gone.contains(c)) {
                self.clear_selection();
            }
            self.paths.retain(|p| !gone.contains(p));
            self.visible.retain(|p| !gone.contains(p));
            self.metadata.retain(|p, _| !gone.contains(p));
            self.thumbs.retain(|p, _| !gone.contains(p));
            self.thumb_order.retain(|p| !gone.contains(p));
            self.information_cache.retain(|p, _| !gone.contains(p));
            self.information_order.retain(|p| !gone.contains(p));
            if self.fui.held.as_ref().is_some_and(|p| gone.contains(p)) {
                self.fui.held = None;
            }
            self.facets_dirty = true;
            if self.paths.is_empty() {
                self.clear_selection();
                self.visible.clear();
            } else {
                self.apply_filter(next);
            }
        }
        let folder = destination
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| destination.to_string_lossy().into_owned());
        let mut lines = Vec::new();
        if !report.done.is_empty() {
            let key = if moving { "transfer.moved" } else { "transfer.copied" };
            lines.push(tf(key, &[("photos", &tn("filter.photos", report.done.len())), ("folder", &folder)]));
        }
        if !report.skipped.is_empty() {
            lines.push(tf("transfer.skipped", &[("photos", &tn("filter.photos", report.skipped.len()))]));
        }
        if let Some((path, error)) = report.failed.first() {
            let (one, many) = if moving {
                ("transfer.move_failed", "transfer.move_failed_many")
            } else {
                ("transfer.copy_failed", "transfer.copy_failed_many")
            };
            let arguments = [("file", file_name(path)), ("error", error.clone()), ("photos", tn("filter.photos", report.failed.len()))];
            let arguments: Vec<(&str, &str)> = arguments.iter().map(|(k, v)| (*k, v.as_str())).collect();
            lines.push(tf(if report.failed.len() == 1 { one } else { many }, &arguments));
        }
        self.notice(lines.join("\n"));
    }
    fn preferred_sizing(&self) -> Sizing {
        if self.settings.preferences.photo_sizing == "fill" {
            Sizing::Fill
        } else {
            Sizing::Fit
        }
    }
    fn sizing(&mut self, mode: Sizing) {
        let view = self.active_view_mut();
        view.sizing = mode;
        view.pan = Vec2::ZERO;
        if self.focused || self.fullscreen {
            self.settings.preferences.photo_sizing =
                if mode == Sizing::Fill { "fill" } else { "fit" }.into();
            self.save_settings();
        }
    }
    fn focus(&mut self) {
        // From the compare view, the photo view shows the active side's photo.
        self.end_compare_on_active();
        self.folder_view = FolderView::Photo;
        self.focused = true;
        self.viewer_info = false;
        self.view.sizing = self.preferred_sizing();
        self.view.pan = Vec2::ZERO;
    }
    fn browser(&mut self) {
        self.end_compare();
        self.folder_view = FolderView::Photo;
        if self.fullscreen {
            self.set_fullscreen(false)
        }
        self.focused = false;
        self.distraction = false;
        self.view.sizing = Sizing::Fit;
        self.view.pan = Vec2::ZERO;
        self.scroll_to_current = true;
    }
    /// Statistics or the map in the folder view, in place of the photo.
    fn show_folder_view(&mut self, view: FolderView) {
        self.end_compare();
        if self.fullscreen {
            self.set_fullscreen(false);
        }
        self.focused = false;
        self.slideshow = false;
        self.distraction = false;
        self.folder_view = view;
        if view != FolderView::Photo {
            self.ensure_index();
        }
    }
    fn toggle_folder_view(&mut self, view: FolderView) {
        if self.folder_view == view {
            self.folder_view = FolderView::Photo;
            self.scroll_to_current = true;
        } else {
            self.show_folder_view(view);
        }
    }
    /// Photo fullscreen (F): only the photo, whichever view was showing.
    fn set_fullscreen(&mut self, value: bool) {
        self.fullscreen = value;
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(
            value || self.window_fullscreen,
        ));
        self.view.sizing = if value || self.focused {
            self.preferred_sizing()
        } else {
            Sizing::Fit
        };
        self.view.pan = Vec2::ZERO;
    }
    /// Window fullscreen (F11, as in browsers and Explorer): the window covers
    /// the screen without its title bar and keeps the current layout.
    fn set_window_fullscreen(&mut self, value: bool) {
        self.window_fullscreen = value;
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(
            value || self.fullscreen,
        ));
    }
    fn toggle_info(&mut self) {
        if self.focused || self.fullscreen {
            self.viewer_info = !self.viewer_info
        } else {
            self.info = !self.info
        }
    }
    fn toggle_ribbon(&mut self) {
        self.settings.preferences.show_ribbon = !self.settings.preferences.show_ribbon;
        self.save_settings();
    }
    fn toggle_play(&mut self) {
        self.end_compare();
        if self.image.as_ref().is_some_and(|d| d.frames.len() > 1) {
            self.movie_paused = !self.movie_paused
        } else {
            self.slideshow = !self.slideshow;
            self.slide_due = Instant::now()
                + Duration::from_secs(self.settings.preferences.slideshow_seconds as u64);
        }
    }
    fn keyboard(&mut self) {
        if self.help {
            if self
                .ctx
                .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
            {
                self.help = false;
            }
            return;
        }
        if self.fui.palette_open {
            // The filter search has the keyboard; its own shortcut closes it.
            let again = self.ctx.input(|input| {
                input.events.iter().any(|event| {
                    matches!(
                        event,
                        egui::Event::Key { key, physical_key, pressed: true, repeat: false, modifiers }
                            if self.keymap.find(*key, *physical_key, *modifiers) == Some(Command::Filters)
                    )
                })
            });
            if again && !self.dialogs.busy() {
                self.close_palette();
            }
            return;
        }
        if self.dialogs.busy()
            || self.shortcut_editor.is_open()
            || self.chrome_menu_open
            || self.ctx.egui_wants_keyboard_input()
            // An open toolbar popup keeps Esc and arrow keys; so do a rule's
            // editor and the presets menu. The filter bar itself never does.
            || egui::Popup::is_any_open(&self.ctx)
            || self.fui.editing.is_some()
            || self.fui.presets_open
            || self.fui.import.is_some()
            || self.stats_editor_open()
        {
            return;
        }
        let ctx = self.ctx.clone();
        let keymap = &self.keymap;
        let commands: Vec<Command> = ctx.input_mut(|input| {
            let mut found = Vec::new();
            input.events.retain(|event| {
                let egui::Event::Key {
                    key,
                    physical_key,
                    pressed: true,
                    repeat,
                    modifiers,
                } = event
                else {
                    return true;
                };
                let Some(command) = keymap.find(*key, *physical_key, *modifiers) else {
                    return true;
                };
                // Holding a key repeats navigation and zoom, never toggles or edits.
                let repeatable = matches!(
                    command,
                    Command::NextPhoto | Command::PreviousPhoto | Command::ZoomIn | Command::ZoomOut
                );
                if !*repeat || repeatable {
                    found.push(command);
                }
                false
            });
            found
        });
        for command in commands {
            self.run_command(command);
        }
    }
    fn run_command(&mut self, command: Command) {
        match command {
            Command::NextPhoto => self.navigate(1),
            Command::PreviousPhoto => self.navigate(-1),
            Command::FirstPhoto if self.comparing() => self.candidate_at_end(false),
            Command::LastPhoto if self.comparing() => self.candidate_at_end(true),
            Command::FirstPhoto => {
                self.selection.clear();
                self.select_index(0)
            }
            Command::LastPhoto => {
                self.selection.clear();
                if !self.visible.is_empty() {
                    self.select_index(self.visible.len() - 1)
                }
            }
            Command::Loupe => {
                if self.current.is_some() && !self.focused {
                    self.focus()
                }
            }
            Command::Grid => self.browser(),
            Command::Compare => self.toggle_compare(),
            Command::CompareSwap => self.swap_compare(),
            Command::CompareMakeSelect => self.make_select(),
            Command::Statistics => self.toggle_folder_view(FolderView::Statistics),
            Command::Map => self.toggle_folder_view(FolderView::Map),
            Command::GpsMarkers => self.toggle_gps_markers(),
            Command::SelectAll => {
                if !self.comparing() {
                    self.selection.select_all(&self.visible);
                }
            }
            Command::SelectNone => self.selection.clear(),
            Command::CopyToFolder => self.transfer(transfer::Mode::Copy, self.transfer_targets()),
            Command::MoveToFolder => self.transfer(transfer::Mode::Move, self.transfer_targets()),
            Command::Fullscreen => self.set_fullscreen(!self.fullscreen),
            Command::WindowFullscreen => self.set_window_fullscreen(!self.window_fullscreen),
            // Esc steps back one level: photo fullscreen, photo view, then
            // window fullscreen, then hidden panels.
            Command::Exit => {
                self.slideshow = false;
                if self.fullscreen {
                    self.set_fullscreen(false)
                } else if self.folder_view != FolderView::Photo {
                    self.folder_view = FolderView::Photo
                } else if self.comparing() {
                    self.end_compare()
                } else if self.focused {
                    self.browser()
                } else if self.window_fullscreen {
                    self.set_window_fullscreen(false)
                } else {
                    self.distraction = false
                }
            }
            Command::ToggleZoom => self.toggle_zoom(),
            Command::ZoomIn => self.zoom_by(1.25),
            Command::ZoomOut => self.zoom_by(1. / 1.25),
            Command::Fit => self.sizing(Sizing::Fit),
            Command::Fill => self.sizing(Sizing::Fill),
            Command::ActualPixels => self.actual_pixels(),
            Command::RotateRight => self.rotate(1),
            Command::RotateLeft => self.rotate(3),
            Command::Info => self.toggle_info(),
            Command::TogglePanels => {
                if self.focused || self.fullscreen {
                    self.toggle_ribbon()
                } else {
                    self.distraction = !self.distraction
                }
            }
            Command::PinToolbar => self.toggle_ribbon(),
            Command::Play => self.toggle_play(),
            Command::Rate(rating) => self.set_rating(rating),
            Command::RateAndNext(rating) => self.review_and_next(|app| app.set_rating(rating)),
            Command::RateUp => self.adjust_rating(1),
            Command::RateDown => self.adjust_rating(-1),
            Command::Pick => self.set_flag("pick"),
            Command::Reject => self.set_flag("reject"),
            Command::Unflag => self.set_flag("none"),
            Command::TogglePick => {
                let picked = self
                    .review_target()
                    .is_some_and(|p| self.reviews.flag(&p) == "pick");
                self.set_flag(if picked { "none" } else { "pick" })
            }
            Command::PickAndNext => self.review_and_next(|app| app.set_flag("pick")),
            Command::RejectAndNext => self.review_and_next(|app| app.set_flag("reject")),
            Command::UnflagAndNext => self.review_and_next(|app| app.set_flag("none")),
            Command::FlagUp => self.adjust_flag(1),
            Command::FlagDown => self.adjust_flag(-1),
            Command::OpenImages => self.open_dialog(false),
            Command::OpenFolder => self.open_dialog(true),
            Command::Filters => self.open_palette(),
            Command::FilterBar => {
                // From the photo view: show the folder with its filter bar.
                let show = self.focused || self.fullscreen || !self.settings.preferences.show_filter_bar;
                if self.focused || self.fullscreen {
                    self.browser();
                }
                self.distraction = false;
                self.settings.preferences.show_filter_bar = show;
                self.save_settings();
            }
            Command::FilterToggle => self.toggle_filter(),
            Command::Export => self.export(),
            Command::Preferences => self.dialogs.open_preferences(&self.settings.preferences),
            Command::Help => self.help = true,
        }
    }
    fn zoom_by(&mut self, factor: f32) {
        let view = self.active_view_mut();
        view.sizing = Sizing::Manual;
        view.zoom *= factor;
    }
    fn actual_pixels(&mut self) {
        let zoom = 1. / self.ctx.pixels_per_point();
        let view = self.active_view_mut();
        view.sizing = Sizing::Manual;
        view.zoom = zoom;
        view.pan = Vec2::ZERO;
    }
    /// Lightroom's Z / Space: actual pixels, then back to the usual sizing.
    fn toggle_zoom(&mut self) {
        let area = self.active_area();
        self.toggle_zoom_at(area, area.center());
    }
    /// Zoomed (by wheel, keys, or 100%) → back to the usual Fit/Fill sizing;
    /// otherwise → actual pixels, keeping the point under `anchor` in place.
    fn toggle_zoom_at(&mut self, area: Rect, anchor: Pos2) {
        let usual = if (self.focused || self.fullscreen) && !self.comparing() {
            self.preferred_sizing()
        } else {
            Sizing::Fit
        };
        let actual = 1. / self.ctx.pixels_per_point();
        let view = self.active_view_mut();
        if view.sizing == Sizing::Manual {
            view.sizing = usual;
            view.pan = Vec2::ZERO;
        } else if area.is_positive() {
            view.set_zoom(actual, area, anchor);
        } else {
            self.actual_pixels();
        }
    }
    fn rotate(&mut self, quarter_turns: u8) {
        let view = self.active_view_mut();
        view.quarter_turns = (view.quarter_turns + quarter_turns) % 4;
        view.pan = Vec2::ZERO;
    }
    /// "Label · Shortcut" for tooltips, using the current key bindings.
    fn hint(&self, label: &str, command: Command) -> String {
        self.keymap.hint(label, command)
    }
    fn position(&self) -> (usize, usize) {
        (
            self.current
                .as_ref()
                .and_then(|p| self.visible.iter().position(|x| x == p))
                .map_or(0, |i| i + 1),
            self.visible.len(),
        )
    }
    /// The position the previous/next buttons step from: the candidate's
    /// while comparing, else the selection's.
    fn stepping_position(&self) -> (usize, usize) {
        let Some(compare) = &self.compare else {
            return self.position();
        };
        let others: Vec<&PathBuf> = self.visible.iter().filter(|p| Some(*p) != self.current.as_ref()).collect();
        (
            others.iter().position(|p| **p == compare.candidate).map_or(0, |i| i + 1),
            others.len(),
        )
    }
    /// "12 / 37" between the previous and next buttons. While a filter hides
    /// photos the count is tinted and marked, and says what the filter is.
    fn position_label(&self, ui: &mut egui::Ui, index: usize, count: usize) {
        let filtered = self.filter.active();
        let response = ui.add_sized(
            [58., 28.],
            egui::Label::new(
                RichText::new(format!("{index} / {count}"))
                    .size(11.)
                    .color(if filtered { ACCENT } else { MUTED }),
            ),
        );
        if filtered {
            ui.painter().circle_filled(
                egui::pos2(response.rect.right() - 2., response.rect.top() + 7.),
                2.5,
                ACCENT,
            );
            response.on_hover_text(format!("{}\n{}", self.count_text(), self.filter.summary()));
        }
    }
    fn photo_island(&mut self, ctx: &Context) {
        let area = self.canvas_rect;
        let layout = IslandLayout::for_width(area.width());
        let now = ctx.input(|i| i.time);
        let pointer = ctx.input(|i| i.pointer.hover_pos());
        let at_top = pointer.is_some_and(|p| area.contains(p) && p.y <= area.top() + 16.);
        let hovered =
            pointer.is_some_and(|p| self.chrome_rect.is_some_and(|r| r.expand(8.).contains(p)));
        let dragging = ctx.input(|i| i.pointer.any_down()) && hovered;
        let popup_open = self.chrome_menu_open || egui::Popup::is_any_open(ctx);
        if !self.chrome.show(
            self.settings.preferences.show_ribbon,
            now,
            at_top,
            hovered || dragging,
            popup_open,
            self.dialogs.busy(),
        ) {
            self.chrome_rect = None;
            self.chrome_more_rect = None;
            return;
        }
        let response = egui::Area::new(Id::unique("photo-island"))
            .pivot(egui::Align2::CENTER_TOP)
            .fixed_pos(egui::pos2(area.center().x, area.top() + 10.))
            .constrain_to(area.shrink(8.))
            .movable(false)
            .fade_in(false)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                ui.set_max_width(layout.width);
                egui::Frame::new()
                    .fill(translucent(24, 26, 30, 244))
                    .stroke(Stroke::new(1.0_f32, white_alpha(30)))
                    .corner_radius(22)
                    .inner_margin(egui::Margin::symmetric(9, 7))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 3],
                        blur: 14,
                        spread: 1,
                        color: Color32::from_black_alpha(100),
                    })
                    .show(ui, |ui| self.island_contents(ui, &layout));
            });
        self.chrome_rect = Some(response.response.rect);
        // The menu uses egui's MenuRootManager rather than Memory.popup. Keep
        // its parent alive until the menu itself closes, wherever the pointer is.
        if self.chrome_menu_open {
            self.chrome.reveal(now);
        }
        if self
            .chrome_rect
            .is_some_and(|r| pointer.is_some_and(|p| r.expand(8.).contains(p)))
        {
            self.chrome.reveal(now);
        }
    }
    fn island_contents(&mut self, ui: &mut egui::Ui, layout: &IslandLayout) {
        let name = self
            .current
            .as_ref()
            .map(|p| file_name(p))
            .unwrap_or_default();
        ui.spacing_mut().item_spacing = egui::vec2(4., 0.);
        ui.spacing_mut().button_padding = egui::vec2(8., 5.);
        ui.spacing_mut().interact_size.y = 28.;
        ui.style_mut().visuals.widgets.inactive.bg_fill = Color32::TRANSPARENT;
        ui.style_mut().visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        ui.style_mut().visuals.widgets.inactive.bg_stroke = Stroke::NONE;
        ui.style_mut().visuals.widgets.hovered.bg_fill = white_alpha(20);
        ui.style_mut().visuals.widgets.hovered.weak_bg_fill = white_alpha(20);
        ui.style_mut().visuals.widgets.hovered.bg_stroke = Stroke::NONE;
        ui.style_mut().visuals.widgets.active.bg_stroke = Stroke::NONE;
        ui.style_mut().visuals.widgets.inactive.corner_radius = 14.into();
        ui.style_mut().visuals.widgets.hovered.corner_radius = 14.into();
        ui.style_mut().visuals.widgets.active.corner_radius = 14.into();
        ui.horizontal(|ui| {
            if island_icon(
                ui,
                "browse",
                IslandIcon::Back,
                &self.hint(t("toolbar.browse"), Command::Grid),
                true,
                false,
            )
            .clicked()
            {
                self.browser();
            }
            if layout.show_filename {
                let metadata = self.image.as_ref().map(|d| &d.metadata);
                let detail = metadata
                    .and_then(|m| m.get("camera"))
                    .filter(|s| !s.is_empty())
                    .cloned()
                    .unwrap_or_else(|| {
                        self.current
                            .as_ref()
                            .and_then(|p| p.parent())
                            .map(|p| file_name(p))
                            .unwrap_or_default()
                    });
                ui.allocate_ui_with_layout(
                    egui::vec2(layout.filename_width, 28.),
                    egui::Layout::top_down(Align::Min),
                    |ui| {
                        ui.spacing_mut().item_spacing.y = 1.;
                        ui.add(
                            egui::Label::new(
                                RichText::new(&name)
                                    .size(12.)
                                    .color(Color32::from_rgb(235, 237, 241)),
                            )
                            .truncate(),
                        );
                        ui.add(
                            egui::Label::new(RichText::new(detail).size(10.).color(MUTED))
                                .truncate(),
                        );
                    },
                );
                island_separator(ui);
            }
            let (index, count) = self.position();
            if island_icon(
                ui,
                "previous",
                IslandIcon::Previous,
                &self.hint(t("command.previous"), Command::PreviousPhoto),
                index > 1,
                false,
            )
            .clicked()
            {
                self.navigate(-1);
            }
            self.position_label(ui, index, count);
            if island_icon(
                ui,
                "next",
                IslandIcon::Next,
                &self.hint(t("command.next"), Command::NextPhoto),
                index > 0 && index < count,
                false,
            )
            .clicked()
            {
                self.navigate(1);
            }
            island_separator(ui);
            if layout.show_zoom_steps
                && island_icon(
                    ui,
                    "zoom-out",
                    IslandIcon::Minus,
                    &self.hint(t("command.zoom-out"), Command::ZoomOut),
                    true,
                    false,
                )
                .clicked()
            {
                self.view.sizing = Sizing::Manual;
                self.view.zoom /= 1.25;
            }
            if island_text(
                ui,
                "zoom",
                &format!(
                    "{:.0}%",
                    self.view.zoom * self.ctx.pixels_per_point() * 100.
                ),
                48.,
                false,
            )
            .on_hover_text(&self.hint(t("toolbar.actual_pixels"), Command::ActualPixels))
            .clicked()
            {
                self.view.sizing = Sizing::Manual;
                self.view.zoom = 1. / self.ctx.pixels_per_point();
                self.view.pan = Vec2::ZERO;
            }
            if layout.show_zoom_steps
                && island_icon(ui, "zoom-in", IslandIcon::Plus, &self.hint(t("command.zoom-in"), Command::ZoomIn), true, false)
                    .clicked()
            {
                self.view.sizing = Sizing::Manual;
                self.view.zoom *= 1.25;
            }
            if island_text(ui, "fit", t("toolbar.fit"), 34., self.view.sizing == Sizing::Fit)
                .on_hover_text(&self.hint(t("toolbar.fit_hint"), Command::Fit))
                .clicked()
            {
                self.sizing(Sizing::Fit);
            }
            if island_text(ui, "fill", t("toolbar.fill"), 34., self.view.sizing == Sizing::Fill)
                .on_hover_text(&self.hint(t("toolbar.fill_hint"), Command::Fill))
                .clicked()
            {
                self.sizing(Sizing::Fill);
            }
            island_separator(ui);
            if layout.show_metadata {
                let dimensions = self
                    .image
                    .as_ref()
                    .map(|d| format!("{} × {}", d.original_size[0], d.original_size[1]))
                    .unwrap_or_default();
                let details = self
                    .image
                    .as_ref()
                    .map(|d| {
                        ["aperture", "exposure", "iso"]
                            .into_iter()
                            .filter_map(|key| d.metadata.get(key))
                            .cloned()
                            .collect::<Vec<_>>()
                            .join("  ·  ")
                    })
                    .unwrap_or_default();
                ui.allocate_ui_with_layout(
                    egui::vec2(layout.metadata_width, 28.),
                    egui::Layout::top_down(Align::Min),
                    |ui| {
                        ui.spacing_mut().item_spacing.y = 1.;
                        ui.add(
                            egui::Label::new(
                                RichText::new(dimensions)
                                    .size(11.)
                                    .color(Color32::LIGHT_GRAY),
                            )
                            .truncate(),
                        );
                        ui.add(
                            egui::Label::new(RichText::new(&details).size(10.).color(MUTED))
                                .truncate(),
                        );
                    },
                );
                island_separator(ui);
            }
            if layout.show_rotate
                && island_icon(
                    ui,
                    "rotate",
                    IslandIcon::Rotate,
                    &self.hint(t("command.rotate-right"), Command::RotateRight),
                    true,
                    false,
                )
                .clicked()
            {
                self.view.quarter_turns = (self.view.quarter_turns + 1) % 4;
                self.view.pan = Vec2::ZERO;
            }
            if layout.show_info
                && island_icon(
                    ui,
                    "info",
                    IslandIcon::Info,
                    &self.hint(t("command.info"), Command::Info),
                    true,
                    self.viewer_info,
                )
                .clicked()
            {
                self.toggle_info();
            }
            if self.image.as_ref().is_some_and(|d| d.frames.len() > 1)
                && island_icon(
                    ui,
                    "playback",
                    IslandIcon::Play(self.movie_paused),
                    &self.hint(t("toolbar.animation"), Command::Play),
                    true,
                    false,
                )
                .clicked()
            {
                self.toggle_play();
            }
            if island_icon(
                ui,
                "fullscreen",
                IslandIcon::Fullscreen(self.fullscreen),
                &self.hint(t("command.fullscreen"), Command::Fullscreen),
                true,
                self.fullscreen,
            )
            .clicked()
            {
                self.set_fullscreen(!self.fullscreen);
            }
            let pin_hint = self.hint(
                if self.settings.preferences.show_ribbon {
                    t("toolbar.unpin")
                } else {
                    t("command.pin-toolbar")
                },
                Command::PinToolbar,
            );
            if island_icon(
                ui,
                "pin",
                IslandIcon::Pin,
                &pin_hint,
                true,
                self.settings.preferences.show_ribbon,
            )
            .clicked()
            {
                self.toggle_ribbon();
            }
            let menu = ui
                .push_id("island-overflow", |ui| {
                    let menu = ui.menu_button(RichText::new(t("toolbar.more")).size(12.), |ui| {
                        // Menus use normal spacing and an opaque surface, even when
                        // opened from the compact overlay.
                        ui.spacing_mut().item_spacing = egui::vec2(8., 6.);
                        ui.spacing_mut().button_padding = egui::vec2(10., 6.);
                        ui.set_min_width(250.);
                        if !layout.show_filename {
                            ui.add(
                                egui::Label::new(RichText::new(&name).size(11.).color(MUTED))
                                    .truncate(),
                            );
                            ui.separator();
                        }
                        self.photo_menu(ui, Some(*layout));
                    });
                    // Asked after the menu ran, so a menu that Esc or a click
                    // has just closed already counts as closed.
                    let open = egui::Popup::is_id_open(
                        ui.ctx(),
                        egui::Popup::default_response_id(&menu.response),
                    );
                    (menu, open)
                })
                .inner;
            self.chrome_more_rect = Some(menu.0.response.rect);
            self.chrome_menu_open = menu.1;
        });
    }
    /// The folder view's single toolbar: folder menu, photo position, filters,
    /// and an active-filter chip on the left; zoom and view controls on the
    /// right. It uses the same controls as the floating photo toolbar.
    fn top_bar(&mut self, root: &mut egui::Ui) {
        egui::Panel::top("top-bar")
            .exact_size(44.)
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgb(30, 32, 36))
                    .inner_margin(panel_padding(10, 8, PanelEdge::Bottom)),
            )
            .show(root, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(4., 0.);
                ui.horizontal_centered(|ui| {
                    self.folder_menu(ui);
                    island_separator(ui);
                    let (index, count) = self.position();
                    let (step_index, step_count) = self.stepping_position();
                    if island_icon(
                        ui,
                        "bar-previous",
                        IslandIcon::Previous,
                        &self.hint(t("command.previous"), Command::PreviousPhoto),
                        step_index > 1,
                        false,
                    )
                    .clicked()
                    {
                        self.navigate(-1);
                    }
                    self.position_label(ui, index, count);
                    if island_icon(
                        ui,
                        "bar-next",
                        IslandIcon::Next,
                        &self.hint(t("command.next"), Command::NextPhoto),
                        step_index > 0 && step_index < step_count,
                        false,
                    )
                    .clicked()
                    {
                        self.navigate(1);
                    }
                    island_separator(ui);
                    let bar_shown = self.settings.preferences.show_filter_bar && !self.distraction;
                    let filter_button = bar_chip(
                        ui,
                        "bar-filter",
                        Some(IslandIcon::Filter),
                        t("filter.title"),
                        false,
                        bar_shown,
                        80.,
                    )
                    .on_hover_text(self.hint(
                        if bar_shown { t("filter.bar.hide") } else { t("filter.bar.show") },
                        Command::FilterBar,
                    ));
                    if filter_button.clicked() {
                        self.run_command(Command::FilterBar);
                    }
                    // Lightroom's Compare (C), Statistics, and the Map. Each is lit
                    // while showing and leaves on a second click, so no separate
                    // Done button is needed. Named where there is room, icons
                    // (with their names as tooltips) in a narrow window.
                    let comparing = self.comparing();
                    let shown = self.folder_view;
                    let right_group = if shown == FolderView::Photo { 340. } else { 120. };
                    let named = ui.available_width() - right_group >= 330. + if comparing { 96. } else { 0. };
                    let view_button = |ui: &mut egui::Ui, key: &str, icon: IslandIcon, label: &str, hint: String, selected: bool, width: f32| {
                        if named {
                            bar_chip(ui, key, Some(icon), label, false, selected, width).on_hover_text(hint)
                        } else {
                            island_icon(ui, key, icon, &hint, true, selected)
                        }
                    };
                    let hint = self.hint(if comparing { t("compare.leave") } else { t("compare.enter") }, Command::Compare);
                    if view_button(ui, "bar-compare", IslandIcon::Compare, t("compare.title"), hint, comparing, 110.).clicked() {
                        self.toggle_compare();
                    }
                    if comparing {
                        self.compare_controls(ui);
                    }
                    let hint = self.hint(t("command.statistics"), Command::Statistics);
                    if view_button(ui, "bar-stats", IslandIcon::Chart, t("stats.heading"), hint, shown == FolderView::Statistics, 120.).clicked() {
                        self.toggle_folder_view(FolderView::Statistics);
                    }
                    let hint = self.hint(t("command.map"), Command::Map);
                    if view_button(ui, "bar-map", IslandIcon::MapPin, t("map.title"), hint, shown == FolderView::Map, 80.).clicked() {
                        self.toggle_folder_view(FolderView::Map);
                    }
                    // With the bar hidden, the filter in use is still named
                    // here, sized to the space the right-hand controls leave.
                    const RIGHT_GROUP: f32 = 340.;
                    let room = ui.available_width() - RIGHT_GROUP;
                    if !bar_shown && !comparing && shown == FolderView::Photo && self.filter.has_rules() && room > 90. {
                        let summary = self.filter.summary();
                        let text = if self.filter.enabled {
                            summary.clone()
                        } else {
                            tf("filter.off_summary", &[("filter", &summary)])
                        };
                        let chip = bar_chip(
                            ui,
                            "bar-filter-chip",
                            None,
                            &text,
                            false,
                            self.filter.active(),
                            (room - 30.).min(340.),
                        )
                        .on_hover_text(format!("{summary}\n{}", self.count_text()));
                        if chip.clicked() {
                            self.run_command(Command::FilterBar);
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        self.more_menu(ui);
                        if island_icon(
                            ui,
                            "bar-fullscreen",
                            IslandIcon::Fullscreen(self.fullscreen),
                            &self.hint(t("command.fullscreen"), Command::Fullscreen),
                            true,
                            self.fullscreen,
                        )
                        .clicked()
                        {
                            self.set_fullscreen(!self.fullscreen);
                        }
                        if island_icon(
                            ui,
                            "bar-info",
                            IslandIcon::Info,
                            &self.hint(t("command.info"), Command::Info),
                            true,
                            self.info && !self.distraction,
                        )
                        .clicked()
                        {
                            self.toggle_info();
                        }
                        if self.folder_view == FolderView::Photo || self.focused {
                            if island_icon(
                                ui,
                                "bar-rotate",
                                IslandIcon::Rotate,
                                &self.hint(t("command.rotate-right"), Command::RotateRight),
                                true,
                                false,
                            )
                            .clicked()
                            {
                                self.rotate(1);
                            }
                            island_separator(ui);
                            if island_text(ui, "bar-fill", t("toolbar.fill"), 34., self.view.sizing == Sizing::Fill)
                                .on_hover_text(self.hint(t("toolbar.fill_hint_crop"), Command::Fill))
                                .clicked()
                            {
                                self.sizing(Sizing::Fill);
                            }
                            if island_text(ui, "bar-fit", t("toolbar.fit"), 34., self.view.sizing == Sizing::Fit)
                                .on_hover_text(self.hint(t("toolbar.fit_hint"), Command::Fit))
                                .clicked()
                            {
                                self.sizing(Sizing::Fit);
                            }
                            if island_icon(
                                ui,
                                "bar-zoom-in",
                                IslandIcon::Plus,
                                &self.hint(t("command.zoom-in"), Command::ZoomIn),
                                true,
                                false,
                            )
                            .clicked()
                            {
                                self.zoom_by(1.25);
                            }
                            if island_text(
                                ui,
                                "bar-zoom",
                                &format!("{:.0}%", self.view.zoom * self.ctx.pixels_per_point() * 100.),
                                48.,
                                false,
                            )
                            .on_hover_text(self.hint(t("toolbar.actual_pixels"), Command::ActualPixels))
                            .clicked()
                            {
                                self.actual_pixels();
                            }
                            if island_icon(
                                ui,
                                "bar-zoom-out",
                                IslandIcon::Minus,
                                &self.hint(t("command.zoom-out"), Command::ZoomOut),
                                true,
                                false,
                            )
                            .clicked()
                            {
                                self.zoom_by(1. / 1.25);
                            }
                        }
                    });
                });
            });
    }
    /// The folder name opens a menu with Open folder, Open images, and the
    /// recently opened folders.
    fn folder_menu(&mut self, ui: &mut egui::Ui) {
        let folder = Path::new(&self.settings.last_folder)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| t("toolbar.open").into());
        let mut response = bar_chip(ui, "bar-folder", Some(IslandIcon::Folder), &folder, true, false, 190.);
        if !self.settings.last_folder.is_empty() {
            response = response.on_hover_text(&self.settings.last_folder);
        }
        let id = Id::unique(FOLDER_POPUP);
        if response.clicked() {
            egui::Popup::toggle_id(ui.ctx(), id);
        }
        popup_below(id, &response, |ui| {
            popup_style(ui);
            if self.menu_item(ui, t("command.open-folder"), Some(Command::OpenFolder), false) {
                self.open_dialog(true);
            }
            if self.menu_item(ui, t("command.open-images"), Some(Command::OpenImages), false) {
                self.open_dialog(false);
            }
            let recent: Vec<String> = self
                .settings
                .recent_folders
                .iter()
                .filter(|f| !f.eq_ignore_ascii_case(&self.settings.last_folder))
                .filter(|f| Path::new(f).is_dir())
                .cloned()
                .collect();
            if !recent.is_empty() {
                ui.separator();
                ui.label(RichText::new(t("toolbar.recent")).size(11.).color(MUTED));
                for folder in recent {
                    let name = Path::new(&folder)
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| folder.clone());
                    let entry = egui::Button::new(name).min_size(egui::vec2(ui.available_width(), 0.));
                    if ui.add(entry).on_hover_text(&folder).clicked() {
                        self.browser();
                        self.open_paths(vec![PathBuf::from(folder)], false);
                    }
                }
            }
        });
    }
    /// Less frequent actions: slideshow, export, preferences, shortcuts.
    fn more_menu(&mut self, ui: &mut egui::Ui) {
        let response = island_icon(ui, "bar-more", IslandIcon::Dots, t("toolbar.more"), true, false);
        let id = Id::unique(MORE_POPUP);
        if response.clicked() {
            egui::Popup::toggle_id(ui.ctx(), id);
        }
        popup_below(id, &response, |ui| {
            popup_style(ui);
            let slideshow = if self.slideshow { t("menu.slideshow_stop") } else { t("menu.slideshow_start") };
            if self.menu_item(ui, slideshow, Some(Command::Play), false) {
                self.slideshow = !self.slideshow;
                self.slide_due = Instant::now()
                    + Duration::from_secs(self.settings.preferences.slideshow_seconds as u64);
            }
            if self.menu_item(
                ui,
                t("menu.window_fullscreen"),
                Some(Command::WindowFullscreen),
                self.window_fullscreen,
            ) {
                self.set_window_fullscreen(!self.window_fullscreen);
            }
            if self.menu_item(ui, t("command.gps-markers"), Some(Command::GpsMarkers), self.settings.preferences.gps_markers) {
                self.toggle_gps_markers();
            }
            ui.separator();
            if self.menu_item(ui, t("menu.export"), Some(Command::Export), false) {
                self.export();
            }
            if self.menu_item(ui, t("command.preferences"), Some(Command::Preferences), false) {
                self.dialogs.open_preferences(&self.settings.preferences);
            }
            if self.menu_item(ui, t("command.help"), Some(Command::Help), false) {
                self.help = true;
            }
        });
    }
    /// The tallest the filmstrip may be: at most 45% of the window.
    fn filmstrip_max(ctx: &Context) -> f32 {
        FILMSTRIP_HEIGHT.1.min(ctx.content_rect().height() * 0.45).max(FILMSTRIP_HEIGHT.0)
    }
    fn filmstrip(&mut self, root: &mut egui::Ui) {
        let ctx = &root.ctx().clone();
        // Its top edge can be dragged (see `filmstrip_edge`), as in Lightroom;
        // the thumbnails grow with it.
        let height = self
            .filmstrip_live
            .unwrap_or(self.settings.preferences.filmstrip_height)
            .clamp(FILMSTRIP_HEIGHT.0, Self::filmstrip_max(ctx));
        let panel = egui::Panel::bottom("filmstrip")
            .exact_size(height)
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgb(27, 29, 33))
                    .inner_margin(panel_padding(16, 7, PanelEdge::Top)),
            )
            .show(root, |ui| {
                // The selected photo's name (formerly a separate status bar).
                // How many photos there are is told once, by the toolbar's
                // "12 / 37".
                ui.horizontal(|ui| {
                    if let Some(current) = &self.current {
                        ui.add(
                            egui::Label::new(RichText::new(file_name(current)).size(11.).strong())
                                .truncate(),
                        );
                    }
                    if self.meta_done < self.meta_total {
                        ui.label(
                            RichText::new(tf(
                                "filter.reading",
                                &[("done", &lang::count(self.meta_done)), ("total", &lang::count(self.meta_total))],
                            ))
                            .size(11.)
                            .color(MUTED),
                        );
                    }
                });
                let paths = self.visible.clone();
                let current = self.current.clone();
                let candidate = self.compare.as_ref().map(|c| c.candidate.clone());
                let comparing = candidate.is_some();
                let gps_markers = self.settings.preferences.gps_markers;
                let mut selected = None;
                let mut secondary = None;
                let mut menu_action = None;
                let mut reveal = false;
                let mut focus = false;
                // The thumbnail fills what the name and stars leave of the
                // tile, at 13:8 (126 × 111 at the usual height).
                let tile_height = ui.available_height().floor().max(90.);
                let image_size = egui::vec2((tile_height - 47.) * 1.625, tile_height - 47.);
                let tile = Vec2::new(image_size.x + 22., tile_height);
                let scroll_to = std::mem::take(&mut self.scroll_to_current);
                // The strip only scrolls sideways, so the plain mouse wheel
                // scrolls it too, not just Shift+wheel or a touchpad swipe:
                // one notch moves one thumbnail (a touchpad keeps its pace).
                ui.style_mut().always_scroll_the_only_direction = true;
                if self.wheel_in_lines && ui.rect_contains_pointer(ui.max_rect()) {
                    let line = ctx.options(|o| o.input_options.line_scroll_speed).max(1.);
                    ctx.input_mut(|i| i.smooth_scroll_delta.y *= tile.x / line);
                }
                egui::ScrollArea::horizontal()
                    .id_salt("filmstrip-scroll")
                    .show_viewport(ui, |ui, viewport| {
                        let origin = ui.min_rect().min;
                        ui.set_min_size(egui::vec2(paths.len() as f32 * tile.x, tile.y));
                        if scroll_to {
                            if let Some(index) = current
                                .as_ref()
                                .and_then(|p| paths.iter().position(|x| x == p))
                            {
                                let rect = Rect::from_min_size(
                                    origin + egui::vec2(index as f32 * tile.x, 0.),
                                    tile,
                                );
                                ui.scroll_to_rect(rect, Some(Align::Center));
                            }
                        }
                        let start = (viewport.min.x / tile.x).floor().max(0.) as usize;
                        let end = ((viewport.max.x / tile.x).ceil() as usize + 2).min(paths.len());
                        for index in start.saturating_sub(1)..end {
                            let path = &paths[index];
                            let rect = Rect::from_min_size(
                                origin + egui::vec2(index as f32 * tile.x, 0.),
                                tile,
                            )
                            .shrink(3.);
                            let response =
                                ui.interact(rect, Id::unique(("photo-tile", path)), Sense::click());
                            let is_selected = current.as_ref() == Some(path);
                            // Selected beside the active photo (Ctrl/Shift+click).
                            let also_selected = !is_selected && self.selection.contains(path);
                            let color = if is_selected {
                                Color32::from_rgb(48, 43, 39)
                            } else if also_selected {
                                Color32::from_rgb(42, 39, 36)
                            } else if response.hovered() {
                                Color32::from_rgb(40, 45, 51)
                            } else {
                                Color32::from_rgb(27, 29, 33)
                            };
                            ui.painter().rect_filled(rect, 5., color);
                            if is_selected {
                                ui.painter().rect_stroke(
                                    rect,
                                    5.,
                                    Stroke::new(1.5_f32, ACCENT),
                                    egui::StrokeKind::Inside,
                                );
                            } else if also_selected {
                                ui.painter().rect_stroke(
                                    rect,
                                    5.,
                                    Stroke::new(1.0_f32, ACCENT.gamma_multiply(0.55)),
                                    egui::StrokeKind::Inside,
                                );
                            } else if candidate.as_ref() == Some(path) {
                                // The compare view's candidate: outlined, not filled.
                                ui.painter().rect_stroke(
                                    rect,
                                    5.,
                                    Stroke::new(1.5_f32, Color32::from_rgb(170, 177, 188)),
                                    egui::StrokeKind::Inside,
                                );
                            }
                            let image_rect = Rect::from_min_size(rect.min + egui::vec2(7., 6.), image_size);
                            ui.painter()
                                .rect_filled(image_rect, 2., Color32::from_rgb(17, 19, 21));
                            if let Some(texture) = self.ensure_thumb(path) {
                                let size = self
                                    .loader
                                    .thumbnail(path)
                                    .map(|d| egui::vec2(d.width as f32, d.height as f32))
                                    .unwrap_or(egui::vec2(3., 2.));
                                let scale =
                                    (image_rect.width() / size.x).min(image_rect.height() / size.y);
                                ui.painter().image(
                                    texture,
                                    Rect::from_center_size(image_rect.center(), size * scale),
                                    Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.)),
                                    Color32::WHITE,
                                );
                            }
                            // Lightroom's thumbnail badge: the photo has a GPS
                            // position (the one the map and the filter read).
                            // Always the same corner of the thumbnail's box, so
                            // portrait and landscape photos line up in the strip.
                            let badge = gps_markers
                                && self.metadata.get(path).and_then(crate::filters::coordinates).is_some();
                            let badge_rect = Rect::from_min_size(
                                image_rect.right_top() + egui::vec2(-GPS_BADGE_SIZE - 3., 3.),
                                Vec2::splat(GPS_BADGE_SIZE),
                            );
                            if badge {
                                paint_gps_badge(ui.painter(), badge_rect);
                            }
                            let response = if badge && ui.rect_contains_pointer(badge_rect) {
                                response.on_hover_text(t("map.has_position"))
                            } else {
                                response
                            };
                            let name = elide(&file_name(path), 20);
                            ui.painter().text(
                                egui::pos2(rect.min.x + 8., rect.max.y - 33.),
                                egui::Align2::LEFT_TOP,
                                name,
                                FontId::proportional(10.5),
                                if is_selected {
                                    Color32::from_rgb(239, 219, 202)
                                } else if also_selected {
                                    Color32::from_rgb(214, 200, 188)
                                } else {
                                    MUTED
                                },
                            );
                            let rating = self.reviews.rating(path);
                            for star in 0..5 {
                                let center = egui::pos2(rect.min.x + 13. + star as f32 * 11., rect.max.y - 11.);
                                if star < rating {
                                    paint_star(ui.painter(), center, 4.5, ACCENT);
                                } else {
                                    ui.painter().circle_filled(
                                        center,
                                        1.1,
                                        Color32::from_rgb(77, 85, 97),
                                    );
                                }
                            }
                            // Same 9 px height and centre line as the stars.
                            // Unflagged photos show no marker in the strip.
                            let flag = self.reviews.flag(path);
                            if flag != "none" {
                                paint_flag(
                                    ui.painter(),
                                    egui::pos2(rect.right() - 13., rect.max.y - 11.),
                                    flag,
                                    9.,
                                    if flag == "pick" { PICK_COLOR } else { REJECT_COLOR },
                                );
                            }
                            // Rated or flagged out of the filter: it stays, dimmed,
                            // until another photo is selected.
                            let response = if self.fui.held.as_ref() == Some(path) {
                                ui.painter().rect_filled(rect, 5., translucent(27, 29, 33, 150));
                                response.on_hover_text(t("filter.held"))
                            } else {
                                response
                            };
                            let held = ui.input(|i| i.modifiers);
                            let click = Click { ctrl: held.ctrl || held.command, shift: held.shift };
                            // egui counts any two quick clicks as a double-click;
                            // the photo view opens only when both hit this photo,
                            // so quick Ctrl+clicks on several photos only select.
                            if response.double_clicked()
                                && click == Click::default()
                                && self.last_tile_click.as_ref() == Some(path)
                            {
                                focus = true
                            }
                            if response.clicked() || response.double_clicked() {
                                selected = Some((path.clone(), click));
                                self.last_tile_click = Some(path.clone());
                            }
                            // Right-click: copy or move the selection (or this
                            // photo, when it is outside the selection).
                            if response.secondary_clicked() {
                                if comparing {
                                    self.menu_targets = vec![path.clone()];
                                } else {
                                    let active = self.selection.secondary_click(current.as_ref(), path);
                                    self.menu_targets = self.selection.selected(&paths, Some(&active));
                                    secondary = Some(active);
                                }
                            }
                            response.context_menu(|ui| {
                                ui.set_min_width(220.);
                                if self.menu_item(ui, t("command.copy-to-folder"), Some(Command::CopyToFolder), false) {
                                    menu_action = Some(transfer::Mode::Copy);
                                }
                                if self.menu_item(ui, t("command.move-to-folder"), Some(Command::MoveToFolder), false) {
                                    menu_action = Some(transfer::Mode::Move);
                                }
                                ui.separator();
                                if self.menu_item(ui, t("menu.explorer"), None, false) {
                                    reveal = true;
                                }
                            });
                        }
                    });
                if let Some((path, click)) = selected {
                    if self.comparing() {
                        self.compare_pick(path)
                    } else {
                        let active = self.selection.click(&self.visible, self.current.as_ref(), &path, click);
                        self.select(active)
                    }
                }
                if let Some(path) = secondary {
                    self.select(path);
                }
                if focus {
                    self.focus()
                }
                if let Some(mode) = menu_action {
                    let targets = std::mem::take(&mut self.menu_targets);
                    self.transfer(mode, targets);
                }
                if reveal {
                    if let Some(path) = self.menu_targets.first() {
                        reveal_in_explorer(path);
                    }
                }
            });
        self.filmstrip_rect = Some(panel.response.rect);
    }
    /// The filmstrip's top edge, dragged to make the strip taller or smaller.
    /// Drawn above the photo area so the whole edge can be grabbed (the
    /// photo area would otherwise take the half above the line). The height
    /// is saved when the drag ends, so a small window, which caps it, does
    /// not change the height kept for larger ones.
    fn filmstrip_edge(&mut self, ctx: &Context) {
        let Some(strip) = self.filmstrip_rect else {
            self.filmstrip_live = None;
            return;
        };
        let grab = Rect::from_x_y_ranges(strip.x_range(), strip.top() - 4.0..=strip.top() + 4.0);
        let response = egui::Area::new(Id::unique("filmstrip-edge"))
            .order(egui::Order::Middle)
            .fixed_pos(grab.min)
            .show(ctx, |ui| ui.allocate_rect(grab, Sense::drag()))
            .inner;
        if response.hovered() || response.dragged() {
            ctx.set_cursor_icon(egui::CursorIcon::ResizeVertical);
            ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, Id::unique("filmstrip-edge")))
                .hline(strip.x_range(), strip.top(), Stroke::new(2.0_f32, ACCENT));
        }
        if response.dragged() {
            if let Some(pointer) = ctx.input(|i| i.pointer.interact_pos()) {
                self.filmstrip_live =
                    Some((strip.bottom() - pointer.y).round().clamp(FILMSTRIP_HEIGHT.0, Self::filmstrip_max(ctx)));
            }
        }
        if response.drag_stopped() {
            if let Some(height) = self.filmstrip_live.take() {
                self.settings.preferences.filmstrip_height = height;
                self.save_settings();
            }
        }
    }
    fn sidebar(&mut self, root: &mut egui::Ui) {
        // While comparing, the panel describes the active side's photo.
        let target = self.review_target();
        if let Some(path) = &target {
            if !self.information_cache.contains_key(path)
                && self.information_pending.as_ref() != Some(path)
                && self.information_request.send(path.clone()).is_ok()
            {
                self.information_pending = Some(path.clone());
            }
        }
        // Set from a value's right-click menu; applied once the panel is drawn.
        let mut filter_request: Option<(String, String, &'static str)> = None;
        egui::Panel::right("photo-info")
            .default_size(340.)
            .size_range(280.0..=520.0)
            .resizable(true)
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgb(30, 32, 36))
                    .inner_margin(panel_padding(19, 16, PanelEdge::Left)),
            )
            .show(root, |ui| {
                let data = self.target_image();
                let detailed = target
                    .as_ref()
                    .and_then(|path| self.information_cache.get(path));
                let mut metadata = detailed
                    .and_then(|result| result.as_ref().ok())
                    .cloned()
                    .unwrap_or_default();
                if let Some(data) = &data {
                    metadata.extend(data.metadata.clone());
                }
                let detail_error = detailed.is_some_and(Result::is_err);
                // Values as the folder's metadata index records them, so a
                // "Filter by this value" rule matches this photo exactly.
                let indexed: HashMap<String, String> = detailed
                    .and_then(|result| result.as_ref().ok())
                    .map(|m| {
                        m.iter()
                            .filter(|(key, value)| {
                                crate::filters::filterable(key) && !value.trim().is_empty()
                            })
                            .map(|(k, v)| (k.clone(), v.clone()))
                            .collect()
                    })
                    .unwrap_or_default();
                ui.label(
                    RichText::new(t("info.title"))
                        .size(10.)
                        .strong()
                        .color(MUTED),
                );
                ui.add_space(5.);
                let show_empty = &mut self.settings.preferences.show_empty_metadata;
                if ui.checkbox(show_empty, t("info.show_empty")).changed() {
                    self.save_settings();
                }
                ui.add(
                    text_field(&mut self.metadata_search)
                        .id_salt("metadata-search")
                        .hint_text(t("info.search"))
                        .desired_width(f32::INFINITY),
                );
                if detail_error {
                    ui.label(
                        RichText::new(t("info.partial"))
                            .size(10.)
                            .color(MUTED),
                    );
                }
                let query = self.metadata_search.trim().to_lowercase();
                let sections =
                    metadata_sections(&metadata, self.settings.preferences.show_empty_metadata);
                ui.add_space(4.);
                // Metadata takes all the height the rating row (measured last
                // frame) leaves, so rating and flags sit at the panel's bottom.
                egui::ScrollArea::vertical()
                    .id_salt("metadata-scroll")
                    .auto_shrink([false, false])
                    .max_height((ui.available_height() - self.rating_block_height).max(100.))
                    .show(ui, |ui| {
                        if query.is_empty() {
                            egui::CollapsingHeader::new(t("info.histogram"))
                                .id_salt("metadata-histogram")
                                .default_open(true)
                                .show(ui, |ui| {
                                    let (rect, _) = ui.allocate_exact_size(
                                        egui::vec2(ui.available_width(), 65.),
                                        Sense::hover(),
                                    );
                                    ui.painter().rect_filled(
                                        rect,
                                        0.,
                                        Color32::from_rgb(21, 23, 26),
                                    );
                                    if let Some(d) = &data {
                                        // Each channel as a translucent area with its
                                        // outline, so overlaps read as mixed colors.
                                        let curves = histogram_curves(&d.histogram);
                                        for (c, color) in [
                                            Color32::from_rgb(220, 121, 121),
                                            Color32::from_rgb(130, 189, 146),
                                            Color32::from_rgb(128, 159, 214),
                                        ]
                                        .into_iter()
                                        .enumerate()
                                        {
                                            let points: Vec<Pos2> = (0..256)
                                                .map(|i| {
                                                    egui::pos2(
                                                        rect.left() + i as f32 / 255. * rect.width(),
                                                        rect.bottom() - curves[c][i] * (rect.height() - 1.),
                                                    )
                                                })
                                                .collect();
                                            let fill = translucent(color.r(), color.g(), color.b(), 56);
                                            let mut area = egui::Mesh::default();
                                            for (i, point) in points.iter().enumerate() {
                                                area.colored_vertex(egui::pos2(point.x, rect.bottom()), fill);
                                                area.colored_vertex(*point, fill);
                                                if i > 0 {
                                                    let at = i as u32 * 2;
                                                    area.add_triangle(at - 2, at - 1, at);
                                                    area.add_triangle(at - 1, at + 1, at);
                                                }
                                            }
                                            ui.painter().add(egui::Shape::mesh(area));
                                            ui.painter().add(egui::Shape::line(
                                                points,
                                                Stroke::new(1.0_f32, color),
                                            ));
                                        }
                                    }
                                });
                        }
                        let mut matches = 0;
                        for section in sections {
                            let title = section.title();
                            let section_matches = section.name.to_lowercase().contains(&query)
                                || title.to_lowercase().contains(&query);
                            // Organized groups start open; raw per-source tag
                            // lists (EXIF, XMP, IPTC, RAW, …) start collapsed.
                            let common = section.is_summary();
                            let fields: Vec<_> = section
                                .fields
                                .into_iter()
                                .filter(|field| {
                                    query.is_empty()
                                        || section_matches
                                        || field.label.to_lowercase().contains(&query)
                                        || field.key.to_lowercase().contains(&query)
                                        || field.value.to_lowercase().contains(&query)
                                })
                                .collect();
                            if fields.is_empty() {
                                continue;
                            }
                            matches += fields.len();
                            egui::CollapsingHeader::new(
                                RichText::new(format!("{title} · {}", fields.len()))
                                    .strong()
                                    .size(12.),
                            )
                            .id_salt(("metadata-section", &section.name))
                            .default_open(common)
                            .open((!query.is_empty()).then_some(true))
                            .show(ui, |ui| {
                                // A compact two-column property list: left-aligned
                                // names that wrap within their column, values beside.
                                ui.spacing_mut().item_spacing.y = 5.;
                                const LABEL_WIDTH: f32 = 118.;
                                for field in fields {
                                    ui.push_id(&field.key, |ui| {
                                        ui.horizontal_top(|ui| {
                                            ui.allocate_ui_with_layout(
                                                egui::vec2(LABEL_WIDTH, 0.),
                                                egui::Layout::top_down(egui::Align::Min),
                                                |ui| {
                                                    ui.set_width(LABEL_WIDTH);
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(&field.label)
                                                                .size(11.)
                                                                .color(MUTED),
                                                        )
                                                        .wrap(),
                                                    )
                                                    .on_hover_text(&field.key);
                                                },
                                            );
                                            let empty = field.value.trim().is_empty();
                                            let response = ui.add(
                                                egui::Label::new(
                                                    RichText::new(if empty {
                                                        "—"
                                                    } else {
                                                        &field.value
                                                    })
                                                    .size(11.)
                                                    .color(if empty {
                                                        MUTED
                                                    } else {
                                                        Color32::from_rgb(222, 226, 232)
                                                    }),
                                                )
                                                .wrap()
                                                .selectable(true),
                                            );
                                            if !empty {
                                                response.context_menu(|ui| {
                                                    if ui.button(t("info.copy")).clicked() {
                                                        ui.ctx().copy_text(field.value.clone());
                                                        ui.close();
                                                    }
                                                    let Some(value) = indexed.get(&field.key) else {
                                                        return;
                                                    };
                                                    ui.separator();
                                                    let choices: &[(&str, &'static str)] =
                                                        match crate::filters::field_kind(&field.key) {
                                                            crate::filters::Kind::Number => &[
                                                                ("info.filter.is", "eq"),
                                                                ("info.filter.is_not", "ne"),
                                                                ("info.filter.ge", "ge"),
                                                                ("info.filter.le", "le"),
                                                            ],
                                                            crate::filters::Kind::Date => &[
                                                                ("info.filter.on", "on"),
                                                                ("info.filter.before", "before"),
                                                                ("info.filter.after", "after"),
                                                            ],
                                                            _ => &[
                                                                ("info.filter.is", "is"),
                                                                ("info.filter.is_not", "is_not"),
                                                            ],
                                                        };
                                                    for (label, op) in choices {
                                                        if ui.button(t(label)).clicked() {
                                                            filter_request = Some((
                                                                field.key.clone(),
                                                                value.clone(),
                                                                *op,
                                                            ));
                                                            ui.close();
                                                        }
                                                    }
                                                });
                                            }
                                        });
                                    });
                                }
                            });
                            ui.add_space(3.);
                        }
                        if matches == 0 {
                            ui.label(
                                RichText::new(if query.is_empty() {
                                    t("info.none")
                                } else {
                                    t("info.no_match")
                                })
                                .size(11.)
                                .color(MUTED),
                            );
                        }
                    });
                let block_top = ui.min_rect().bottom();
                ui.add_space(2.);
                ui.separator();
                ui.label(RichText::new(t("info.review")).size(10.).color(MUTED));
                let rating = target.as_ref().map_or(0, |p| self.reviews.rating(p));
                let flag = self
                    .current
                    .as_ref()
                    .map(|p| self.reviews.flag(p).to_owned())
                    .unwrap_or_default();
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.;
                    let mut hovered = None;
                    let mut clicked = None;
                    let mut centers = Vec::new();
                    for stars in 1..=5u8 {
                        let (rect, response) =
                            ui.allocate_exact_size(egui::vec2(27., 30.), Sense::click());
                        let label = tn("rating.stars", stars as usize);
                        let mut tip = self.hint(&label, Command::Rate(stars));
                        if stars == rating {
                            tip.push_str(t("info.click_clear"));
                        }
                        let response = response.on_hover_text(tip);
                        if response.hovered() {
                            hovered = Some(stars);
                        }
                        if response.clicked() {
                            clicked = Some(stars);
                        }
                        centers.push(rect.center());
                    }
                    for (index, center) in centers.into_iter().enumerate() {
                        let stars = index as u8 + 1;
                        let color = match hovered {
                            Some(hover) if stars <= hover => ACCENT.gamma_multiply(0.75),
                            _ if stars <= rating => ACCENT,
                            _ => Color32::from_rgb(70, 76, 87),
                        };
                        paint_star(ui.painter(), center, 9.5, color);
                    }
                    if let Some(stars) = clicked {
                        self.set_rating(if stars == rating { 0 } else { stars });
                    }
                    // Flags share the star row and the stars' size, as in Lightroom.
                    ui.add_space(14.);
                    let (rule, _) = ui.allocate_exact_size(egui::vec2(1., 30.), Sense::hover());
                    ui.painter().line_segment(
                        [rule.center_top() + egui::vec2(0., 7.), rule.center_bottom() - egui::vec2(0., 7.)],
                        Stroke::new(1.0_f32, white_alpha(28)),
                    );
                    ui.add_space(8.);
                    // Picked, unflagged, rejected: Lightroom's three flag states.
                    for (value, label, color, command) in [
                        ("pick", t("review.pick"), PICK_COLOR, Command::Pick),
                        ("none", t("flag.none"), Color32::from_rgb(220, 224, 231), Command::Unflag),
                        ("reject", t("review.reject"), REJECT_COLOR, Command::Reject),
                    ] {
                        let active = flag == value || (value == "none" && flag.is_empty());
                        let (rect, response) =
                            ui.allocate_exact_size(egui::vec2(30., 30.), Sense::click());
                        let removes = active && value != "none";
                        let tip = self.hint(
                            if removes { t("command.unflag") } else { label },
                            if removes { Command::Unflag } else { command },
                        );
                        let response = response.on_hover_text(tip);
                        if active || response.hovered() {
                            ui.painter().rect_filled(
                                rect.shrink(2.),
                                6.,
                                if active {
                                    color.gamma_multiply(0.16)
                                } else {
                                    white_alpha(14)
                                },
                            );
                        }
                        let glyph = if active {
                            color
                        } else if response.hovered() {
                            Color32::from_rgb(170, 177, 188)
                        } else {
                            Color32::from_rgb(112, 120, 133)
                        };
                        paint_flag(ui.painter(), rect.center(), value, 17., glyph);
                        if response.clicked() {
                            self.set_flag(if active { "none" } else { value });
                        }
                    }
                });
                // Height from the list's bottom to the panel content's bottom,
                // reserved for this block next frame (it depends on fonts/DPI).
                // A panel's first (sizing) frame lays out nothing measurable.
                let used = ui.min_rect().bottom() - block_top;
                if !ui.is_sizing_pass()
                    && (40.0..=200.0).contains(&used)
                    && (used - self.rating_block_height).abs() > 0.5
                {
                    self.rating_block_height = used;
                    ui.ctx().request_repaint();
                }
            });
        if let Some((field, value, op)) = filter_request {
            self.filter_by_metadata(&field, &value, op);
        }
    }
    /// A menu entry with its current shortcut shown on the right.
    fn menu_item(&self, ui: &mut egui::Ui, label: &str, command: Option<Command>, selected: bool) -> bool {
        let mut button = egui::Button::new(label)
            .selected(selected)
            .min_size(egui::vec2(ui.available_width(), 0.));
        if let Some(key) = command.and_then(|c| self.keymap.label(c)) {
            button = button.shortcut_text(key);
        }
        let clicked = ui.add(button).clicked();
        if clicked {
            ui.close();
        }
        clicked
    }
    /// The photo's menu. From the floating toolbar (`toolbar`), entries the
    /// toolbar already shows at its current width are left out; the
    /// right-click menu (`None`) lists everything.
    fn photo_menu(&mut self, ui: &mut egui::Ui, toolbar: Option<IslandLayout>) {
        let on_toolbar = |test: fn(&IslandLayout) -> bool| toolbar.as_ref().is_some_and(test);
        if toolbar.is_none() && self.menu_item(ui, t("toolbar.browse"), Some(Command::Grid), false) {
            self.browser();
        }
        if self.menu_item(ui, t("command.open-images"), Some(Command::OpenImages), false) {
            self.open_dialog(false);
        }
        if self.menu_item(ui, t("command.open-folder"), Some(Command::OpenFolder), false) {
            self.open_dialog(true);
        }
        ui.separator();
        if toolbar.is_none() {
            if self.menu_item(ui, t("command.fit"), Some(Command::Fit), self.view.sizing == Sizing::Fit) {
                self.sizing(Sizing::Fit);
            }
            if self.menu_item(ui, t("command.fill"), Some(Command::Fill), self.view.sizing == Sizing::Fill) {
                self.sizing(Sizing::Fill);
            }
            if self.menu_item(ui, t("command.actual-pixels"), Some(Command::ActualPixels), false) {
                self.actual_pixels();
            }
        }
        if !on_toolbar(|l| l.show_zoom_steps) {
            if self.menu_item(ui, t("command.zoom-in"), Some(Command::ZoomIn), false) {
                self.zoom_by(1.25);
            }
            if self.menu_item(ui, t("command.zoom-out"), Some(Command::ZoomOut), false) {
                self.zoom_by(1. / 1.25);
            }
        }
        if !on_toolbar(|l| l.show_rotate) && self.menu_item(ui, t("command.rotate-right"), Some(Command::RotateRight), false) {
            self.rotate(1);
        }
        // Counterclockwise rotation is keyboard-only (Ctrl+[ by default).
        if toolbar.is_none() {
            if self.menu_item(ui, t("command.fullscreen"), Some(Command::Fullscreen), self.fullscreen) {
                self.set_fullscreen(!self.fullscreen);
            }
            if self.menu_item(ui, t("command.pin-toolbar"), Some(Command::PinToolbar), self.settings.preferences.show_ribbon) {
                self.toggle_ribbon();
            }
        }
        if !on_toolbar(|l| l.show_info) {
            let showing = if self.focused || self.fullscreen { self.viewer_info } else { self.info };
            if self.menu_item(ui, t("command.info"), Some(Command::Info), showing) {
                self.toggle_info();
            }
        }
        let animated = self.image.as_ref().is_some_and(|d| d.frames.len() > 1);
        let slideshow_label = if self.slideshow { t("menu.slideshow_stop") } else { t("menu.slideshow_start") };
        if self.menu_item(ui, slideshow_label, (!animated).then_some(Command::Play), false) {
            self.slideshow = !self.slideshow;
            self.slide_due = Instant::now()
                + Duration::from_secs(self.settings.preferences.slideshow_seconds as u64);
        }
        if self.menu_item(ui, t("menu.explorer"), None, false) {
            if let Some(p) = &self.review_target() {
                reveal_in_explorer(p);
            }
        }
        ui.separator();
        if self.menu_item(ui, t("command.copy-to-folder"), Some(Command::CopyToFolder), false) {
            self.transfer(transfer::Mode::Copy, self.transfer_targets());
        }
        if self.menu_item(ui, t("command.move-to-folder"), Some(Command::MoveToFolder), false) {
            self.transfer(transfer::Mode::Move, self.transfer_targets());
        }
        ui.separator();
        if self.menu_item(ui, t("menu.export"), Some(Command::Export), false) {
            self.export();
        }
        if self.menu_item(ui, t("command.preferences"), Some(Command::Preferences), false) {
            self.dialogs.open_preferences(&self.settings.preferences);
        }
        if self.menu_item(ui, t("command.help"), Some(Command::Help), false) {
            self.help = true;
        }
    }
    fn help_window(&mut self, ctx: &Context) {
        let mut open = true;
        let mut customize = false;
        egui::Window::new(t("command.help"))
            .id(Id::unique("shortcut-help"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(520.)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(t("help.defaults"))
                        .size(11.)
                        .color(MUTED),
                );
                egui::ScrollArea::vertical()
                    .max_height((ctx.content_rect().height() - 220.).clamp(240., 620.))
                    .show(ui, |ui| {
                        let mut rows: Vec<(&str, Vec<(String, String)>)> = shortcuts::GROUPS
                            .iter()
                            .map(|group| {
                                let entries = shortcuts::COMMANDS
                                    .iter()
                                    .filter(|info| info.group == *group)
                                    .map(|info| {
                                        let keys = self
                                            .keymap
                                            .bindings(info.command)
                                            .iter()
                                            .map(|c| c.label())
                                            .collect::<Vec<_>>()
                                            .join(&format!(" {} ", t("list.or")));
                                        (if keys.is_empty() { "—".into() } else { keys }, info.title().to_owned())
                                    })
                                    .collect();
                                (shortcuts::group_title(group), entries)
                            })
                            .collect();
                        rows.push((
                            t("help.mouse"),
                            [
                                (t("help.mouse_thumbnail"), t("help.mouse_thumbnail_does")),
                                (t("help.mouse_ctrl_thumbnail"), t("help.mouse_ctrl_thumbnail_does")),
                                (t("help.mouse_shift_thumbnail"), t("help.mouse_shift_thumbnail_does")),
                                (t("help.mouse_right_thumbnail"), t("help.mouse_right_thumbnail_does")),
                                (t("help.mouse_photo"), t("help.mouse_photo_does")),
                                (t("help.mouse_wheel"), t("help.mouse_wheel_does")),
                                (t("help.mouse_drag"), t("help.mouse_drag_does")),
                                (t("help.mouse_right"), t("help.mouse_right_does")),
                            ]
                            .iter()
                            .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
                            .collect(),
                        ));
                        rows.push((
                            t("help.search"),
                            {
                                use egui::Key;
                                let key = shortcuts::key_label;
                                [
                                    (key(Key::Enter), "help.search_enter"),
                                    (format!("{}+{}", t("key.alt"), key(Key::Enter)), "help.search_exclude"),
                                    (format!("{} / {}", key(Key::ArrowLeft), key(Key::ArrowRight)), "help.search_walk"),
                                    (format!("{} / {}", key(Key::Backspace), key(Key::Delete)), "help.search_remove"),
                                    (key(Key::Space), "help.search_pause"),
                                    (key(Key::Escape), "help.search_close"),
                                ]
                                .into_iter()
                                .map(|(keys, text)| (keys, t(text).to_owned()))
                                .collect()
                            },
                        ));
                        for (group, entries) in rows {
                            ui.add_space(8.);
                            ui.label(RichText::new(group).strong());
                            egui::Grid::new(("shortcut-help", group))
                                .num_columns(2)
                                .min_col_width(170.)
                                .spacing([22., 4.])
                                .show(ui, |ui| {
                                    for (keys, label) in entries {
                                        ui.label(RichText::new(keys).color(ACCENT));
                                        ui.label(label);
                                        ui.end_row();
                                    }
                                });
                        }
                    });
                ui.add_space(6.);
                ui.separator();
                if ui.button(t("help.customize")).clicked() {
                    customize = true;
                }
            });
        self.help = open && !customize;
        if customize {
            self.shortcut_editor.open(&self.settings.preferences.shortcuts);
        }
    }
    fn canvas(&mut self, root: &mut egui::Ui) {
        let ctx = &root.ctx().clone();
        let background = parse_color(&self.settings.preferences.background);
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(background).inner_margin(0))
            .show(root, |ui| {
                let comparing = self.comparing() && self.current.is_some();
                let other = if self.focused { FolderView::Photo } else { self.folder_view };
                let (area, response) = ui.allocate_exact_size(
                    ui.available_size(),
                    if comparing || other != FolderView::Photo { Sense::hover() } else { Sense::click_and_drag() },
                );
                self.canvas_rect = area;
                match other {
                    FolderView::Statistics => {
                        self.stats_canvas(ui, area);
                        return;
                    }
                    FolderView::Map => {
                        self.map_canvas(ui, area);
                        return;
                    }
                    FolderView::Photo => {}
                }
                if comparing {
                    self.compare_canvas(ui, area);
                    return;
                }
                self.view.update_scale(area.size());
                if let Some(texture) = &self.texture {
                    paint_photo(ui.painter(), texture.id(), area, &self.view);
                    if self.first_painted.is_none() {
                        self.first_painted =
                            Some(self.current_started.elapsed().as_secs_f64() * 1000.);
                    }
                    if self.full_pending {
                        let label = Rect::from_min_size(
                            area.min + egui::vec2(12., 12.),
                            egui::vec2(114., 26.),
                        );
                        ui.painter()
                            .rect_filled(label, 4., Color32::from_black_alpha(180));
                        ui.painter().text(
                            label.center(),
                            egui::Align2::CENTER_CENTER,
                            t("canvas.loading_detail"),
                            FontId::proportional(11.),
                            Color32::LIGHT_GRAY,
                        );
                    }
                } else if self.current.is_none() && self.paths.is_empty() {
                    ui.scope_builder(
                        egui::UiBuilder::new().max_rect(Rect::from_center_size(
                            area.center(),
                            egui::vec2(450., 190.),
                        )),
                        |ui| {
                            ui.vertical_centered(|ui| {
                                ui.add_space(15.);
                                ui.label(RichText::new(t("canvas.welcome")).size(26.));
                                ui.add_space(10.);
                                ui.label(
                                    RichText::new(t("canvas.welcome_hint"))
                                        .color(MUTED),
                                );
                                ui.add_space(22.);
                                ui.horizontal(|ui| {
                                    ui.add_space(85.);
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(t("canvas.open_folder"))
                                                    .color(Color32::BLACK),
                                            )
                                            .fill(ACCENT),
                                        )
                                        .clicked()
                                    {
                                        self.open_dialog(true)
                                    }
                                    if ui.button(t("canvas.choose_images")).clicked() {
                                        self.open_dialog(false)
                                    }
                                });
                                ui.add_space(20.);
                                ui.label(
                                    RichText::new(
                                        "JPEG · RAW · TIFF · PNG · GIF · HEIC · WebP · AVIF",
                                    )
                                    .size(11.)
                                    .color(MUTED),
                                );
                            });
                        },
                    );
                } else if self.visible.is_empty() && !self.paths.is_empty() && self.filter.active() {
                    self.no_match(ui, area);
                } else {
                    ui.painter().text(
                        area.center(),
                        egui::Align2::CENTER_CENTER,
                        if self.error.is_empty() {
                            t("canvas.loading")
                        } else {
                            &self.error
                        },
                        FontId::proportional(14.),
                        MUTED,
                    );
                }
                if response.dragged() {
                    self.view.pan += ctx.input(|i| i.pointer.delta());
                    self.view.clamp(area.size());
                    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                }
                if response.hovered() {
                    let delta = ctx.input(|i| i.smooth_scroll_delta.y);
                    if delta.abs() > 0.1 {
                        let pointer = ctx
                            .input(|i| i.pointer.hover_pos())
                            .unwrap_or(area.center());
                        self.view
                            .set_zoom(self.view.zoom * (delta * 0.002).exp(), area, pointer);
                    }
                    // Like ImageGlass: double-click shows actual pixels where you
                    // click; after any zoom it returns to the whole photo.
                    // Fullscreen stays on F / F11 and the window's own title bar.
                    if response.double_clicked() {
                        let pointer = ctx
                            .input(|i| i.pointer.interact_pos())
                            .unwrap_or(area.center());
                        self.toggle_zoom_at(area, pointer);
                    }
                }
                response.context_menu(|ui| {
                    ui.set_min_width(250.);
                    self.photo_menu(ui, None)
                });
            });
    }
    /// Nothing matches the filter: say so, and offer the ways out. Besides
    /// switching the filter off, each rule that alone holds photos back can
    /// be paused, with the number of photos that would bring.
    fn no_match(&mut self, ui: &mut egui::Ui, area: Rect) {
        let reading = self.meta_done < self.meta_total;
        let hints: Vec<(usize, usize)> = self.fui.hints.iter().take(3).copied().collect();
        let mut switch_off = false;
        let mut pause = None;
        let height = 110. + 36. * hints.len() as f32;
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(Rect::from_center_size(area.center(), egui::vec2(480., height))),
            |ui| {
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new(if reading { t("filter.empty.reading") } else { t("filter.empty.title") }).size(18.),
                    );
                    ui.add_space(2.);
                    ui.label(RichText::new(self.count_text()).color(MUTED));
                    ui.add_space(12.);
                    if ui
                        .button(self.hint(t("filter.turn_off"), Command::FilterToggle))
                        .clicked()
                    {
                        switch_off = true;
                    }
                    for (index, count) in &hints {
                        let Some(rule) = self.filter.rules.get(*index) else {
                            continue;
                        };
                        let label = tf(
                            "filter.empty.pause",
                            &[("rule", &rule.describe()), ("photos", &tn("filter.photos", *count))],
                        );
                        if ui.button(label).clicked() {
                            pause = Some(*index);
                        }
                    }
                });
            },
        );
        if switch_off {
            self.toggle_filter();
        } else if let Some(index) = pause {
            self.edit_filter(|filter| filter.rules[index].paused = true);
        }
    }
    /// Preferences were saved or imported: bring what depends on them up to date.
    fn preferences_changed(&mut self) {
        crate::decode::RAW_DEVELOP.store(self.settings.preferences.raw_develop, Ordering::Relaxed);
        self.keymap = Keymap::new(&self.settings.preferences.shortcuts);
        lang::set_language(&self.settings.preferences.language, lang::directory().as_deref());
        lang::set_formats(&self.settings.preferences.date_format, &self.settings.preferences.number_format);
        if self.focused || self.fullscreen {
            self.view.sizing = self.preferred_sizing();
        }
    }
    fn actions(&mut self) {
        for action in self.dialogs.show(&self.ctx) {
            match action {
                Action::SavePreferences(mut prefs) => {
                    // Shortcuts are edited (and saved) in their own window; the
                    // filter bar is shown and hidden from the toolbar.
                    prefs.shortcuts = self.settings.preferences.shortcuts.clone();
                    prefs.show_filter_bar = self.settings.preferences.show_filter_bar;
                    prefs.gps_markers = self.settings.preferences.gps_markers;
                    let reading_files = !self.settings.preferences.write_xmp && prefs.write_xmp;
                    self.settings.preferences = prefs;
                    self.preferences_changed();
                    self.save_settings();
                    if reading_files {
                        self.import_file_reviews();
                    }
                }
                Action::EditShortcuts => {
                    self.shortcut_editor
                        .open(&self.settings.preferences.shortcuts);
                }
                Action::OpenLicenses => {
                    let folder = std::env::current_exe()
                        .ok()
                        .and_then(|exe| exe.parent().map(|dir| dir.join("licenses")))
                        .filter(|dir| dir.is_dir());
                    match folder {
                        Some(folder) => {
                            let _ = std::process::Command::new("explorer.exe").arg(folder).spawn();
                        }
                        None => self.notice(t("notice.licenses")),
                    }
                }
                Action::ExportSettings => self.export_file(true),
                Action::ImportSettings => {
                    let reading_files = !self.settings.preferences.write_xmp;
                    self.import_file(true);
                    if reading_files && self.settings.preferences.write_xmp {
                        self.import_file_reviews();
                    }
                }
                Action::SetupDefaults => match platform::register_default_viewer() {
                    Ok(()) => {
                        if let Err(e) = platform::open_default_apps() {
                            self.notice(e)
                        }
                    }
                    Err(e) => self.notice(e),
                },
            }
        }
    }
    /// Maximize the starting window if it was maximized last time, and show it
    /// once it has drawn at its final size.
    fn finish_startup(&mut self, ctx: &Context) {
        let Some(startup) = &mut self.startup else {
            return;
        };
        let began = *startup.began.get_or_insert_with(Instant::now);
        if startup.maximize && !startup.asked {
            startup.asked = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
        }
        let at_final_size =
            !startup.maximize || ctx.input(|i| i.viewport().maximized) == Some(true);
        if at_final_size {
            startup.frames += 1;
        }
        if startup.frames >= STARTUP_FRAMES || began.elapsed() > STARTUP_LIMIT {
            self.startup = None;
        } else {
            // Nothing else may ask for the next frame while nothing is on screen.
            ctx.request_repaint();
        }
    }
    /// Remember how the window is shown so the next start can restore it.
    fn track_window(&mut self, ctx: &Context) {
        // Until the start is over the window is not yet as the last session left it.
        if self.startup.is_some() {
            return;
        }
        let (minimized, maximized, fullscreen, inner, outer, native) = ctx.input(|i| {
            let v = i.viewport();
            (v.minimized, v.maximized, v.fullscreen, v.inner_rect, v.outer_rect, v.native_pixels_per_point)
        });
        if minimized.unwrap_or(false) || fullscreen.unwrap_or(self.fullscreen) {
            return;
        }
        let scale = native.unwrap_or_else(|| ctx.pixels_per_point());
        if let Some(maximized) = maximized {
            self.window_maximized = maximized;
        }
        if !self.window_maximized {
            if let Some(inner) = inner {
                self.window_normal_size = Some(inner.size());
            }
            if let Some(outer) = outer {
                self.window_normal_position = Some([outer.min.x * scale, outer.min.y * scale]);
                self.window_scale = scale;
            }
        }
    }
    fn render(&mut self, root: &mut egui::Ui) {
        let ctx = &root.ctx().clone();
        self.poll();
        self.finish_startup(ctx);
        self.track_window(ctx);
        // Previews are decoded for the screen size, not a fixed 1920 pixels.
        let screen = ctx.content_rect().size() * ctx.pixels_per_point();
        self.loader
            .set_display_edge(screen.x.max(screen.y).round() as u32);
        self.capture_before(ctx);
        self.keyboard();
        if let Some(lines) = ctx.input(|i| {
            i.raw.events.iter().rev().find_map(|e| match e {
                egui::Event::MouseWheel { unit, .. } => Some(*unit == egui::MouseWheelUnit::Line),
                _ => None,
            })
        }) {
            self.wheel_in_lines = lines;
        }
        let dropped: Vec<_> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        if !dropped.is_empty() {
            self.open_paths(dropped, true);
        }
        let pointer = ctx.input(|i| i.pointer.hover_pos());
        if pointer != self.last_pointer {
            self.last_pointer = pointer;
            self.pointer_at = Instant::now();
        }
        let focused = self.focused || self.fullscreen;
        let bar_shown = !focused && !self.distraction && self.settings.preferences.show_filter_bar;
        self.filmstrip_rect = None;
        if !focused {
            self.top_bar(root);
            if !self.distraction {
                if bar_shown {
                    self.filter_bar(root);
                }
                self.filmstrip(root);
            }
        }
        if !bar_shown {
            // A chip's editor and the presets menu belong to the bar.
            self.fui.chip_rects.clear();
            if self.fui.presets_open {
                self.close_presets();
            }
            if self.fui.editing.is_some() && !self.fui.palette_open {
                self.finish_editing();
            }
        }
        if if focused {
            self.viewer_info
        } else {
            self.info && !self.distraction
        } {
            self.sidebar(root);
        }
        self.canvas(root);
        self.filmstrip_edge(ctx);
        if focused {
            self.photo_island(ctx);
        } else {
            self.chrome.hide();
            self.chrome_rect = None;
            self.chrome_more_rect = None;
            self.chrome_menu_open = false;
        }
        self.rule_editor_popup(ctx);
        self.presets_menu(ctx);
        self.palette(ctx);
        self.import_dialog(ctx);
        if Instant::now() < self.message_until {
            egui::Area::new(Id::unique("feedback"))
                .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0., -28.))
                .order(egui::Order::Tooltip)
                .show(ctx, |ui| {
                    egui::Frame::popup(ui.style())
                        .inner_margin(10)
                        .show(ui, |ui| {
                            ui.label(&self.message);
                        });
                });
        }
        self.actions();
        match self.shortcut_editor.show(ctx) {
            EditorResult::Save(overrides) => {
                self.settings.preferences.shortcuts = overrides;
                self.keymap = Keymap::new(&self.settings.preferences.shortcuts);
                self.save_settings();
            }
            EditorResult::Open | EditorResult::Close => {}
        }
        if self.help {
            self.help_window(ctx);
        }
        if self.fullscreen
            && self.pointer_at.elapsed() > Duration::from_secs(2)
            && !self.dialogs.busy()
            && !self.fui.palette_open
            && !self.chrome_menu_open
            && !egui::Popup::is_any_open(ctx)
            && !self
                .chrome_rect
                .is_some_and(|r| pointer.is_some_and(|p| r.contains(p)))
        {
            ctx.set_cursor_icon(egui::CursorIcon::None);
        }
        self.capture_after(ctx);
        if let Some(measurement) = self.measurement.as_mut() {
            measurement.frame(ctx, self.stage, self.image.as_deref());
        }
        let delay = if self
            .image
            .as_ref()
            .is_some_and(|d| d.frames.len() > 1 && !self.movie_paused)
        {
            Duration::from_millis(10)
        } else if self.preview_due.is_some()
            || self.current.is_some() && self.image.is_none()
            || self.capture.is_some()
            || self.measurement.is_some()
        {
            Duration::from_millis(8)
        } else {
            Duration::from_millis(100)
        };
        ctx.request_repaint_after(delay);
    }
}
impl eframe::App for PhotoApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.render(ui)
    }
    /// Verification screenshots can show a pointer resting on a control.
    fn raw_input_hook(&mut self, _ctx: &Context, raw_input: &mut egui::RawInput) {
        if let Some(offset) = self.capture.as_ref().and_then(|capture| capture.hover_editor) {
            if let Some(icon) = self.fui.done_icon {
                raw_input
                    .events
                    .push(egui::Event::PointerMoved(icon.center() + egui::vec2(offset, 0.)));
            }
        }
    }
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Some(size) = self.window_normal_size {
            self.settings.window_size = [size.x, size.y];
        }
        self.settings.window_position = self.window_normal_position;
        self.settings.window_maximized = self.window_maximized;
        self.settings.window_scale = self.window_scale;
        self.save_settings();
        self.meta_token.fetch_add(1, Ordering::Relaxed);
    }
}

/// The histogram's three channels as heights from 0 to 1.
///
/// Neighbouring levels are averaged a little: 8-bit processing (a tone curve,
/// a colour-profile conversion) leaves every other level nearly empty, which
/// would draw as a comb instead of a curve. Heights use a square-root scale
/// so small amounts stay visible, relative to the fullest level apart from
/// pure black and pure white: clipped shadows or highlights then show as a
/// full-height spike at the edge without flattening everything else.
fn histogram_curves(histogram: &[[u32; 256]; 3]) -> [[f32; 256]; 3] {
    let mut smooth = [[0f32; 256]; 3];
    for (channel, counts) in histogram.iter().enumerate() {
        for level in 0..256usize {
            let before = counts[level.saturating_sub(1)] as f32;
            let after = counts[(level + 1).min(255)] as f32;
            smooth[channel][level] = (before + 2. * counts[level] as f32 + after) / 4.;
        }
    }
    let fullest = |levels: std::ops::Range<usize>| {
        smooth
            .iter()
            .flat_map(|channel| channel[levels.clone()].iter().copied())
            .fold(0f32, f32::max)
    };
    let mut reference = fullest(2..254);
    if reference <= 0. {
        reference = fullest(0..256);
    }
    let reference = reference.max(1.);
    let mut curves = [[0f32; 256]; 3];
    for channel in 0..3 {
        for level in 0..256 {
            curves[channel][level] = (smooth[channel][level] / reference).min(1.).sqrt();
        }
    }
    curves
}

/// Open Explorer with `path` selected.
fn reveal_in_explorer(path: &Path) {
    let _ = std::process::Command::new("explorer.exe").arg("/select,").arg(path).spawn();
}
fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
fn elide(value: &str, count: usize) -> String {
    if value.chars().count() > count {
        format!("{}…", value.chars().take(count - 1).collect::<String>())
    } else {
        value.into()
    }
}

#[derive(Clone, Copy)]
enum IslandIcon {
    Back,
    Previous,
    Next,
    Minus,
    Plus,
    Rotate,
    Info,
    Fullscreen(bool),
    Pin,
    Play(bool),
    Folder,
    Filter,
    ChevronDown,
    Dots,
    Check,
    Trash,
    Pencil,
    /// Two photos side by side.
    Compare,
    /// Arrows both ways: the select and the candidate change places.
    Swap,
    /// An arrow into the left frame: the candidate becomes the select.
    MakeSelect,
    /// A lock, closed while zoom and position are linked.
    Link(bool),
    /// Three bars: statistics.
    Chart,
    /// A map pin.
    MapPin,
}

fn island_control(
    ui: &mut egui::Ui,
    key: &str,
    width: f32,
    enabled: bool,
    selected: bool,
    label: &str,
) -> egui::Response {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 28.), Sense::hover());
    let response = if enabled && ui.layout().main_wrap {
        // In a wrapping row (the filter bar) the nested scope below would
        // take the rest of the row and push later controls off its line.
        ui.interact(rect, ui.make_persistent_id(key), Sense::click())
    } else {
        ui.add_enabled_ui(enabled, |ui| {
            ui.interact(rect, ui.make_persistent_id(key), Sense::click())
        })
        .inner
    };
    let fill = if selected {
        translucent(213, 160, 121, 40)
    } else if response.is_pointer_button_down_on() {
        white_alpha(30)
    } else if response.hovered() {
        white_alpha(18)
    } else {
        Color32::TRANSPARENT
    };
    round_fill(ui.painter(), rect, fill);
    if response.has_focus() {
        if rect.width() - rect.height() < 0.5 {
            ui.painter()
                .circle_stroke(rect.center(), rect.height() / 2. - 0.5, Stroke::new(1.0_f32, ACCENT));
        } else {
            ui.painter().rect_stroke(
                rect,
                14.,
                Stroke::new(1.0_f32, ACCENT),
                egui::StrokeKind::Inside,
            );
        }
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    response
}
/// A fully rounded hover or selection background: a circle for a square
/// control, a pill otherwise.
///
/// A square drawn as a rect whose corner radius is half its side can leave
/// near-duplicate vertices where the corner arcs meet (epaint 0.31). At some
/// window positions and display scales those form a sliver triangle that
/// shows as a bright 1-pixel line across the circle, so squares are drawn as
/// true circles.
fn round_fill(painter: &egui::Painter, rect: Rect, fill: Color32) {
    if fill != Color32::TRANSPARENT {
        painter.add(round_shape(rect, fill));
    }
}
fn round_shape(rect: Rect, fill: Color32) -> egui::Shape {
    if rect.width() - rect.height() < 0.5 {
        egui::Shape::circle_filled(rect.center(), rect.height() / 2., fill)
    } else {
        egui::Shape::rect_filled(rect, rect.height() / 2., fill)
    }
}
fn island_text(
    ui: &mut egui::Ui,
    key: &str,
    text: &str,
    width: f32,
    selected: bool,
) -> egui::Response {
    // `width` suits the English label; a longer translation gets the room it needs.
    let needed = ui
        .painter()
        .layout_no_wrap(text.to_owned(), FontId::proportional(12.), Color32::WHITE)
        .size()
        .x
        + 14.;
    let response = island_control(ui, key, width.max(needed), true, selected, text);
    ui.painter().text(
        response.rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        FontId::proportional(12.),
        if selected {
            ACCENT
        } else {
            Color32::from_rgb(220, 224, 231)
        },
    );
    response
}
fn island_icon(
    ui: &mut egui::Ui,
    key: &str,
    icon: IslandIcon,
    tooltip: &str,
    enabled: bool,
    selected: bool,
) -> egui::Response {
    let response = island_control(ui, key, 28., enabled, selected, tooltip);
    let center = response.rect.center();
    let color = if !enabled {
        Color32::from_rgb(80, 85, 94)
    } else if selected {
        ACCENT
    } else {
        Color32::from_rgb(220, 224, 231)
    };
    paint_icon(ui.painter(), center, icon, color);
    response
        .on_hover_text(tooltip)
        .on_disabled_hover_text(tooltip)
}
/// The toolbar's line icons, about 14 points across, centred on `center`.
fn paint_icon(p: &egui::Painter, center: Pos2, icon: IslandIcon, color: Color32) {
    let stroke = Stroke::new(1.5_f32, color);
    let line = |a: Vec2, b: Vec2| {
        p.line_segment([center + a, center + b], stroke);
    };
    match icon {
        IslandIcon::Folder => {
            p.add(egui::Shape::closed_line(
                vec![
                    center + egui::vec2(-6.5, -4.5),
                    center + egui::vec2(-2., -4.5),
                    center + egui::vec2(-0.5, -3.),
                    center + egui::vec2(6.5, -3.),
                    center + egui::vec2(6.5, 5.),
                    center + egui::vec2(-6.5, 5.),
                ],
                stroke,
            ));
            line(egui::vec2(-6.5, -0.5), egui::vec2(6.5, -0.5));
        }
        IslandIcon::Filter => {
            p.add(egui::Shape::closed_line(
                vec![
                    center + egui::vec2(-6.5, -5.),
                    center + egui::vec2(6.5, -5.),
                    center + egui::vec2(1.5, 0.5),
                    center + egui::vec2(1.5, 5.5),
                    center + egui::vec2(-1.5, 4.),
                    center + egui::vec2(-1.5, 0.5),
                ],
                stroke,
            ));
        }
        IslandIcon::ChevronDown => {
            let small = Stroke::new(1.3_f32, color);
            p.line_segment([center + egui::vec2(-3.5, -1.5), center + egui::vec2(0., 2.)], small);
            p.line_segment([center + egui::vec2(0., 2.), center + egui::vec2(3.5, -1.5)], small);
        }
        IslandIcon::Dots => {
            for x in [-5., 0., 5.] {
                p.circle_filled(center + egui::vec2(x, 0.), 1.5, color);
            }
        }
        IslandIcon::Compare => {
            for x in [-3.6_f32, 3.6] {
                p.rect_stroke(
                    Rect::from_center_size(center + egui::vec2(x, 0.), egui::vec2(5.6, 10.)),
                    1.,
                    stroke,
                    egui::StrokeKind::Middle,
                );
            }
        }
        IslandIcon::Chart => {
            for (x, height) in [(-4.5_f32, 5.), (0., 10.), (4.5, 7.)] {
                p.rect_filled(
                    Rect::from_min_max(center + egui::vec2(x - 1.4, 5.5 - height), center + egui::vec2(x + 1.4, 5.5)),
                    0.5,
                    color,
                );
            }
        }
        IslandIcon::MapPin => {
            p.circle_stroke(center + egui::vec2(0., -2.), 4., stroke);
            p.circle_filled(center + egui::vec2(0., -2.), 1.3, color);
            line(egui::vec2(-3.2, 0.5), egui::vec2(0., 6.));
            line(egui::vec2(3.2, 0.5), egui::vec2(0., 6.));
        }
        IslandIcon::Swap => {
            line(egui::vec2(-6., -2.5), egui::vec2(6., -2.5));
            line(egui::vec2(6., -2.5), egui::vec2(3., -5.5));
            line(egui::vec2(6., 2.5), egui::vec2(-6., 2.5));
            line(egui::vec2(-6., 2.5), egui::vec2(-3., 5.5));
        }
        IslandIcon::MakeSelect => {
            p.rect_stroke(
                Rect::from_center_size(center + egui::vec2(-3.5, 0.), egui::vec2(6., 11.)),
                1.,
                stroke,
                egui::StrokeKind::Middle,
            );
            line(egui::vec2(6.5, 0.), egui::vec2(-2., 0.));
            line(egui::vec2(-2., 0.), egui::vec2(1., -3.));
            line(egui::vec2(-2., 0.), egui::vec2(1., 3.));
        }
        IslandIcon::Link(locked) => {
            p.rect_stroke(
                Rect::from_center_size(center + egui::vec2(0., 2.5), egui::vec2(10., 7.)),
                1.5,
                stroke,
                egui::StrokeKind::Middle,
            );
            // The shackle: closed on both sides, or lifted and open on the right.
            let lift = if locked { 0. } else { 2. };
            let top = -6.5 - lift;
            p.add(egui::Shape::line(
                vec![
                    center + egui::vec2(-3., -1.),
                    center + egui::vec2(-3., top + 2.),
                    center + egui::vec2(-1.5, top),
                    center + egui::vec2(1.5, top),
                    center + egui::vec2(3., top + 2.),
                    center + egui::vec2(3., if locked { -1. } else { top + 3.5 }),
                ],
                stroke,
            ));
        }
        IslandIcon::Check => {
            line(egui::vec2(-5., 0.5), egui::vec2(-1.5, 4.));
            line(egui::vec2(-1.5, 4.), egui::vec2(5., -3.5));
        }
        IslandIcon::Pencil => {
            p.add(egui::Shape::closed_line(
                vec![
                    center + egui::vec2(-5.5, 5.5),
                    center + egui::vec2(-4.5, 2.),
                    center + egui::vec2(2.5, -5.),
                    center + egui::vec2(5., -2.5),
                    center + egui::vec2(-2., 4.5),
                ],
                stroke,
            ));
            line(egui::vec2(0.5, -3.), egui::vec2(3., -0.5));
        }
        IslandIcon::Trash => {
            line(egui::vec2(-5.5, -3.5), egui::vec2(5.5, -3.5));
            line(egui::vec2(-2., -3.5), egui::vec2(-2., -5.5));
            line(egui::vec2(-2., -5.5), egui::vec2(2., -5.5));
            line(egui::vec2(2., -5.5), egui::vec2(2., -3.5));
            p.add(egui::Shape::line(
                vec![
                    center + egui::vec2(-4., -3.5),
                    center + egui::vec2(-3.2, 5.5),
                    center + egui::vec2(3.2, 5.5),
                    center + egui::vec2(4., -3.5),
                ],
                stroke,
            ));
            line(egui::vec2(0., -1.), egui::vec2(0., 3.));
        }
        IslandIcon::Previous | IslandIcon::Next | IslandIcon::Back => {
            let direction = if matches!(icon, IslandIcon::Next) {
                -1.
            } else {
                1.
            };
            line(
                egui::vec2(2., -5.) * direction,
                egui::vec2(-3., 0.) * direction,
            );
            line(
                egui::vec2(-3., 0.) * direction,
                egui::vec2(2., 5.) * direction,
            );
            if matches!(icon, IslandIcon::Back) {
                line(egui::vec2(-3., 0.), egui::vec2(6., 0.));
            }
        }
        IslandIcon::Minus | IslandIcon::Plus => {
            line(egui::vec2(-4., 0.), egui::vec2(4., 0.));
            if matches!(icon, IslandIcon::Plus) {
                line(egui::vec2(0., -4.), egui::vec2(0., 4.));
            }
        }
        IslandIcon::Info => {
            p.circle_stroke(center, 6.5, stroke);
            p.circle_filled(center + egui::vec2(0., -3.), 0.8, color);
            line(egui::vec2(0., -0.5), egui::vec2(0., 3.5));
        }
        IslandIcon::Fullscreen(active) => {
            for (x, y) in [(-1., -1.), (1., -1.), (-1., 1.), (1., 1.)] {
                let edge = if active { 3. } else { 6. };
                let other = if active { 6. } else { 3. };
                line(
                    egui::vec2(x * other, y * edge),
                    egui::vec2(x * edge, y * edge),
                );
                line(
                    egui::vec2(x * edge, y * edge),
                    egui::vec2(x * edge, y * other),
                );
            }
        }
        IslandIcon::Rotate => {
            // Clockwise ↻: the arc runs from just above 3 o'clock round to
            // 12 o'clock, leaving the top-right quadrant open. A filled head
            // sits on the arc end and points along its clockwise tangent.
            let (start, end) = (-15f32.to_radians(), 270f32.to_radians());
            let o = center + egui::vec2(-0.5, 0.8);
            let radius = 6.;
            let points = (0..=32)
                .map(|i| {
                    let a = start + (end - start) * i as f32 / 32.;
                    o + egui::vec2(a.cos(), a.sin()) * radius
                })
                .collect();
            p.add(egui::Shape::line(points, stroke));
            let tip = o + egui::vec2(0., -radius);
            p.add(egui::Shape::convex_polygon(
                vec![
                    tip + egui::vec2(-1., -3.2),
                    tip + egui::vec2(3.6, 0.),
                    tip + egui::vec2(-1., 3.2),
                ],
                color,
                Stroke::NONE,
            ));
        }
        IslandIcon::Pin => {
            line(egui::vec2(-4., -5.), egui::vec2(4., -5.));
            line(egui::vec2(-2., -5.), egui::vec2(-2., 0.));
            line(egui::vec2(2., -5.), egui::vec2(2., 0.));
            line(egui::vec2(-2., 0.), egui::vec2(-5., 3.));
            line(egui::vec2(2., 0.), egui::vec2(5., 3.));
            line(egui::vec2(-5., 3.), egui::vec2(5., 3.));
            line(egui::vec2(0., 3.), egui::vec2(0., 7.));
        }
        IslandIcon::Play(paused) => {
            if paused {
                p.add(egui::Shape::convex_polygon(
                    vec![
                        center + egui::vec2(-3., -5.),
                        center + egui::vec2(5., 0.),
                        center + egui::vec2(-3., 5.),
                    ],
                    color,
                    Stroke::NONE,
                ));
            } else {
                line(egui::vec2(-2.5, -5.), egui::vec2(-2.5, 5.));
                line(egui::vec2(2.5, -5.), egui::vec2(2.5, 5.));
            }
        }
    }
}
/// A toolbar button with an optional leading icon, a label, and an optional
/// menu chevron, sized to its text (capped at `max_text` points).
fn bar_chip(
    ui: &mut egui::Ui,
    key: &str,
    icon: Option<IslandIcon>,
    text: &str,
    chevron: bool,
    selected: bool,
    max_text: f32,
) -> egui::Response {
    let color = if selected {
        ACCENT
    } else {
        Color32::from_rgb(220, 224, 231)
    };
    let galley = ui.painter().layout(
        text.to_owned(),
        FontId::proportional(12.),
        color,
        max_text,
    );
    let text_width = galley.size().x.min(max_text);
    let width = 10.
        + if icon.is_some() { 20. } else { 0. }
        + text_width
        + if chevron { 16. } else { 0. }
        + 10.;
    let response = island_control(ui, key, width, true, selected, text);
    let rect = response.rect;
    let mut x = rect.left() + 10.;
    if let Some(icon) = icon {
        paint_icon(ui.painter(), egui::pos2(x + 8., rect.center().y), icon, color);
        x += 20.;
    }
    // Long names are elided to one line within `max_text`.
    let elided = if galley.size().x > max_text || galley.rows.len() > 1 {
        let mut job = egui::text::LayoutJob::simple_singleline(
            text.to_owned(),
            FontId::proportional(12.),
            color,
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width(max_text);
        ui.painter().layout_job(job)
    } else {
        galley
    };
    ui.painter().galley(
        egui::pos2(x, rect.center().y - elided.size().y / 2.),
        elided,
        color,
    );
    if chevron {
        paint_icon(
            ui.painter(),
            egui::pos2(rect.right() - 16., rect.center().y),
            IslandIcon::ChevronDown,
            color,
        );
    }
    response
}
/// A one-line text field with the app's padding. Every text field starts here.
fn text_field(text: &mut dyn egui::TextBuffer) -> egui::TextEdit<'_> {
    egui::TextEdit::singleline(text).margin(egui::Margin::symmetric(4, 2))
}
/// The side of a panel that borders the rest of the window.
#[derive(Clone, Copy)]
enum PanelEdge {
    Left,
    Top,
    Bottom,
}
/// A panel's padding: `x` at the sides, `y` above and below. egui draws the
/// line along a panel's bordering edge in a point of its own, which comes out
/// of the panel's size, so that side is padded one point less.
fn panel_padding(x: i8, y: i8, edge: PanelEdge) -> egui::Margin {
    let mut margin = egui::Margin::symmetric(x, y);
    match edge {
        PanelEdge::Left => margin.left -= 1,
        PanelEdge::Top => margin.top -= 1,
        PanelEdge::Bottom => margin.bottom -= 1,
    }
    margin
}
/// A menu under a toolbar control. It is at least as wide as the control,
/// stays open while `id` is open in egui's popup memory (see
/// `egui::Popup::toggle_id`), and closes on any click.
fn popup_below<R>(
    id: Id,
    response: &egui::Response,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<R> {
    egui::Popup::from_response(response)
        .layout(egui::Layout::top_down_justified(egui::Align::LEFT))
        .open_memory(None)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClick)
        .id(id)
        .align(egui::RectAlign::BOTTOM_START)
        .width(response.rect.width())
        .show(|ui| {
            ui.set_min_width(ui.available_width());
            add_contents(ui)
        })
        .map(|shown| shown.inner)
}
/// Menu look for the top bar's popups: frameless entries and menu spacing.
fn popup_style(ui: &mut egui::Ui) {
    ui.set_min_width(250.);
    ui.spacing_mut().item_spacing = egui::vec2(8., 6.);
    ui.spacing_mut().button_padding = egui::vec2(10., 6.);
    ui.style_mut().visuals.button_frame = false;
}
fn island_separator(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(9., 28.), Sense::hover());
    ui.painter().line_segment(
        [
            rect.center() - egui::vec2(0., 8.),
            rect.center() + egui::vec2(0., 8.),
        ],
        Stroke::new(1.0_f32, white_alpha(25)),
    );
}
fn color_image(pixels: &[u8], width: u32, height: u32) -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied([width as usize, height as usize], pixels)
}
fn parse_color(value: &str) -> Color32 {
    u32::from_str_radix(value.trim_start_matches('#'), 16)
        .map(|v| Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
        .unwrap_or(Color32::from_rgb(18, 20, 22))
}
/// A five-pointed star. It is concave, so it is filled as a triangle fan from
/// its centre (a convex-polygon fill would bulge its inner corners outward),
/// with a hairline outline to anti-alias the edges.
fn paint_star(painter: &egui::Painter, center: Pos2, radius: f32, color: Color32) {
    let points: Vec<Pos2> = (0..10)
        .map(|i| {
            let angle = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.;
            center
                + egui::vec2(angle.cos(), angle.sin())
                    * if i % 2 == 0 { radius } else { radius * 0.42 }
        })
        .collect();
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(center, color);
    for point in &points {
        mesh.colored_vertex(*point, color);
    }
    for i in 0..10u32 {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % 10);
    }
    painter.add(egui::Shape::mesh(mesh));
    let hairline = 0.8 / painter.ctx().pixels_per_point();
    painter.add(egui::Shape::closed_line(points, Stroke::new(hairline, color)));
}
/// Flag marker `height` points tall, centred on `center` like a star of the
/// same height: a flag for picks, a cross for rejects.
/// A solid map pin on a dark rounded square, readable on bright and dark photos.
fn paint_gps_badge(painter: &egui::Painter, rect: Rect) {
    painter.rect_filled(rect, 4., Color32::from_black_alpha(170));
    // A teardrop: the head's circle and the two tangents that meet at the tip.
    let scale = rect.height() / 16.;
    let head = rect.center() + egui::vec2(0., -1.6 * scale);
    let radius = 3.7 * scale;
    let tip = rect.center() + egui::vec2(0., 5.6 * scale);
    let spread = (radius / (tip.y - head.y)).acos();
    let down = std::f32::consts::FRAC_PI_2;
    let steps = 20;
    let mut points = vec![tip];
    for step in 0..=steps {
        let angle = down + spread + (std::f32::consts::TAU - 2. * spread) * step as f32 / steps as f32;
        points.push(head + radius * egui::vec2(angle.cos(), angle.sin()));
    }
    painter.add(egui::Shape::convex_polygon(points, Color32::from_rgb(236, 230, 222), Stroke::NONE));
    painter.circle_filled(head, 1.45 * scale, Color32::from_rgb(40, 40, 42));
}
fn paint_flag(painter: &egui::Painter, center: Pos2, flag: &str, height: f32, color: Color32) {
    let h = height / 2.;
    match flag {
        "pick" => {
            let pole = -h * 0.6;
            let stroke = Stroke::new((height / 7.).max(1.1), color);
            painter.line_segment(
                [center + egui::vec2(pole, -h), center + egui::vec2(pole, h)],
                stroke,
            );
            painter.add(egui::Shape::convex_polygon(
                vec![
                    center + egui::vec2(pole, -h),
                    center + egui::vec2(h * 0.95, -h * 0.4),
                    center + egui::vec2(pole, h * 0.2),
                ],
                color,
                Stroke::NONE,
            ));
        }
        "reject" => {
            let r = h * 0.78;
            let stroke = Stroke::new((height / 6.).max(1.4), color);
            painter.line_segment([center + egui::vec2(-r, -r), center + egui::vec2(r, r)], stroke);
            painter.line_segment([center + egui::vec2(-r, r), center + egui::vec2(r, -r)], stroke);
        }
        // Unflagged: the pick flag's outline, as in Lightroom's filter bar.
        "none" => {
            let pole = -h * 0.6;
            let stroke = Stroke::new((height / 9.).max(1.1), color);
            painter.line_segment(
                [center + egui::vec2(pole, -h), center + egui::vec2(pole, h)],
                stroke,
            );
            painter.add(egui::Shape::closed_line(
                vec![
                    center + egui::vec2(pole, -h),
                    center + egui::vec2(h * 0.95, -h * 0.4),
                    center + egui::vec2(pole, h * 0.2),
                ],
                stroke,
            ));
        }
        _ => {}
    }
}
/// A rounded chip with its label and, inside the same bubble, a × to remove
/// it. Returns the body (click to change) and the × responses.
fn chip_with_close(
    ui: &mut egui::Ui,
    key: &str,
    text: &str,
    height: f32,
    max_text: f32,
    selected: bool,
) -> (egui::Response, egui::Response) {
    let color = if selected {
        ACCENT
    } else {
        Color32::from_rgb(220, 224, 231)
    };
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), FontId::proportional(12.), color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_text);
    let galley = ui.painter().layout_job(job);
    let close_width = 22.;
    let size = egui::vec2(12. + galley.size().x + 4. + close_width, height);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let close_rect = Rect::from_min_max(egui::pos2(rect.right() - close_width - 2., rect.top()), rect.right_bottom());
    let body_rect = Rect::from_min_max(rect.min, egui::pos2(close_rect.left(), rect.bottom()));
    let body = ui.interact(body_rect, ui.make_persistent_id((key, "body")), Sense::click());
    let close = ui.interact(close_rect, ui.make_persistent_id((key, "close")), Sense::click());
    let fill = if selected {
        translucent(213, 160, 121, if body.hovered() { 60 } else { 40 })
    } else if body.hovered() {
        white_alpha(26)
    } else {
        white_alpha(14)
    };
    let radius = height / 2.;
    ui.painter().rect_filled(rect, radius, fill);
    ui.painter().galley(
        egui::pos2(rect.left() + 12., rect.center().y - galley.size().y / 2.),
        galley,
        color,
    );
    let mark = egui::pos2(close_rect.center().x - 2., close_rect.center().y);
    if close.hovered() {
        ui.painter().circle_filled(mark, 8., white_alpha(28));
    }
    let stroke = Stroke::new(1.3_f32, color);
    for (a, b) in [((-3., -3.), (3., 3.)), ((-3., 3.), (3., -3.))] {
        ui.painter().line_segment(
            [mark + egui::vec2(a.0, a.1), mark + egui::vec2(b.0, b.1)],
            stroke,
        );
    }
    let close = close.on_hover_text(t("filter.remove"));
    (body, close)
}
fn paint_photo(painter: &egui::Painter, texture: egui::TextureId, area: Rect, view: &View) {
    let mut mesh = egui::Mesh::with_texture(texture);
    let w = view.original[0] as f32 * view.zoom * 0.5;
    let h = view.original[1] as f32 * view.zoom * 0.5;
    let center = area.center() + view.pan;
    for (offset, uv) in [
        (egui::vec2(-w, -h), egui::pos2(0., 0.)),
        (egui::vec2(w, -h), egui::pos2(1., 0.)),
        (egui::vec2(w, h), egui::pos2(1., 1.)),
        (egui::vec2(-w, h), egui::pos2(0., 1.)),
    ] {
        let offset = match view.quarter_turns % 4 {
            0 => offset,
            1 => egui::vec2(-offset.y, offset.x),
            2 => -offset,
            _ => egui::vec2(offset.y, -offset.x),
        };
        mesh.vertices.push(egui::epaint::Vertex {
            pos: center + offset,
            uv,
            color: Color32::WHITE,
        });
    }
    mesh.indices.extend([0, 1, 2, 0, 2, 3]);
    painter.with_clip_rect(area).add(egui::Shape::mesh(mesh));
}
/// The sizes and widget colours this app was laid out with. They were egui's
/// defaults up to 0.31; later versions ship larger, rounder ones.
fn classic_metrics(style: &mut egui::Style) {
    use egui::{FontFamily::{Monospace, Proportional}, FontId, TextStyle};
    style.spacing.interact_size = egui::vec2(40., 18.);
    style.text_styles.insert(TextStyle::Body, FontId::new(12.5, Proportional));
    style.text_styles.insert(TextStyle::Button, FontId::new(12.5, Proportional));
    style.text_styles.insert(TextStyle::Monospace, FontId::new(12., Monospace));
    style.animation_time = 1. / 12.;
    style.interaction.resize_grab_radius_side = 5.;
    // Later versions shade the edges of a scroll area where more follows, which
    // would dim the thumbnails along the edge of the grid and the filmstrip.
    style.spacing.scroll.fade.strength = 0.;
    style.visuals.handle_shape = egui::style::HandleShape::Circle;
    style.visuals.weak_text_color = Some(Color32::from_gray(83));
    let widgets = &mut style.visuals.widgets;
    widgets.noninteractive.corner_radius = 2.into();
    widgets.inactive.corner_radius = 2.into();
    widgets.inactive.weak_bg_fill = Color32::from_gray(60);
    widgets.inactive.fg_stroke = Stroke::new(1.0_f32, Color32::from_gray(180));
    widgets.hovered.corner_radius = 3.into();
    widgets.hovered.weak_bg_fill = Color32::from_gray(70);
    widgets.hovered.fg_stroke = Stroke::new(1.5_f32, Color32::from_gray(240));
    widgets.hovered.expansion = 1.;
    widgets.active.corner_radius = 2.into();
    widgets.active.weak_bg_fill = Color32::from_gray(55);
    widgets.active.expansion = 1.;
    widgets.open.corner_radius = 2.into();
}
fn configure(ctx: &Context) {
    let mut style = (*ctx.global_style()).clone();
    style.visuals = egui::Visuals::dark();
    classic_metrics(&mut style);
    style.visuals.panel_fill = Color32::from_rgb(27, 29, 33);
    style.visuals.window_fill = Color32::from_rgb(30, 32, 36);
    style.visuals.selection.bg_fill = Color32::from_rgb(67, 50, 38);
    style.visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    style.visuals.widgets.active.bg_fill = Color32::from_rgb(70, 54, 42);
    style.visuals.widgets.hovered.bg_fill = Color32::from_rgb(48, 52, 59);
    style.visuals.widgets.inactive.bg_fill = Color32::from_rgb(38, 41, 47);
    style.spacing.button_padding = egui::vec2(10., 7.);
    style.spacing.item_spacing = egui::vec2(8., 7.);
    style.visuals.window_corner_radius = 6.into();
    ctx.set_global_style(style);
    let mut fonts = egui::FontDefinitions::default();
    if let Ok(bytes) = std::fs::read("C:/Windows/Fonts/segoeui.ttf") {
        fonts.font_data.insert(
            "Segoe UI".into(),
            Arc::new(egui::FontData::from_owned(bytes)),
        );
        fonts
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default()
            .insert(0, "Segoe UI".into());
        ctx.set_fonts(fonts);
    }
}

// Automated real-window capture and codec checks use isolated review/settings
// files. Normal launches never enable this mode.
struct Capture {
    output: PathBuf,
    paths: Vec<PathBuf>,
    /// Rest the pointer on the open rule editor's icons: this far right of
    /// the "done" icon's centre.
    hover_editor: Option<f32>,
    step: usize,
    prepared: bool,
    waiting: bool,
    ready_at: Instant,
    records: Vec<serde_json::Value>,
    process_started: Instant,
    /// Finished screenshots by file name. The window toolkit hands each one
    /// over after painting; the next frame saves it.
    shots: Arc<std::sync::Mutex<Vec<(String, Arc<egui::ColorImage>)>>>,
}
impl Capture {
    fn new(output: PathBuf, paths: Vec<PathBuf>) -> Self {
        let _ = std::fs::create_dir_all(&output);
        Self {
            output,
            paths,
            hover_editor: None,
            step: 0,
            prepared: false,
            waiting: false,
            ready_at: Instant::now(),
            records: Vec::new(),
            process_started: Instant::now(),
            shots: Arc::default(),
        }
    }
}
impl PhotoApp {
    fn capture_before(&mut self, ctx: &Context) {
        let Some(mut cap) = self.capture.take() else {
            return;
        };
        let shots = std::mem::take(&mut *cap.shots.lock().unwrap_or_else(|e| e.into_inner()));
        for (name, image) in shots {
            let mut bytes = Vec::with_capacity(image.pixels.len() * 4);
            for pixel in &image.pixels {
                bytes.extend_from_slice(&pixel.to_array());
            }
            let result = image::save_buffer(
                cap.output.join(name),
                &bytes,
                image.width() as u32,
                image.height() as u32,
                image::ColorType::Rgba8,
            );
            if let Err(e) = result {
                cap.records
                    .push(serde_json::json!({"screenshot_error":e.to_string()}));
            }
            cap.step += 1;
            cap.prepared = false;
            cap.waiting = false;
        }
        if !cap.prepared && !cap.waiting {
            self.dialogs = Dialogs::default();
            if self.fui.palette_open {
                self.close_palette();
            }
            self.close_presets();
            self.fui.editing = None;
            self.fui.done_icon = None;
            cap.hover_editor = None;
            let photo_count = cap.paths.len();
            if cap.step < photo_count {
                self.open_paths(vec![cap.paths[cap.step].clone()], true);
            } else {
                let mode = cap.step - photo_count;
                match mode {
                    0 => self.browser(),
                    1 => self.focus(),
                    2 => {
                        self.focus();
                        self.settings.preferences.show_ribbon = false;
                    }
                    3 => self.set_fullscreen(true),
                    4 => {
                        // The filter bar with every kind of chip. Ratings
                        // go to the isolated review store only.
                        self.set_fullscreen(false);
                        self.browser();
                        for (index, path) in self.paths.clone().iter().enumerate() {
                            let _ = self.reviews.set_rating(path, (index % 6) as u8);
                        }
                        self.facets_dirty = true;
                        self.set_filter(capture_filter());
                    }
                    5 => {
                        self.clear_filter();
                        self.dialogs.open_preferences(&self.settings.preferences);
                    }
                    6 => {
                        self.dialogs = Dialogs::default();
                        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
                            1024., 720.,
                        )));
                        self.browser();
                    }
                    7 => {
                        self.focus();
                        self.viewer_info = false;
                        self.settings.preferences.show_ribbon = true;
                        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
                            960., 720.,
                        )));
                    }
                    8 => {
                        self.focus();
                        self.viewer_info = false;
                        self.settings.preferences.show_ribbon = true;
                        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
                            1920., 1080.,
                        )));
                    }
                    9 => {
                        self.focus();
                        self.viewer_info = true;
                        self.settings.preferences.show_ribbon = true;
                        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
                            1280., 850.,
                        )));
                    }
                    10 => {
                        self.focus();
                        self.viewer_info = false;
                        self.settings.preferences.show_ribbon = false;
                        self.chrome.hide();
                        self.chrome_rect = None;
                    }
                    11 => {
                        self.viewer_info = true;
                        self.settings.preferences.show_ribbon = true;
                        self.settings.preferences.show_empty_metadata = false;
                        self.metadata_search = "iso".into();
                    }
                    12 => {
                        self.settings.preferences.show_empty_metadata = true;
                        self.metadata_search.clear();
                    }
                    13 => {
                        self.settings.preferences.show_empty_metadata = false;
                        self.metadata_search = "EXIF".into();
                    }
                    14 => {
                        self.metadata_search.clear();
                        self.help = true;
                    }
                    15 => {
                        self.help = false;
                        self.shortcut_editor
                            .open(&self.settings.preferences.shortcuts);
                    }
                    16 => {
                        // Isolated verification data: this never writes photo files.
                        self.shortcut_editor = shortcuts::Editor::default();
                        self.browser();
                        self.info = true;
                        self.set_rating(4);
                        self.set_flag("pick");
                    }
                    17 => {
                        // A number rule's editor at its chip: boxes and range slider.
                        self.set_filter(PhotoFilter::with(vec![crate::filters::Rule::new(
                            "iso",
                            "between",
                            vec!["200".into(), "1600".into()],
                        )]));
                        self.start_editing(0);
                    }
                    18 => {
                        self.clear_filter();
                        egui::Popup::open_id(ctx, Id::unique(MORE_POPUP));
                    }
                    19 => {
                        // The filter search with rules as tokens and typed text.
                        egui::Popup::close_all(ctx);
                        self.set_filter(capture_filter());
                        self.open_palette();
                        self.fui.query = "son".into();
                    }
                    20 => {
                        self.fui.active_preset = None;
                        self.set_filter(capture_filter());
                        self.fui.presets_open = true;
                    }
                    21 => {
                        // A date rule's editor: quick choices and the calendar.
                        let day = self
                            .metadata
                            .values()
                            .filter_map(|m| m.get("captured_at"))
                            .filter_map(|d| crate::filters::normalize_date(d))
                            .max()
                            .unwrap_or_else(crate::filters::today);
                        self.set_filter(PhotoFilter::with(vec![crate::filters::Rule::new(
                            "captured_at",
                            "on",
                            vec![day],
                        )]));
                        self.start_editing(0);
                    }
                    22 => {
                        // The search in the photo view.
                        self.clear_filter();
                        self.focus();
                        self.add_rule(crate::filters::Rule::new("rating", "ge", vec!["1".into()]));
                        self.open_palette();
                    }
                    23 => {
                        // Nothing matches: the ways out.
                        self.browser();
                        self.set_filter(PhotoFilter::with(vec![
                            crate::filters::Rule::new("rating", "ge", vec!["1".into()]),
                            crate::filters::Rule::new("filename", "contains", vec!["no such name".into()]),
                        ]));
                    }
                    24 => {
                        // A rule's editor inside the search, pointer on its "done" icon.
                        self.focus();
                        self.set_filter(PhotoFilter::with(vec![crate::filters::Rule::new(
                            "iso",
                            "le",
                            vec!["6400".into()],
                        )]));
                        self.open_palette();
                        self.fui.token = Some(0);
                        self.start_editing(0);
                        cap.hover_editor = Some(0.);
                    }
                    27 | 28 => {
                        // The compare view; then both sides at 100%, linked.
                        self.set_filter(PhotoFilter::default());
                        self.browser();
                        self.start_compare();
                        if mode == 28 {
                            self.actual_pixels();
                        }
                    }
                    29..=31 => {
                        // Statistics and the map, over sample metadata for
                        // the capture's photos (isolated settings; no files change).
                        self.set_filter(PhotoFilter::default());
                        self.browser();
                        self.capture_sample_metadata();
                        if mode == 29 {
                            self.show_folder_view(FolderView::Statistics);
                        } else {
                            // 31: the same with Sentinel-2 satellite tiles.
                            self.settings.preferences.map_layer = if mode == 31 { "satellite" } else { "builtin" }.into();
                            self.map.route = mode == 30;
                            self.map.fitted = None;
                            self.show_folder_view(FolderView::Map);
                        }
                    }
                    25 | 26 => {
                        // The same in the folder view, on "pause" and on "remove".
                        self.browser();
                        self.set_filter(PhotoFilter::with(vec![crate::filters::Rule::new(
                            "iso",
                            "le",
                            vec!["6400".into()],
                        )]));
                        self.open_palette();
                        self.fui.token = Some(0);
                        self.start_editing(0);
                        cap.hover_editor = Some(if mode == 25 { 40. } else { 80. });
                    }
                    32 => {
                        // The folder with the filmstrip dragged taller.
                        self.settings.preferences.map_layer = "builtin".into();
                        self.browser();
                        self.settings.preferences.filmstrip_height = 280.;
                    }
                    33 => {
                        // Two photos selected, GPS badges on (the second photo
                        // has no position). Isolated settings; no files change.
                        self.settings.preferences.filmstrip_height = 150.;
                        self.browser();
                        self.capture_sample_metadata();
                        if let Some(data) = self.paths.get(1).and_then(|second| self.metadata.get_mut(second)) {
                            data.remove("latitude");
                            data.remove("longitude");
                        }
                        self.settings.preferences.gps_markers = true;
                        let shown = self.visible.clone();
                        if shown.len() >= 3 {
                            self.selection.clear();
                            self.select(shown[0].clone());
                            let active = self.selection.click(&shown, self.current.as_ref(), &shown[2], Click { ctrl: true, shift: false });
                            self.select(active);
                        }
                    }
                    _ => {
                        let _ = std::fs::write(
                            cap.output.join("verification.json"),
                            serde_json::to_vec_pretty(&cap.records).unwrap(),
                        );
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        return;
                    }
                }
            }
            cap.ready_at = Instant::now();
            cap.prepared = true;
        }
        self.capture = Some(cap);
    }
    /// Camera, lens, exposure, date, and GPS values for the capture's photos,
    /// so the statistics and map screenshots have something to show.
    fn capture_sample_metadata(&mut self) {
        let places = [(64.1466, -21.9426), (63.4186, -19.0060), (64.0784, -16.2306), (65.6835, -18.1262), (64.2539, -15.2082), (63.5321, -19.5114)];
        let lenses = ["FE 24-70mm F2.8 GM II", "FE 85mm F1.4 GM", "FE 16-35mm F2.8 GM", "FE 70-200mm F2.8 GM OSS II"];
        for (i, path) in self.paths.clone().iter().enumerate() {
            let (lat, lon) = places[i % places.len()];
            let data = self.metadata.entry(path.clone()).or_default();
            for (key, value) in [
                ("camera", if i % 3 == 0 { "SONY ILCE-7RM5" } else { "SONY ILCE-7M4" }.to_owned()),
                ("lens", lenses[i % lenses.len()].to_owned()),
                ("iso", [100, 400, 800, 3200, 200, 1600][i % 6].to_string()),
                ("focal_length", [24, 85, 16, 200, 35, 70][i % 6].to_string() + ".0 mm"),
                ("aperture", ["f/2.8", "f/1.4", "f/8", "f/4", "f/5.6", "f/2.8"][i % 6].to_owned()),
                ("exposure", ["1/250 s", "1/1000 s", "1/60 s", "1/500 s", "1/125 s", "1/2000 s"][i % 6].to_owned()),
                ("captured_at", format!("2026:06:{:02} {:02}:15:00", 1 + i * 2, 7 + (i * 3) % 14)),
                ("latitude", format!("{:.6}° N", lat)),
                ("longitude", format!("{:.6}° W", -lon)),
            ] {
                data.insert(key.into(), value);
            }
        }
        self.facets_dirty = true;
    }
    fn capture_after(&mut self, ctx: &Context) {
        let Some(cap) = self.capture.as_mut() else {
            return;
        };
        if cap.waiting {
            if cap.ready_at.elapsed() > Duration::from_secs(20) {
                cap.records
                    .push(serde_json::json!({"ok":false,"error":"Screenshot timed out"}));
                cap.waiting = false;
                cap.prepared = false;
                cap.step += 1;
            }
            return;
        }
        let photos = cap.paths.len();
        let ready = if cap.step < photos {
            self.stage.is_some_and(|s| s >= Stage::Preview)
                && self.current.as_ref() == Some(&cap.paths[cap.step])
        } else {
            let settle_ms = match cap.step - photos {
                2 | 3 | 10 => 1700,
                // The metadata index feeds the search, the slider and the calendar.
                17 | 19 | 21 | 24 | 25 | 26 => 1200,
                27..=30 | 33 => 1500,
                // Street tiles come over the internet.
                31 => 6000,
                _ => 350,
            };
            cap.ready_at.elapsed() > Duration::from_millis(settle_ms)
        };
        if cap.ready_at.elapsed() > Duration::from_secs(20) {
            cap.records
                .push(serde_json::json!({"path":self.current,"ok":false,"error":self.error}));
            cap.step += 1;
            cap.prepared = false;
            return;
        }
        if ready {
            let name = if cap.step < photos {
                let d = self.image.as_ref().unwrap();
                cap.records.push(serde_json::json!({"path":self.current,"ok":true,"format":d.format,"dimensions":d.original_size,"display_size":[d.width,d.height],"first_paint_ms":self.first_painted,"refined_ms":self.current_started.elapsed().as_secs_f64()*1000.,"process_elapsed_ms":cap.process_started.elapsed().as_secs_f64()*1000.,"frames":d.frames.len()}));
                format!("image-{}.png", cap.step + 1)
            } else {
                let modes = [
                    "browser",
                    "focused",
                    "clean",
                    "fullscreen",
                    "filters",
                    "preferences",
                    "browser-small",
                    "viewer-compact",
                    "viewer-wide",
                    "viewer-info",
                    "viewer-autohide",
                    "metadata-search",
                    "metadata-empty",
                    "metadata-exif",
                    "shortcut-help",
                    "shortcut-editor",
                    "browser-rated",
                    "filter-editor-number",
                    "bar-more-menu",
                    "filter-search",
                    "filter-presets",
                    "filter-editor-date",
                    "filter-search-photo",
                    "filter-empty",
                    "filter-search-hover",
                    "filter-search-hover-pause",
                    "filter-search-hover-remove",
                    "compare",
                    "compare-zoomed",
                    "statistics",
                    "map",
                    "map-streets",
                    "filmstrip-large",
                    "filmstrip-selection",
                ];
                let mode = modes[cap.step - photos];
                cap.records.push(serde_json::json!({"mode":mode,"ok":true,"focused":self.focused,"fullscreen":self.fullscreen,"show_ribbon":self.settings.preferences.show_ribbon,"island":self.chrome_rect.map(|r|[r.left(),r.top(),r.width(),r.height()]),"canvas":[self.canvas_rect.left(),self.canvas_rect.top(),self.canvas_rect.width(),self.canvas_rect.height()]}));
                format!("{mode}.png")
            };
            cap.waiting = true;
            let (shots, repaint) = (cap.shots.clone(), ctx.clone());
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(
                move |image| {
                    shots.lock().unwrap_or_else(|e| e.into_inner()).push((name, image));
                    repaint.request_repaint();
                },
            )));
        }
    }
}

pub fn run() {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    if arguments.first().is_some_and(|a| a == "--verify-codecs") {
        verify_codecs(&arguments[1..]);
        return;
    }
    if arguments
        .first()
        .is_some_and(|a| a == "--register-only" || a == "--setup-defaults")
    {
        let result = platform::register_default_viewer();
        if result.is_ok() && arguments[0] == "--setup-defaults" {
            if let Err(e) = platform::open_default_apps() {
                show_error(&e);
            }
        }
        if let Err(e) = result {
            show_error(&e);
        }
        return;
    }
    let measure_mode = arguments.first().is_some_and(|a| a == "--measure");
    let capture_mode = arguments
        .first()
        .is_some_and(|a| a == "--verify" || a == "--capture");
    let isolated_mode = capture_mode || measure_mode;
    let capture_output = if capture_mode {
        arguments.get(1).map(PathBuf::from)
    } else {
        None
    };
    let measure_output = if measure_mode {
        arguments.get(1).map(PathBuf::from)
    } else {
        None
    };
    let isolated_output = capture_output.clone().or_else(|| {
        measure_output
            .as_ref()
            .and_then(|p| p.parent().map(Path::to_path_buf))
    });
    let paths: Vec<PathBuf> = arguments
        .iter()
        .skip(if isolated_mode { 2 } else { 0 })
        .filter(|a| !a.to_string_lossy().starts_with("--"))
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .map(|p| library::absolute_path(&p).unwrap_or(p))
        .collect();
    // A separate window: the right-click "Open in new Photo viewer window"
    // entry, or Ctrl still held from a Ctrl+double-click in Explorer.
    let new_window = arguments.iter().any(|a| a == "--new-window")
        || (!isolated_mode && !paths.is_empty() && platform::control_key_down());
    if !isolated_mode && !new_window && platform::try_forward(&paths) {
        return;
    }
    let (settings, reviews) = if let Some(output) = &isolated_output {
        let _ = std::fs::create_dir_all(output);
        (
            SettingsStore::load(output.join("settings.json")),
            ReviewStore::load(output.join("reviews.json")),
        )
    } else {
        (SettingsStore::load_default(), ReviewStore::load_default())
    };
    lang::set_language(&settings.preferences.language, lang::directory().as_deref());
    lang::set_formats(&settings.preferences.date_format, &settings.preferences.number_format);
    let (tx, rx) = mpsc::channel();
    if !isolated_mode && !new_window {
        if let Err(e) = platform::start_instance(tx) {
            if platform::try_forward(&paths) {
                return;
            }
            let _ = e;
        }
        // Explorer may still open photos through a script launcher or a moved exe;
        // a script is a console program and flashes a terminal. Point an existing
        // registration back at this GUI executable. Off the UI thread, since the
        // shell change notification can take a moment.
        let _ = std::thread::Builder::new()
            .name("registration-refresh".into())
            .spawn(platform::refresh_stale_registration);
    }
    let size = settings.window_size;
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Photo viewer")
        .with_inner_size(size)
        .with_min_inner_size([960., 640.]);
    // Reopen where the window was, if that place is still on a connected monitor.
    if let Some([x, y]) = settings.window_position {
        if platform::point_on_monitor(x + 40., y + 20.) {
            let scale = settings.window_scale.clamp(0.5, 4.);
            viewport = viewport.with_position([x / scale, y / scale]);
        }
    }
    // Not maximized here: a window created maximized is displayed before its
    // first frame. `Startup` maximizes it while it is still out of sight.
    let maximize = settings.window_maximized;
    let mut options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        glow_options: eframe::egui_glow::GlowConfiguration { vsync: true, ..Default::default() },
        ..Default::default()
    };
    if let Ok(icon) = image::load_from_memory_with_format(
        include_bytes!("../../assets/photo-viewer.png"),
        image::ImageFormat::Png,
    ) {
        let icon = icon.into_rgba8();
        options.viewport = options.viewport.with_icon(egui::IconData {
            width: icon.width(),
            height: icon.height(),
            rgba: icon.into_raw(),
        });
    }
    let measurement = measure_output.map(crate::measurement::Measurement::new);
    let capture = capture_output.map(|output| Capture::new(output, paths.clone()));
    let initial_paths = if capture.is_some() { Vec::new() } else { paths };
    let files_writable = !isolated_mode;
    if let Err(e) = eframe::run_native(
        "Photo viewer",
        options,
        Box::new(move |cc| {
            let mut app = PhotoApp::new(
                cc.egui_ctx.clone(),
                settings,
                reviews,
                rx,
                Vec::new(),
                capture,
            );
            app.files_writable = files_writable;
            app.measurement = measurement;
            app.startup = Some(Startup::new(maximize));
            if !initial_paths.is_empty() {
                app.open_paths(initial_paths, true);
            }
            Ok(Box::new(app))
        }),
    ) {
        show_error(&format!("Photo viewer could not start: {e}"));
    }
}
/// A filter with every kind of chip, for the verification screenshots.
fn capture_filter() -> PhotoFilter {
    use crate::filters::Rule;
    let mut filter = PhotoFilter::with(vec![
        Rule::new("rating", "ge", vec!["1".into()]),
        Rule::new("flag", "is", vec!["pick".into(), "none".into()]),
        Rule::new("type", "is_not", vec!["gif".into()]),
        Rule::new("iso", "le", vec!["6400".into()]),
        Rule::new("lens", "contains", vec!["mm".into()]),
    ]);
    filter.rules[4].paused = true;
    filter
}
fn show_error(message: &str) {
    use windows::{
        Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW},
        core::PCWSTR,
    };
    let text: Vec<u16> = message.encode_utf16().chain(Some(0)).collect();
    let title: Vec<u16> = "Photo viewer".encode_utf16().chain(Some(0)).collect();
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(text.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_OK | MB_ICONERROR,
        );
    }
}
fn verify_codecs(arguments: &[std::ffi::OsString]) {
    let Some(output) = arguments.first().map(PathBuf::from) else {
        return;
    };
    let _ = std::fs::create_dir_all(&output);
    let mut records = Vec::new();
    for (name, path) in arguments.iter().skip(1).map(PathBuf::from).enumerate() {
        let started = Instant::now();
        let result = decode::decode(&path, Some(384), false);
        let thumb_ms = started.elapsed().as_secs_f64() * 1000.;
        match result {
            Ok(thumb) => {
                let detail = decode::decode(&path, Some(1920), false);
                let screenshot = output.join(format!("codec-{}.png", name + 1));
                let _ = image::save_buffer(
                    screenshot,
                    &thumb.pixels,
                    thumb.width,
                    thumb.height,
                    image::ColorType::Rgba8,
                );
                // The information panel's grouping, including empty summary rows,
                // merged the same way the panel merges detail and decode values.
                let information = decode::read_metadata_full(&path).ok().map(|mut full| {
                    if let Ok(detail) = &detail {
                        full.extend(detail.metadata.clone());
                    }
                    metadata_sections(&full, true)
                        .into_iter()
                        .map(|section| {
                            let fields: Vec<_> = section
                                .fields
                                .iter()
                                .map(|field| [field.label.as_str(), field.value.as_str()])
                                .collect();
                            serde_json::json!({"section": section.name, "fields": fields})
                        })
                        .collect::<Vec<_>>()
                });
                records.push(serde_json::json!({"path":path,"ok":detail.is_ok(),"format":thumb.format,"dimensions":thumb.original_size,"thumbnail_size":[thumb.width,thumb.height],"thumbnail_ms":thumb_ms,"preview_ms":detail.as_ref().map(|d|d.elapsed_ms).ok(),"frames":detail.as_ref().map(|d|d.frames.len()).unwrap_or(0),"metadata":detail.as_ref().map(|d|&d.metadata).ok(),"information":information,"error":detail.err()}));
            }
            Err(e) => records.push(serde_json::json!({"path":path,"ok":false,"error":e})),
        }
    }
    let ok = records.iter().all(|r| r["ok"] == true);
    let _ = std::fs::write(
        output.join("codecs.json"),
        serde_json::to_vec_pretty(&records).unwrap(),
    );
    if !ok {
        std::process::exit(1)
    }
}

#[path = "compare.rs"]
mod compare;
#[path = "map.rs"]
mod map;
#[path = "stats.rs"]
mod stats;
#[path = "filter_bar.rs"]
mod filter_bar;
#[path = "filter_palette.rs"]
mod filter_palette;

#[cfg(test)]
#[path = "island_tests.rs"]
mod island_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::loading::Completion;
    fn app() -> PhotoApp {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "photo-viewer-ui-test-{}-{unique}",
            std::process::id()
        ));
        let (_tx, rx) = mpsc::channel();
        PhotoApp::new(
            Context::default(),
            SettingsStore::load(root.join("settings.json")),
            ReviewStore::load(root.join("reviews.json")),
            rx,
            vec![],
            None,
        )
    }
    fn pixels() -> Arc<Decoded> {
        Arc::new(Decoded {
            pixels: Arc::from([127u8; 16]),
            width: 2,
            height: 2,
            original_size: [6000, 4000],
            metadata: Metadata::new(),
            histogram: [[0; 256]; 3],
            preview: true,
            frames: vec![],
            elapsed_ms: 4.,
            format: "JPG".into(),
        })
    }
    #[test]
    fn histogram_curves_are_smooth_and_survive_clipped_ends() {
        let mut histogram = [[0u32; 256]; 3];
        // A comb: every other level empty, as 8-bit processing leaves it.
        for level in (60..120).step_by(2) {
            histogram[0][level] = 1000;
        }
        // Clipped shadows pile up at pure black, far above everything else.
        histogram[1][0] = 500_000;
        histogram[1][128] = 400;
        let curves = histogram_curves(&histogram);
        let inside: Vec<f32> = curves[0][62..118].to_vec();
        let (low, high) = inside.iter().fold((1f32, 0f32), |(low, high), v| (low.min(*v), high.max(*v)));
        assert!(high - low < 0.01, "the comb reads as an even plateau: {low}..{high}");
        assert!(high > 0.9, "the fullest level away from the ends is the scale: {high}");
        assert_eq!(curves[1][0], 1., "clipping shows as a full-height spike");
        assert!(curves[1][128] > 0.4, "and does not flatten the rest: {}", curves[1][128]);
        assert_eq!(curves[2], [0.; 256], "an empty channel stays flat");
        assert_eq!(histogram_curves(&[[0; 256]; 3])[0][10], 0., "no data, no division by zero");
    }
    #[test]
    fn fast_navigation_rejects_older_images_and_same_image_generations() {
        let mut app = app();
        app.current = Some("last.jpg".into());
        app.token = 80;
        app.stage = Some(Stage::Preview);
        let event = |path: &str, token, stage| Completion {
            path: path.into(),
            token,
            stage,
            result: Ok(pixels()),
        };
        assert!(!app.accepts_completion(&event("previous.jpg", 79, Stage::Full)));
        assert!(!app.accepts_completion(&event("last.jpg", 78, Stage::Full)));
        assert!(!app.accepts_completion(&event("last.jpg", 80, Stage::Thumbnail)));
        assert!(app.accepts_completion(&event("last.jpg", 80, Stage::Full)));
    }
    #[test]
    fn refinement_keeps_zoom_pan_and_rotation() {
        let mut app = app();
        app.current = Some("last.jpg".into());
        app.view.sizing = Sizing::Manual;
        app.view.zoom = 0.75;
        app.view.pan = egui::vec2(70., -20.);
        app.view.quarter_turns = 1;
        app.display(Stage::Preview, pixels());
        app.display(Stage::Full, pixels());
        assert_eq!(app.view.sizing, Sizing::Manual);
        assert_eq!(app.view.zoom, 0.75);
        assert_eq!(app.view.pan, egui::vec2(70., -20.));
        assert_eq!(app.view.quarter_turns, 1);
        app.display(Stage::Thumbnail, pixels());
        assert_eq!(app.stage, Some(Stage::Full));
    }
    #[test]
    fn scan_completion_preserves_the_newest_selection() {
        let mut app = app();
        app.paths = vec!["first.jpg".into(), "last.jpg".into()];
        app.current = Some("last.jpg".into());
        app.apply_filter(Some("first.jpg".into()));
        assert_eq!(app.current, Some("last.jpg".into()));
    }
    #[test]
    fn folder_discovery_preloads_neighbors_without_reselecting_the_photo() {
        let mut app = app();
        let folder = app.settings.path.parent().unwrap().to_path_buf();
        std::fs::create_dir_all(&folder).unwrap();
        let first = folder.join("first.png");
        let next = folder.join("next.png");
        image::RgbaImage::from_pixel(16, 12, image::Rgba([42u8, 80, 120, 255]))
            .save(&next)
            .unwrap();
        app.paths = vec![first.clone(), next.clone()];
        app.current = Some(first.clone());
        app.token = 10;
        app.focused = true;
        app.apply_filter(Some(first.clone()));
        let completed = app
            .loader
            .receiver
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        assert_eq!(completed.path, next);
        assert_eq!(completed.stage, Stage::Thumbnail);
        assert_eq!(completed.token, 0);
        assert!(completed.result.is_ok());
        assert_eq!(app.current, Some(first));
        assert_eq!(app.token, 10);
        drop(app);
        std::fs::remove_dir_all(folder).unwrap();
    }
    #[test]
    fn clearing_selection_invalidates_every_pending_completion() {
        let mut app = app();
        app.current = Some("last.jpg".into());
        app.token = 40;
        app.display(Stage::Preview, pixels());
        app.clear_selection();
        assert!(app.current.is_none() && app.image.is_none() && app.texture.is_none());
        assert!(!app.accepts_completion(&Completion {
            path: "last.jpg".into(),
            token: 40,
            stage: Stage::Full,
            result: Ok(pixels())
        }));
    }
    #[test]
    fn failed_detail_decode_is_not_retried_every_frame() {
        let mut app = app();
        app.current = Some("missing-image-for-detail-test.jpg".into());
        app.token = 1;
        app.display(Stage::Preview, pixels());
        let deadline = Instant::now() + Duration::from_secs(3);
        while !app.detail_unavailable && Instant::now() < deadline {
            app.poll();
            thread::sleep(Duration::from_millis(2));
        }
        assert!(app.detail_unavailable);
        assert!(!app.full_pending);
        for _ in 0..10 {
            app.poll();
            assert!(!app.full_pending);
        }
        app.select("next.jpg".into());
        assert!(!app.detail_unavailable);
    }
    #[test]
    fn empty_folder_does_not_keep_the_previous_photo() {
        let mut app = app();
        let folder = app.settings.path.parent().unwrap().to_path_buf();
        std::fs::create_dir_all(&folder).unwrap();
        app.paths = vec!["old.jpg".into()];
        app.visible = app.paths.clone();
        app.current = Some("old.jpg".into());
        app.display(Stage::Preview, pixels());
        app.open_paths(vec![folder.clone()], false);
        let deadline = Instant::now() + Duration::from_secs(3);
        while app.current.is_some() && Instant::now() < deadline {
            app.poll();
            thread::sleep(Duration::from_millis(2));
        }
        assert!(
            app.paths.is_empty()
                && app.visible.is_empty()
                && app.current.is_none()
                && app.texture.is_none()
        );
        std::fs::remove_dir_all(folder).unwrap();
    }
    #[test]
    fn stepping_at_a_normal_pace_lands_on_a_preloaded_sharp_photo() {
        let mut viewer = app();
        let folder = viewer.settings.path.parent().unwrap().join("boost");
        std::fs::create_dir_all(&folder).unwrap();
        let paths: Vec<PathBuf> = (0..4)
            .map(|i| {
                let path = folder.join(format!("photo-{i}.jpg"));
                image::RgbImage::from_fn(2400, 1600, |x, y| {
                    image::Rgb([(x / 10) as u8, (y / 7) as u8, i as u8 * 60])
                })
                .save(&path)
                .unwrap();
                path
            })
            .collect();
        viewer.loader.set_display_edge(1024);
        viewer.paths = paths.clone();
        viewer.visible = paths.clone();
        viewer.select(paths[0].clone());
        let wait = |viewer: &mut PhotoApp, done: &dyn Fn(&PhotoApp) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(10);
            while !done(viewer) && Instant::now() < deadline {
                viewer.poll();
                thread::sleep(Duration::from_millis(5));
            }
            assert!(done(viewer));
        };
        wait(&mut viewer, &|v| v.stage == Some(Stage::Preview));
        // While the first photo is shown, the next one is decoded at screen size.
        wait(&mut viewer, &|v| {
            v.loader
                .cached(&paths[1])
                .is_some_and(|(stage, data)| stage == Stage::Preview && v.loader.is_ready(&data))
        });
        viewer.navigate(1);
        assert_eq!(viewer.current.as_ref(), Some(&paths[1]));
        assert_eq!(viewer.stage, Some(Stage::Preview), "no thumbnail step");
        assert!(viewer.preview_due.is_none(), "no delayed re-decode");
        let shown = viewer.image.clone().unwrap();
        assert_eq!(shown.width.max(shown.height), 1024);
        // Preloading continues in the browsing direction.
        wait(&mut viewer, &|v| {
            v.loader
                .cached(&paths[2])
                .is_some_and(|(stage, _)| stage == Stage::Preview)
        });
        // A background decode may still hold a file open on Windows.
        viewer.loader.cancel();
        let _ = std::fs::remove_dir_all(folder);
    }
    #[test]
    fn double_click_zoom_keeps_the_clicked_point_and_returns_to_the_whole_photo() {
        let mut viewer = app();
        let area = Rect::from_min_size(Pos2::ZERO, egui::vec2(1200., 800.));
        viewer.canvas_rect = area;
        viewer.view.reset([6000, 4000], Sizing::Fit);
        viewer.view.update_scale(area.size());
        let fit = viewer.view.zoom;
        let anchor = egui::pos2(900., 300.);
        let image_point = |view: &View| (anchor - area.center() - view.pan) / view.zoom;
        let before = image_point(&viewer.view);
        viewer.toggle_zoom_at(area, anchor);
        assert_eq!(viewer.view.sizing, Sizing::Manual);
        assert!((viewer.view.zoom - 1.).abs() < 1e-6, "actual pixels");
        let after = image_point(&viewer.view);
        assert!((before - after).length() < 0.5, "{before:?} vs {after:?}");
        // After wheel zooming as well: double-click returns to the whole photo.
        viewer.view.set_zoom(0.6, area, anchor);
        viewer.toggle_zoom_at(area, anchor);
        assert_eq!(viewer.view.sizing, Sizing::Fit);
        viewer.view.update_scale(area.size());
        assert!((viewer.view.zoom - fit).abs() < 1e-6);
        assert_eq!(viewer.view.pan, Vec2::ZERO);
    }
    #[test]
    fn window_state_survives_closing_and_reopening() {
        let mut settings = app().settings;
        assert!(!settings.window_maximized && settings.window_position.is_none());
        settings.window_maximized = true;
        settings.window_position = Some([2100., 140.]);
        settings.window_scale = 1.5;
        settings.window_size = [1400., 900.];
        settings.save().unwrap();
        let reopened = SettingsStore::load(&settings.path);
        assert!(reopened.window_maximized);
        assert_eq!(reopened.window_position, Some([2100., 140.]));
        assert_eq!(reopened.window_scale, 1.5);
        assert_eq!(reopened.window_size, [1400., 900.]);
    }
    #[test]
    fn ratings_reach_the_photo_file_and_are_imported_by_a_new_session() {
        let mut first = app();
        let folder = first.settings.path.parent().unwrap().join("photos");
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("photo.jpg");
        image::RgbImage::from_pixel(8, 8, image::Rgb([90, 120, 150]))
            .save(&path)
            .unwrap();
        first.files_writable = true;
        first.paths = vec![path.clone()];
        first.visible = first.paths.clone();
        first.current = Some(path.clone());
        first.set_rating(2);
        first.set_rating(4);
        first.set_flag("pick");
        let expected = FileReview { rating: Some(4), flag: Some("pick") };
        let deadline = Instant::now() + Duration::from_secs(5);
        while review_xmp::read_review(&path).ok() != Some(expected.clone()) && Instant::now() < deadline {
            first.poll();
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(review_xmp::read_review(&path).unwrap(), expected);
        assert!(image::open(&path).is_ok());

        // A different library (e.g. another computer) picks the review up from the file.
        let mut other = app();
        other.files_writable = true;
        other.paths = vec![path.clone()];
        other.import_file_reviews();
        let deadline = Instant::now() + Duration::from_secs(5);
        while other.reviews.rating(&path) != 4 && Instant::now() < deadline {
            other.poll();
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(other.reviews.rating(&path), 4);
        assert_eq!(other.reviews.flag(&path), "pick");

        // Tests and verification runs never touch photo files.
        let mut isolated = app();
        isolated.current = Some(path.clone());
        isolated.set_rating(1);
        thread::sleep(Duration::from_millis(400));
        isolated.poll();
        assert_eq!(review_xmp::read_review(&path).unwrap(), expected);
        std::fs::remove_dir_all(folder).unwrap();
    }
    /// Moving the selection, the shown photo included: the photos leave the
    /// folder view, the next photo that stayed is shown, and ratings kept
    /// only in the library go with the files.
    #[test]
    fn moved_photos_leave_the_folder_and_keep_their_ratings() {
        let mut viewer = app();
        let root = viewer.settings.path.parent().unwrap().join("move");
        let (from, to) = (root.join("card"), root.join("selects"));
        std::fs::create_dir_all(&from).unwrap();
        std::fs::create_dir_all(&to).unwrap();
        let photos: Vec<PathBuf> = ["a.gif", "b.gif", "c.gif", "d.gif"].iter().map(|n| from.join(n)).collect();
        for photo in &photos {
            std::fs::write(photo, b"GIF89a").unwrap();
        }
        viewer.paths = photos.clone();
        viewer.visible = photos.clone();
        viewer.current = Some(photos[0].clone());
        viewer.set_rating(3);
        let current = viewer.selection.click(&viewer.visible, Some(&photos[0]), &photos[1], Click { ctrl: true, shift: false });
        viewer.select(current);
        assert_eq!(viewer.transfer_targets(), photos[..2].to_vec());
        // With the panels hidden (Tab) the menus act on the photo you see.
        viewer.distraction = true;
        assert_eq!(viewer.transfer_targets(), vec![photos[1].clone()]);
        viewer.distraction = false;
        // While a move runs, its photos are not rated: the rating would be
        // written where the photo no longer is.
        viewer.transferring = Some(photos[..2].iter().cloned().collect());
        viewer.set_rating(5);
        viewer.set_flag("reject");
        assert_eq!((viewer.reviews.rating(&photos[1]), viewer.reviews.flag(&photos[1])), (0, "none"));
        assert_eq!(viewer.message, "Photos are still being copied or moved.");
        viewer.transferring = None;
        let report = transfer::run(transfer::Mode::Move, &viewer.transfer_targets(), &to);
        viewer.transfer_done(transfer::Mode::Move, &to, report);
        assert_eq!(viewer.paths, photos[2..].to_vec());
        assert_eq!(viewer.visible, photos[2..].to_vec());
        assert_eq!(viewer.current.as_ref(), Some(&photos[2]), "the next photo that stayed");
        assert_eq!(viewer.transfer_targets(), vec![photos[2].clone()], "one photo selected again");
        assert_eq!(viewer.message, "2 photos moved to selects");
        assert!(to.join("a.gif").is_file() && !photos[0].exists());
        let reopened = ReviewStore::load(&viewer.reviews.storage_path);
        assert_eq!(reopened.rating(&to.join("a.gif")), 3);
        assert_eq!(reopened.rating(&photos[0]), 0);

        // Copying keeps everything in place and the rating on both copies.
        viewer.select(photos[2].clone());
        viewer.set_rating(5);
        let report = transfer::run(transfer::Mode::Copy, &viewer.transfer_targets(), &to);
        viewer.transfer_done(transfer::Mode::Copy, &to, report);
        assert_eq!(viewer.paths, photos[2..].to_vec());
        assert_eq!(viewer.reviews.rating(&to.join("c.gif")), 5);
        assert_eq!(viewer.reviews.rating(&photos[2]), 5);
        // Again: the name is taken now, so nothing is replaced.
        let report = transfer::run(transfer::Mode::Copy, &viewer.transfer_targets(), &to);
        viewer.transfer_done(transfer::Mode::Copy, &to, report);
        assert_eq!(viewer.message, "1 photo skipped: a file of the same name is already there");
        std::fs::remove_dir_all(root).unwrap();
    }
}
