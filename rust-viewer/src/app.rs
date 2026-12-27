use crate::icons;
use crate::theme::{self, pal};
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
    platform, record_store, records,
    review_xmp::{self, Storage},
    selection::{Click, Selection},
    shortcuts::{self, Command, EditorResult, Keymap},
    transfer,
    types::{Decoded, Metadata},
    view::{Sizing, View},
};
use eframe::egui::{
    self, Align, Color32, Context, FontId, Id, Pos2, Rect, RichText, Sense, Stroke, TextureHandle,
    TextureOptions, Vec2,
};
use std::{
    collections::{BTreeSet, HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

const FILE_POPUP: &str = "top-bar-file-menu";
const VIEW_POPUP: &str = "top-bar-view-menu";
const EDIT_POPUP: &str = "top-bar-edit-menu";
const PHOTOS_POPUP: &str = "top-bar-photos-menu";
const HELP_POPUP: &str = "top-bar-help-menu";
const BAR_ZOOM_POPUP: &str = "top-bar-zoom-menu";
const ISLAND_ZOOM_POPUP: &str = "photo-island-zoom-menu";
/// The room the top bar keeps for its right-hand controls: the zoom,
/// information and fullscreen in the photo view, the last two elsewhere.
const BAR_RIGHT_GROUP: (f32, f32) = (150., 90.);
/// The filmstrip's smallest and largest height, in points.
const FILMSTRIP_HEIGHT: (f32, f32) = (120., 300.);
/// The GPS badge on a filmstrip thumbnail: a square of this side, in points.
const GPS_BADGE_SIZE: f32 = 16.;
/// A folder scan's photos, with the records kept on disk for its folders not
/// yet shown in this session.
type ScanResult = (u64, Result<Vec<PathBuf>, String>, Option<PathBuf>, Vec<(PathBuf, Vec<record_store::Stored>)>);
/// A record pass's answers: its token, the photos, and whether it is the
/// pass's last batch.
type RecordBatch = (u64, Vec<records::Found>, bool);
type InformationResult = (PathBuf, Result<Metadata, String>);
type ReviewJob = (PathBuf, review_xmp::Edit);
/// What became of one rewrite of a photo.
struct ReviewWritten {
    path: PathBuf,
    /// How many queued changes went into it.
    jobs: usize,
    /// Where the photo's metadata lives, when anything was written.
    storage: Option<Storage>,
    /// The parts that could not be written.
    failures: Vec<WriteFailure>,
    /// The photo read again, when its position was to change: what the file
    /// now says, whether the write worked or not.
    metadata: Option<Metadata>,
}
/// A part of an edit that could not be written: which, the message, and
/// why it was refused if it was.
struct WriteFailure {
    part: review_xmp::Part,
    text: String,
    refusal: Option<review_xmp::Refusal>,
}
type TransferResult = (transfer::Mode, PathBuf, transfer::Report);

/// What the folder view's main area shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FolderView {
    /// The folder's photos as rows of thumbnails.
    Grid,
    Photo,
    Statistics,
    Map,
}

pub struct PhotoApp {
    ctx: Context,
    /// The appearance the title bar was last coloured for (`true`: dark).
    title_bar: Option<bool>,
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
    /// How many thumbnails are kept as textures, and those never let go
    /// (the grid's rows in view).
    thumb_room: usize,
    thumb_keep: HashSet<PathBuf>,
    /// Thumbnails that are only a photo's embedded picture so far: shown,
    /// but still missing as far as asking the loader goes.
    thumb_quick: HashSet<PathBuf>,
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
    information_pending: HashSet<PathBuf>,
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
    /// The details of every photo read this session (see `records`).
    metadata: HashMap<PathBuf, Metadata>,
    /// When each photo was read and the rating its file holds; with
    /// `metadata` and the keywords, the session's record of the photo.
    records: HashMap<PathBuf, records::Known>,
    /// Photo folders whose records kept on disk were taken in this session
    /// (also those that had none). Only these are written back, so a file
    /// never loses records it held.
    record_folders: HashSet<PathBuf>,
    /// Folders with records read since their file was written.
    records_unsaved: BTreeSet<PathBuf>,
    record_writer: Option<record_store::Writer>,
    /// The store's upkeep (its limit, emptying it) and the preparer of the
    /// tree's folders: only for the real app (`upkeep_after` is how long
    /// after the start the first trim comes), started with its first frame.
    upkeep: Option<store_upkeep::Upkeep>,
    upkeep_after: Option<Duration>,
    /// For the screenshots: the preparer's line under the tree.
    prepare_sample: Option<crate::prepare::Progress>,
    /// The preparer waits until then: the app was busy a moment ago.
    prepare_quiet_from: Instant,
    preparer: Option<crate::prepare::Preparer>,
    prepare_shared: Arc<crate::prepare::Shared>,
    /// The folder tree, where the preparer's progress shows, is on screen.
    prepare_shown: Arc<AtomicBool>,
    /// The token of the newest record pass.
    meta_token: Arc<AtomicU64>,
    meta_tx: Sender<RecordBatch>,
    meta_rx: Receiver<RecordBatch>,
    /// Of the photos the newest pass reads that had no record, how many
    /// there are and how many are read.
    meta_total: usize,
    meta_done: usize,
    /// The newest record pass has not answered every photo yet.
    record_pass: bool,
    scan_tx: Sender<ScanResult>,
    scan_rx: Receiver<ScanResult>,
    scan_token: u64,
    /// The last scan whose result came: while it is behind `scan_token`, a
    /// folder is being listed.
    scan_done: u64,
    ipc_rx: Receiver<Vec<PathBuf>>,
    message: String,
    message_until: Instant,
    error: String,
    help: bool,
    /// The About window, and the app's icon in it once it has been shown.
    about: bool,
    about_icon: Option<egui::TextureHandle>,
    capture: Option<Capture>,
    first_painted: Option<f64>,
    measurement: Option<crate::measurement::Measurement>,
    grid_timing: Option<crate::measurement::GridTiming>,
    caption_probe: Option<crate::caption::Probe>,
    /// With the title bar merged in: the stretch of the top row that is
    /// empty, from and to, in points.
    caption_gap: Option<(f32, f32)>,
    keymap: Keymap,
    shortcut_editor: shortcuts::Editor,
    /// Photo files are only written in normal use, never in tests or verification.
    files_writable: bool,
    /// A timed run that reads the photos' keywords and ratings as a real
    /// session does (`--read-files`), still without writing to them.
    reads_files: bool,
    review_writer: Sender<ReviewJob>,
    review_written: Receiver<ReviewWritten>,
    review_import_changed: bool,
    /// Ratings saved in the folder's photos are being read.
    review_import_running: bool,
    /// Direction of the last previous/next step, for neighbor preloading.
    last_step: isize,
    /// Height of the information panel's rating row, measured each frame.
    rating_block_height: f32,
    /// F11: the window is fullscreen but keeps its layout (`fullscreen` is F,
    /// the photo-only fullscreen).
    window_fullscreen: bool,
    /// Whether the window was fullscreen when it was last looked at.
    #[cfg(target_os = "macos")]
    was_fullscreen: Option<bool>,
    /// `logic` has looked for news already in this pass.
    #[cfg(not(windows))]
    polled: bool,
    /// The menu bar is in the top row. On a Mac it is at the top of the
    /// screen.
    menus_in_window: bool,
    /// What was chosen there, and keys that are as good, until they are done.
    #[cfg(target_os = "macos")]
    waiting: VecDeque<mac_menus::Waiting>,
    stirred: rest::Stirred,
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
    /// Where browsing happens, and where leaving another view comes back to:
    /// the grid, or the photo with the filmstrip.
    home: FolderView,
    grid: grid::GridUi,
    sorting: sorting::SortUi,
    /// The folder tree on the left.
    folders: folders::FoldersUi,
    /// The folder that was opened has no photos (and is not a mistake to
    /// report: it may only hold other folders).
    empty_folder: bool,
    stats: stats::StatsUi,
    map: map::MapUi,
    /// Photos selected beside the current one (Ctrl/Shift+click).
    selection: Selection,
    /// What the open filmstrip right-click menu acts on.
    menu_targets: Vec<PathBuf>,
    /// Waits for the system to make the app the default for photos.
    #[cfg(not(windows))]
    becoming_default: Option<Receiver<platform::MadeDefault>>,
    transfer_tx: Sender<TransferResult>,
    transfer_rx: Receiver<TransferResult>,
    /// A copy or move is running in the background; for a move, the photos
    /// it is taking away (they cannot be rated until it is done).
    transferring: Option<HashSet<PathBuf>>,
    /// The thumbnail clicked last, so a double-click needs both clicks on it.
    last_tile_click: Option<PathBuf>,
    /// Set while the window is starting; see [`Startup`].
    startup: Option<Startup>,
    /// The keyword list and the Keywords tab of the right panel.
    kw: keyword_panel::KeywordUi,
    /// Which tab the right panel shows.
    side_tab: place::SideTab,
    /// Positions that wait to be written, and the Location tab.
    place: place::PlaceUi,
    /// Counts the changes to positions and to which photos are shown; what
    /// is worked out from them (the map's markers) is kept until it moves.
    positions_rev: u64,
    /// The colour wheel of the shown picture: which picture (and for which
    /// appearance) it was worked out for.
    scope: Option<((usize, bool), TextureHandle)>,
    /// Changes sent to the writer whose outcome has not come back, and when
    /// one last did.
    writes_waiting: std::cell::Cell<usize>,
    writer_active: std::cell::Cell<Instant>,
    /// The window closes once the writer is done.
    close_after_writing: bool,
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
        configure(&ctx, &settings.preferences.appearance);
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
        // Ratings and keywords are written to photos off the UI thread. Rapid
        // changes to one photo are merged into a single rewrite of the file.
        let (review_writer, review_jobs) = mpsc::channel::<ReviewJob>();
        let (written_tx, review_written) = mpsc::channel();
        let writer_ctx = ctx.clone();
        // A photo's kept thumbnail follows it through the program's own
        // writes (not in the app's tests, as for the loader).
        let thumb_store = settings.path.parent().filter(|_| !cfg!(test)).map(|folder| folder.join("store"));
        let _ = thread::Builder::new()
            .name("review-writer".into())
            .spawn(move || {
                while let Ok((path, edit)) = review_jobs.recv() {
                    let mut pending = vec![(path, edit, 1)];
                    thread::sleep(Duration::from_millis(150));
                    while let Ok((path, edit)) = review_jobs.try_recv() {
                        match pending.iter_mut().find(|(earlier, _, _)| earlier == &path) {
                            Some((_, earlier, jobs)) => {
                                earlier.merge(edit);
                                *jobs += 1;
                            }
                            None => pending.push((path, edit, 1)),
                        }
                    }
                    for (path, edit, jobs) in pending {
                        // A photo that refuses one part still takes the others.
                        let before = thumb_store.as_ref().and_then(|_| crate::thumb_store::key(&path));
                        let (storage, failed) = review_xmp::write_parts(&path, &edit);
                        if let (Some(store), Some(before), Some(Storage::Embedded)) = (&thumb_store, before, storage) {
                            crate::thumb_store::restamp(store, &path, before);
                        }
                        let failures = failed
                            .into_iter()
                            .map(|(part, error)| WriteFailure {
                                part,
                                text: platform::reason(&error),
                                refusal: review_xmp::refusal(&error),
                            })
                            .collect();
                        let metadata = edit.position.and_then(|_| decode::read_metadata_full(&path).ok());
                        let written = ReviewWritten { path, jobs, storage, failures, metadata };
                        if written_tx.send(written).is_err() {
                            return;
                        }
                        writer_ctx.request_repaint();
                    }
                }
            });
        let (transfer_tx, transfer_rx) = mpsc::channel();
        crate::decode::RAW_DEVELOP.store(
            settings.preferences.raw_develop,
            Ordering::Relaxed,
        );
        let keyword_list =
            crate::keyword_list::KeywordList::load(settings.path.with_file_name("keywords.json"));
        let keymap = Keymap::new(&settings.preferences.shortcuts);
        let now = Instant::now();
        // The panel on the right of the folder views, as it was left.
        let info = settings.browsing.info;
        let mut app = Self {
            keymap,
            shortcut_editor: shortcuts::Editor::default(),
            files_writable: false,
            reads_files: false,
            review_writer,
            review_written,
            review_import_changed: false,
            review_import_running: false,
            last_step: 1,
            rating_block_height: 70.,
            window_fullscreen: false,
            #[cfg(target_os = "macos")]
            was_fullscreen: None,
            #[cfg(not(windows))]
            polled: false,
            menus_in_window: true,
            #[cfg(target_os = "macos")]
            waiting: VecDeque::new(),
            stirred: rest::Stirred::watch(&ctx),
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
            home: if settings.browsing.view == "grid" { FolderView::Grid } else { FolderView::Photo },
            grid: grid::GridUi::default(),
            sorting: sorting::SortUi::default(),
            folders: folders::FoldersUi::default(),
            empty_folder: false,
            stats: stats::StatsUi::default(),
            map: map::MapUi::default(),
            selection: Selection::default(),
            menu_targets: Vec::new(),
            #[cfg(not(windows))]
            becoming_default: None,
            transfer_tx,
            transfer_rx,
            transferring: None,
            last_tile_click: None,
            startup: None,
            kw: keyword_panel::KeywordUi::new(keyword_list),
            side_tab: place::SideTab::default(),
            place: place::PlaceUi::default(),
            positions_rev: 0,
            scope: None,
            writes_waiting: std::cell::Cell::new(0),
            writer_active: std::cell::Cell::new(now),
            close_after_writing: false,
            ctx: ctx.clone(),
            title_bar: None,
            loader: {
                let loader = Loader::new(ctx);
                // Beside the settings, as the records. Not in the app's
                // tests: they decode throwaway photos in folders they delete,
                // and a thumbnail being written would race with that.
                if let Some(folder) = settings.path.parent().filter(|_| !cfg!(test)) {
                    loader.keep_thumbnails_in(folder.join("store"));
                }
                loader
            },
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
            thumb_room: grid::THUMB_ROOM,
            thumb_keep: HashSet::new(),
            thumb_quick: HashSet::new(),
            thumb_order: VecDeque::new(),
            view: View::default(),
            focused: false,
            fullscreen: false,
            info,
            viewer_info: false,
            metadata_search: String::new(),
            information_request,
            information_rx,
            information_cache: HashMap::new(),
            information_order: VecDeque::new(),
            information_pending: HashSet::new(),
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
            records: HashMap::new(),
            record_folders: HashSet::new(),
            records_unsaved: BTreeSet::new(),
            record_writer: None,
            upkeep: None,
            upkeep_after: None,
            prepare_sample: None,
            prepare_quiet_from: Instant::now(),
            preparer: None,
            prepare_shared: Arc::default(),
            prepare_shown: Arc::default(),
            meta_token: Arc::new(AtomicU64::new(0)),
            meta_tx,
            meta_rx,
            meta_total: 0,
            meta_done: 0,
            record_pass: false,
            scan_tx,
            scan_rx,
            scan_token: 0,
            scan_done: 0,
            ipc_rx,
            message: String::new(),
            message_until: now,
            error: String::new(),
            help: false,
            about: false,
            about_icon: None,
            capture,
            first_painted: None,
            measurement: None,
            grid_timing: None,
            caption_probe: None,
            caption_gap: None,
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
    /// The notice, at the bottom of the window being drawn: the main
    /// window, and the location editor's own, where it is likely about
    /// what was just done there.
    fn notice_area(&self, ctx: &Context) {
        if Instant::now() < self.message_until {
            egui::Area::new(Id::unique("feedback"))
                .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0., -28.))
                .order(egui::Order::Tooltip)
                // A notice can lie over buttons (Apply under the location
                // editor's list): it must not take their clicks.
                .interactable(false)
                .show(ctx, |ui| {
                    egui::Frame::popup(ui.style())
                        .inner_margin(10)
                        .show(ui, |ui| {
                            ui.label(&self.message);
                        });
                });
        }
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
            self.notice(tf("notice.preferences_failed", &[("error", &platform::reason(&e))]));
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
        // Positions that wait belong to this folder: they are asked about first.
        if self.positions_wait() {
            self.place.ask = Some(place::After::Open(paths, external, self.folders.from_tree));
            return;
        }
        // The location editor's list belongs to the folder that is left,
        // and so does what was proposed there.
        self.leave_location_editor();
        self.place.nearby.clear();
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
        self.record_pass = false;
        self.review_import_running = false;
        self.scan_token += 1;
        let first = paths[0].clone();
        let selected = if first.is_file() && library::is_image(&first) {
            Some(first.clone())
        } else {
            None
        };
        // A photo that is opened is shown; a folder is browsed where
        // browsing was done last.
        let view_before = self.folder_view;
        if selected.is_some() && self.folder_view == FolderView::Grid {
            self.folder_view = FolderView::Photo;
        } else if selected.is_none() && self.folder_view == FolderView::Photo && !self.focused {
            self.folder_view = self.home;
        }
        if self.folders.again {
            self.folder_view = view_before;
        }
        self.grid_ask_again();
        self.loader.try_failed_again();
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
            // A walk through the tree would fill the recent folders.
            if self.folders.from_tree {
                self.settings.last_folder = parent.to_string_lossy().into_owned();
            } else {
                self.settings.remember_folder(&parent.to_string_lossy());
            }
            let folders: Vec<PathBuf> = paths.iter().filter(|path| path.is_dir()).cloned().collect();
            self.folders.chosen = if folders.is_empty() { vec![parent.clone()] } else { folders };
            // Folders left out of a shown one go with it.
            let chosen = &self.folders.chosen;
            self.folders.left_out.retain(|left| chosen.iter().any(|shown| left != shown && left.starts_with(shown)));
            self.folders.current = Some(parent);
            if !self.folders.from_tree {
                self.folders_adopt(&paths);
                self.folders_reveal();
            }
        }
        self.empty_folder = false;
        let tx = self.scan_tx.clone();
        let context = self.ctx.clone();
        let token = self.scan_token;
        // A folder comes with the folders inside it, unless that is
        // switched off. A photo comes with those beside it.
        let inside = self.settings.browsing.subfolders;
        let (chosen, left_out) = (self.folders.chosen.clone(), self.folders.left_out.clone());
        let (store, known) = (self.record_store_dir(), self.record_folders.clone());
        let preparing = self.prepare_shared.clone();
        thread::spawn(move || {
            let result = (|| {
                let mut files = Vec::new();
                if paths.len() == 1 {
                    if first.is_dir() {
                        files =
                            library::discover_images(&first, inside).map_err(|e| platform::reason(&e))?;
                    } else {
                        files = library::discover_siblings(&first).map_err(|e| platform::reason(&e))?;
                    }
                } else {
                    for p in paths {
                        if p.is_dir() {
                            files.extend(
                                library::discover_images(&p, inside).map_err(|e| platform::reason(&e))?,
                            );
                        } else if library::is_image(&p) {
                            files.push(p);
                        }
                    }
                }
                let mut seen = HashSet::new();
                files.retain(|p| seen.insert(p.clone()));
                // Folders inside a shown one that were taken out again.
                if !left_out.is_empty() {
                    files.retain(|p| p.parent().is_some_and(|folder| library::folder_shown(folder, &chosen, &left_out, inside)));
                }
                Ok(files)
            })();
            let stored = match (&result, &store) {
                (Ok(files), Some(store)) => {
                    // From now on the program writes these folders' records,
                    // not the preparer; told before their files are read, so
                    // that it writes none the program would not take in.
                    preparing.skip.lock().unwrap().extend(files.iter().filter_map(|photo| photo.parent().map(Path::to_path_buf)));
                    record_store::load_folders(store, files, &known)
                }
                _ => Vec::new(),
            };
            let shown: HashSet<PathBuf> = match &result {
                Ok(files) => files.iter().filter_map(|photo| photo.parent().map(Path::to_path_buf)).collect(),
                Err(_) => HashSet::new(),
            };
            let _ = tx.send((token, result, selected, stored));
            context.request_repaint();
            // When these folders were last used, for the store's limit: after
            // the photos went to the window, which should not wait for it.
            if let Some(store) = &store {
                for folder in shown {
                    let _ = crate::store_keeper::mark_used(store, &folder);
                }
            }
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
                self.positions_rev += 1;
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
            .send_viewport_cmd(egui::ViewportCommand::Title(window_title(&path)));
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
        // In a place opened on the map, among its photos.
        if let Some(path) = self.place_step(step) {
            self.select(path);
            return;
        }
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
        // The colour wheel is worked out again for the new picture.
        self.scope = None;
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
    /// A photo's thumbnail and its size in pixels, if it has been loaded.
    /// The texture knows its size, so a loaded tile costs no look at the
    /// loader's cache (which checks the file on disk each time).
    fn thumb(&self, path: &Path) -> Option<(egui::TextureId, Vec2)> {
        self.thumbs.get(path).map(|texture| (texture.id(), texture.size_vec2()))
    }
    /// The same, asking the loader for a thumbnail that is missing or is
    /// only the photo's embedded picture so far.
    fn ensure_thumb(&mut self, path: &Path) -> Option<(egui::TextureId, Vec2)> {
        let shown = self.thumb(path);
        if shown.is_some() && !self.thumb_quick.contains(path) {
            return shown;
        }
        if let Some(data) = self.loader.thumbnail(path) {
            self.store_thumb(path.to_path_buf(), &data);
            return self.thumb(path);
        }
        self.loader.request_thumbnail(path, shown.is_none());
        shown
    }
    /// A quick picture (the photo's embedded one) is shown until the real
    /// thumbnail comes, never in its place.
    fn store_quick_thumb(&mut self, path: PathBuf, data: &Decoded) {
        if !self.thumbs.contains_key(&path) {
            self.store_thumb(path.clone(), data);
            self.thumb_quick.insert(path);
        }
    }
    fn store_thumb(&mut self, path: PathBuf, data: &Decoded) {
        self.thumb_quick.remove(&path);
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
        // The oldest go first, but never one the grid has in view: it would
        // be asked for again at once.
        let mut spared = 0;
        while self.thumb_order.len() > self.thumb_room && spared < self.thumb_order.len() {
            let Some(old) = self.thumb_order.pop_front() else { break };
            if self.thumb_keep.contains(&old) {
                self.thumb_order.push_back(old);
                spared += 1;
            } else {
                self.thumbs.remove(&old);
                self.thumb_quick.remove(&old);
            }
        }
    }
    fn poll(&mut self) {
        #[cfg(target_os = "macos")]
        self.menu_bar_step();
        while let Ok((path, metadata)) = self.information_rx.try_recv() {
            self.information_pending.remove(&path);
            self.information_order.retain(|p| p != &path);
            self.information_order.push_back(path.clone());
            self.information_cache.insert(path, metadata);
            while self.information_order.len() > 32 {
                if let Some(old) = self.information_order.pop_front() {
                    self.information_cache.remove(&old);
                }
            }
        }
        let mut positions_read = false;
        while let Ok(written) = self.review_written.try_recv() {
            let path = written.path;
            self.writes_waiting.set(self.writes_waiting.get().saturating_sub(written.jobs));
            self.writer_active.set(Instant::now());
            // The panel re-reads the file so its XMP section shows the new values.
            if matches!(written.storage, Some(Storage::Embedded | Storage::Sidecar)) {
                self.information_cache.remove(&path);
                self.records.remove(&path);
            }
            // The window stays when something could not be written.
            self.close_after_writing &= written.failures.is_empty();
            for failure in written.failures {
                match failure.part {
                    review_xmp::Part::Keywords => self.keywords_not_written(&path, failure.refusal, &failure.text),
                    review_xmp::Part::Position => self.position_not_written(&path, failure.refusal, &failure.text),
                    review_xmp::Part::Review => self.notice(tf(
                        "notice.rating_not_in_file",
                        &[("file", &file_name(&path)), ("error", &failure.text)],
                    )),
                }
            }
            if let Some(metadata) = written.metadata {
                positions_read |= self.position_read(&path, metadata);
            }
        }
        if positions_read {
            self.positions_changed();
        }
        self.poll_keyword_folder();
        while let Ok(paths) = self.ipc_rx.try_recv() {
            if !paths.is_empty() {
                self.open_paths(paths, true);
            }
            self.come_forward();
        }
        while let Ok((token, result, preferred, stored)) = self.scan_rx.try_recv() {
            if token != self.scan_token {
                continue;
            }
            self.scan_done = token;
            self.take_stored_records(stored);
            match result {
                Ok(paths) if !paths.is_empty() => {
                    self.paths = paths;
                    self.sort_folder_changed();
                    // What the photos hold, before the order asks for it:
                    // read for photos new to this session or changed since.
                    self.read_folder_records();
                    // The folder is read in order of name.
                    if self.sort_key() != sorting::SortKey::Name || self.settings.browsing.descending {
                        self.order_paths();
                    }
                    self.facets_dirty = true;
                    self.apply_filter(preferred);
                    self.keywords_folder_changed();
                    // Ratings from the files may still change the order.
                    self.sorting.waiting |= self.sort_key() == sorting::SortKey::Rating && self.review_import_running;
                }
                Ok(_) => {
                    self.clear_selection();
                    self.paths.clear();
                    self.visible.clear();
                    self.facets_dirty = true;
                    self.empty_folder = true;
                    // In the tree, a folder that only holds other folders
                    // is an everyday click; the photo area says it is empty.
                    if !self.folders_showing() {
                        self.notice(t("notice.no_supported"));
                    }
                }
                Err(e) => self.notice(tf("notice.folder_failed", &[("error", &e)])),
            }
        }
        while let Ok(result) = self.loader.receiver.try_recv() {
            if result.quick {
                if let Ok(data) = &result.result {
                    self.store_quick_thumb(result.path, data);
                }
                continue;
            }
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
        let (mut changed, mut pass_done) = (false, false);
        while let Ok((token, found, last)) = self.meta_rx.try_recv() {
            // A pass that a newer one replaced still fills the records; only
            // the newest one counts.
            let newest = token == self.meta_token.load(Ordering::Relaxed);
            let read = found.iter().any(|found| matches!(found.answer, records::Answer::Read { .. }));
            for found in found {
                if newest && found.counted {
                    self.meta_done += 1;
                    changed = true;
                }
                self.record_found(found);
            }
            if read {
                self.positions_rev += 1;
                self.facets_dirty = true;
                changed = true;
            }
            pass_done |= newest && last;
        }
        if changed && self.filter.needs_metadata() {
            self.apply_filter(None);
        }
        if changed && self.meta_done >= self.meta_total && self.sort_key() == sorting::SortKey::Captured {
            self.sort_data_read();
        }
        if pass_done {
            self.record_pass = false;
            self.review_import_running = false;
            if self.sort_key() == sorting::SortKey::Rating {
                self.sort_data_read();
            }
        }
        // Ratings taken from the files are saved once no pass is under way,
        // also those a replaced pass took in.
        if !self.record_pass && std::mem::take(&mut self.review_import_changed) {
            if let Err(error) = self.reviews.persist() {
                self.notice(tf("notice.import_failed", &[("error", &platform::reason(&error))]));
            }
            if self.filter.active() {
                self.apply_filter(None);
            }
        }
        self.save_records_step();
        self.poll_upkeep();
        self.poll_sorting();
        self.poll_folders();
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
        #[cfg(not(windows))]
        match self.becoming_default.as_ref().map(Receiver::try_recv) {
            Some(Ok(made)) => {
                self.becoming_default = None;
                self.became_default(made);
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => self.becoming_default = None,
            _ => (),
        }
        while let Ok((mode, destination, report)) = self.transfer_rx.try_recv() {
            self.transferring = None;
            self.transfer_done(mode, &destination, report);
        }
        self.compare_poll();
        if self.slideshow && Instant::now() >= self.slide_due && self.image.is_some() {
            if let Some(next) = self.place_next_around() {
                self.selection.clear();
                self.select(next);
            } else if let Some(i) = self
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
    /// The window shows itself: it has something new, or something to ask.
    fn come_forward(&self) {
        #[cfg(not(windows))]
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        // The window toolkit leaves a hidden app hidden.
        #[cfg(target_os = "macos")]
        platform::come_forward();
        // Under Wayland no window can put itself in front. The desktop tells
        // the user then that this one is waiting.
        #[cfg(target_os = "linux")]
        if self.ctx.input(|input| input.viewport().focused) != Some(true) {
            self.ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational));
        }
    }
    /// Before each drawing, and alone while the window is covered or in the
    /// Dock: photos opened from outside, results of the work in the
    /// background and closing do not wait until somebody looks.
    #[cfg(not(windows))]
    fn go_on_unseen(&mut self, ctx: &Context) {
        self.poll();
        self.polled = true;
        self.guard_close(ctx);
        if let Some(due) = self.preview_due {
            ctx.request_repaint_after(due.saturating_duration_since(Instant::now()).max(Duration::from_millis(1)));
        }
    }
    fn apply_filter(&mut self, preferred: Option<PathBuf>) {
        // A rule on what can be proposed needs it worked out first.
        self.could_up_to_date();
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
        self.positions_rev += 1;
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
    /// Make sure the details of every photo in the folder are read or being
    /// read, for metadata rules, the Filter panel's suggestions, the map and
    /// sorting. Opening a folder reads them; this reads photos that came
    /// into it since. Cheap when nothing is missing: drawing code calls it.
    fn ensure_index(&mut self) {
        if self.record_pass || self.meta_done < self.meta_total {
            return;
        }
        let missing: Vec<_> = self
            .paths
            .iter()
            .filter(|p| !self.metadata.contains_key(*p))
            .cloned()
            .collect();
        if !missing.is_empty() {
            self.read_records(missing);
        }
    }
    /// Read what the folder's photos hold: each photo once per session, and
    /// again only when it or its sidecar changed since.
    fn read_folder_records(&mut self) {
        self.read_records(self.paths.clone());
    }
    /// A record pass over `paths`, in the background, replacing any pass
    /// that is under way. Photos with a complete record are only checked
    /// for changes.
    fn read_records(&mut self, paths: Vec<PathBuf>) {
        let token = self.meta_token.fetch_add(1, Ordering::Relaxed) + 1;
        // Tests and verification runs read the details, never the files'
        // ratings and keywords.
        let files = self.files_writable || self.reads_files;
        let jobs: Vec<records::Job> =
            paths.into_iter().map(|path| records::Job { known: self.record_stamp(&path, files), path }).collect();
        self.meta_done = 0;
        self.meta_total = jobs.iter().filter(|job| job.known.is_none()).count();
        self.record_pass = !jobs.is_empty();
        self.review_import_running =
            files && jobs.iter().any(|job| review_xmp::storage(&job.path) != Storage::LibraryOnly);
        if jobs.is_empty() {
            return;
        }
        let epoch = self.meta_token.clone();
        let tx = self.meta_tx.clone();
        let ctx = self.ctx.clone();
        let started = thread::Builder::new().name("photo-records".into()).spawn(move || {
            records::run(
                jobs,
                files,
                || epoch.load(Ordering::Relaxed) == token,
                |found, last| {
                    let sent = tx.send((token, found, last)).is_ok();
                    ctx.request_repaint();
                    sent
                },
            );
        });
        if started.is_err() {
            (self.meta_total, self.record_pass, self.review_import_running) = (0, false, false);
        }
    }
    /// The stamp a photo was read with, if its record has every part this
    /// session reads; else `None`, and the photo is read.
    fn record_stamp(&self, path: &Path, files: bool) -> Option<records::Stamp> {
        let known = self.records.get(path)?;
        let file_part = !files
            || review_xmp::storage(path) == Storage::LibraryOnly
            || (known.file.is_some() && self.kw.photos.contains_key(path));
        (self.metadata.contains_key(path) && file_part).then_some(known.stamp)
    }
    /// One photo's answer from a record pass. A file's rating and flag join
    /// the library while ratings are also written to the files, as every
    /// pass did when it read them anew.
    fn record_found(&mut self, found: records::Found) {
        let records::Found { path, stamp, answer, .. } = found;
        let file_review = match answer {
            records::Answer::Unchanged => self.records.get(&path).and_then(|known| known.file.clone()),
            records::Answer::Read { details, file } => {
                self.metadata.insert(path.clone(), details);
                let review = file.map(|(review, keywords)| {
                    self.keywords_read(path.clone(), keywords);
                    review
                });
                match stamp {
                    Some(stamp) => {
                        self.records.insert(path.clone(), records::Known { stamp, file: review.clone(), edited: false });
                        if let Some(folder) = path.parent() {
                            self.records_unsaved.insert(folder.to_path_buf());
                        }
                    }
                    None => {
                        self.records.remove(&path);
                    }
                }
                review
            }
        };
        if let Some(review) = file_review.filter(|review| !review.is_empty()) {
            if self.settings.preferences.write_xmp {
                self.review_import_changed |= self.reviews.merge_from_file(&path, review.rating, review.flag);
            }
        }
    }
    /// Where records are kept on disk: beside the settings, so tests and
    /// verification runs keep theirs apart.
    fn record_store_dir(&self) -> Option<PathBuf> {
        Some(self.settings.path.parent()?.join("store"))
    }
    /// Records kept on disk for folders shown for the first time this
    /// session. They are used as if read in this session: the pass that
    /// follows reads only photos changed since. A photo already known keeps
    /// what this session holds.
    fn take_stored_records(&mut self, folders: Vec<(PathBuf, Vec<record_store::Stored>)>) {
        let mut taken = false;
        for (folder, photos) in folders {
            self.record_folders.insert(folder);
            for record_store::Stored { path, stamp, details, file } in photos {
                if self.records.contains_key(&path) || self.metadata.contains_key(&path) {
                    continue;
                }
                let review = file.map(|(review, keywords)| {
                    self.keywords_read(path.clone(), keywords);
                    review
                });
                self.metadata.insert(path.clone(), details);
                self.records.insert(path, records::Known { stamp, file: review, edited: false });
                taken = true;
            }
        }
        if taken {
            self.positions_rev += 1;
            self.facets_dirty = true;
        }
    }
    /// Writes the records of one folder that has some read since its file
    /// was written: one folder per frame, once no pass is reading and no
    /// rating or keyword is on its way into a file (keywords in memory are
    /// taken back when writing them fails).
    /// A folder whose file is not taken in yet (a photo read before the scan
    /// that lists its folder ended) waits for it.
    fn save_records_step(&mut self) {
        if self.record_pass || self.writes_waiting.get() > 0 {
            return;
        }
        let mut ready = self.records_unsaved.iter().filter(|folder| self.record_folders.contains(*folder));
        if let Some(folder) = ready.next().cloned() {
            let more = ready.next().is_some();
            self.records_unsaved.remove(&folder);
            self.save_folder_records(&folder);
            if more {
                self.ctx.request_repaint();
            }
        }
    }
    fn save_folder_records(&mut self, folder: &Path) {
        let Some(store) = self.record_store_dir().filter(|_| self.record_folders.contains(folder)) else {
            return;
        };
        let records = self.records.iter().filter(|(path, known)| path.parent() == Some(folder) && !known.edited).filter_map(|(path, known)| {
            Some(record_store::Record {
                path,
                stamp: &known.stamp,
                details: self.metadata.get(path)?,
                file: known.file.as_ref().zip(self.kw.photos.get(path)),
            })
        });
        if let Some(snapshot) = record_store::snapshot(&store, folder, records) {
            self.record_writer.get_or_insert_with(record_store::Writer::start).send(snapshot);
        }
    }
    /// Writes every folder's records not yet written and waits until they
    /// are: the program is closing. Not while a rating or keyword is still on
    /// its way into a file; those photos are read again next time.
    fn finish_record_writes(&mut self) {
        if self.writes_waiting.get() == 0 {
            for folder in std::mem::take(&mut self.records_unsaved) {
                self.save_folder_records(&folder);
            }
        }
        if let Some(writer) = self.record_writer.take() {
            writer.finish();
        }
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
        if let Some(photo) = self.review_target() {
            self.rate_photos(&[photo], rating);
        }
    }
    fn set_flag(&mut self, flag: &str) {
        if let Some(photo) = self.review_target() {
            self.flag_photos(&[photo], flag);
        }
    }
    /// Give `photos` one rating: the keys rate the photo in view, a menu
    /// the photos it was opened for (the selection).
    pub(super) fn rate_photos(&mut self, photos: &[PathBuf], rating: u8) {
        for photo in photos {
            if self.moving(photo) {
                continue;
            }
            let before = self.reviews.rating(photo);
            match self.reviews.set_rating(photo, rating) {
                Ok(()) => {
                    if before != rating {
                        self.write_review_to_file(photo);
                    }
                    self.review_changed(photo);
                }
                Err(e) => {
                    self.notice(tf("notice.rating_failed", &[("error", &platform::reason(&e))]));
                    return;
                }
            }
        }
    }
    /// Give `photos` one flag, as `rate_photos` does a rating.
    pub(super) fn flag_photos(&mut self, photos: &[PathBuf], flag: &str) {
        for photo in photos {
            if self.moving(photo) {
                continue;
            }
            let before = self.reviews.flag(photo).to_owned();
            match self.reviews.set_flag(photo, flag) {
                Ok(()) => {
                    if before != flag {
                        self.write_review_to_file(photo);
                    }
                    self.review_changed(photo);
                }
                Err(e) => {
                    self.notice(tf("notice.flag_failed", &[("error", &platform::reason(&e))]));
                    return;
                }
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
        // In a place opened on the map, the next of its photos; at its end
        // the photo stays.
        let next = match self.place_step(1) {
            Some(next) => Some(next).filter(|next| self.current.as_ref() != Some(next)),
            None => self
                .current
                .as_ref()
                .and_then(|p| self.visible.iter().position(|x| x == p))
                .and_then(|i| self.visible.get(i + 1))
                .cloned(),
        };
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
        let review = Some((self.reviews.rating(path), self.reviews.flag(path).to_owned()));
        self.send_write(path, review_xmp::Edit { review, ..Default::default() });
    }
    /// Queue a change to a photo's file. The window does not close while
    /// one is on its way.
    fn send_write(&self, path: &Path, edit: review_xmp::Edit) {
        if self.review_writer.send((path.to_path_buf(), edit)).is_ok() {
            self.writes_waiting.set(self.writes_waiting.get() + 1);
            self.writer_active.set(Instant::now());
        }
    }
    fn export(&mut self) {
        if self.paths.is_empty() {
            return;
        }
        match platform::save_csv_path() {
            Ok(Some(path)) => match self.reviews.export_csv(&self.paths, &path) {
                Ok(()) => self.notice(t("notice.exported")),
                Err(e) => self.notice(platform::reason(&e)),
            },
            Ok(None) => (),
            Err(e) => self.notice(e),
        }
    }
    /// Show or hide the GPS badge on the filmstrip's thumbnails. The photos'
    /// positions are read in the background the first time.
    /// The photos' keywords under their thumbnails, or not.
    fn toggle_tile_keywords(&mut self) {
        self.settings.preferences.tile_keywords = !self.settings.preferences.tile_keywords;
        self.save_settings();
        self.scroll_to_current = true;
    }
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
        // A photo that leaves the folder would leave its new position behind.
        if mode == transfer::Mode::Move && photos.iter().any(|photo| self.place.pending.contains_key(photo)) {
            self.notice(t("position.apply_first"));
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
            // A photo copied over another one is read again.
            self.records.remove(to);
            self.metadata.remove(to);
        }
        if carried {
            if let Err(error) = self.reviews.persist() {
                self.notice(tf("notice.rating_failed", &[("error", &platform::reason(&error))]));
            }
        }
        if moving && !report.done.is_empty() {
            let gone: HashSet<PathBuf> = report.done.iter().map(|(from, _)| from.clone()).collect();
            self.location_rows_gone(&gone);
            self.positions_rev += 1;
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
            self.records.retain(|p, _| !gone.contains(p));
            self.kw.photos.retain(|p, _| !gone.contains(p));
            self.thumbs.retain(|p, _| !gone.contains(p));
            self.thumb_quick.retain(|p| !gone.contains(p));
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
    /// The colour behind a photo: in the photo view, Compare, the map and
    /// fullscreen.
    pub(super) fn photo_background(&self) -> Color32 {
        photo_background(&self.settings.preferences.background)
    }
    /// Whether what lies on the photo area is drawn with the dark set: on a
    /// dark background, also in the light appearance.
    pub(super) fn photo_dark(&self) -> bool {
        let background = self.photo_background();
        pal().dark || u32::from(background.r()) + u32::from(background.g()) + u32::from(background.b()) < 3 * 128
    }
    /// Nothing has been opened: no photo, no folder, and none on its way
    /// (a folder that is still being read counts as open). The window then
    /// shows the welcome and leaves out what needs photos: the filmstrip,
    /// the filter, the position and the zoom.
    pub(super) fn nothing_open(&self) -> bool {
        self.current.is_none() && self.paths.is_empty() && self.folders.current.is_none()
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
    /// The grid or the photo with the filmstrip becomes the place to browse.
    fn show_home(&mut self, view: FolderView) {
        if self.home != view {
            self.home = view;
            self.settings.browsing.view = if view == FolderView::Grid { "grid" } else { "photo" }.into();
            self.save_settings();
        }
        self.browser();
    }
    /// Back to browsing the folder, from any other view.
    fn browser(&mut self) {
        self.end_compare();
        self.folder_view = self.home;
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
        if matches!(view, FolderView::Statistics | FolderView::Map) {
            self.ensure_index();
        }
    }
    fn toggle_folder_view(&mut self, view: FolderView) {
        if self.folder_view == view {
            self.folder_view = self.home;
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
    /// The green button of a Mac's window switches fullscreen without asking
    /// the app.
    #[cfg(target_os = "macos")]
    fn follow_fullscreen(&mut self, ctx: &Context) {
        let now = ctx.input(|i| i.viewport().fullscreen);
        if std::mem::replace(&mut self.was_fullscreen, now) == now {
            return;
        }
        let now = now.unwrap_or(false);
        if now != (self.fullscreen || self.window_fullscreen) {
            self.window_fullscreen = now;
            if self.fullscreen {
                self.set_fullscreen(false);
            }
        }
    }
    fn toggle_info(&mut self) {
        if self.focused || self.fullscreen {
            self.viewer_info = !self.viewer_info
        } else {
            self.set_info(!self.info);
        }
    }
    /// Shows or hides the panel on the right of the folder views, and
    /// keeps that for the next start. (The photo view's own panel starts
    /// closed each time the photo view is entered.)
    fn set_info(&mut self, shown: bool) {
        self.info = shown;
        if self.settings.browsing.info != shown {
            self.settings.browsing.info = shown;
            self.save_settings();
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
        if self.about {
            if self.ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                self.about = false;
            }
            return;
        }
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
            #[cfg(target_os = "macos")]
            if !again {
                self.command_keys(false);
            }
            return;
        }
        // The menus of a Mac are grey until this is answered, and so are the
        // keys they show.
        #[cfg(target_os = "macos")]
        if self.asks_first() {
            return;
        }
        if self.dialogs.busy()
            || self.kw.confirm.is_some()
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
            #[cfg(target_os = "macos")]
            self.command_keys(false);
            return;
        }
        self.grid_keys();
        self.location_keys();
        self.map_keys();
        for command in self.pressed_commands(|_, _| true) {
            self.run_command(command);
        }
    }
    /// The commands whose keys were pressed in the window being drawn, of
    /// those that are `wanted`.
    fn pressed_commands(&self, wanted: impl Fn(egui::Key, egui::Modifiers) -> bool) -> Vec<Command> {
        let ctx = self.ctx.clone();
        let keymap = &self.keymap;
        ctx.input_mut(|input| {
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
                let Some(command) = keymap.find(*key, *physical_key, *modifiers).filter(|_| wanted(*key, *modifiers)) else {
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
        })
    }
    fn run_command(&mut self, command: Command) {
        // In its own window the editor answers its keys and no others: the
        // rest belongs to the main window.
        if self.location_editing() && (!self.location_command(command) || !self.place.embedded) {
            // On a Mac the menu bar is there in front of both.
            #[cfg(target_os = "macos")]
            if !self.place.embedded {
                self.key_for_the_main_window(command);
            }
            return;
        }
        if self.map_command(command) {
            return;
        }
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
            Command::Grid => self.show_home(FolderView::Grid),
            Command::Photo => self.show_home(FolderView::Photo),
            Command::Compare => self.toggle_compare(),
            Command::CompareSwap => self.swap_compare(),
            Command::CompareMakeSelect => self.make_select(),
            Command::Statistics => self.toggle_folder_view(FolderView::Statistics),
            Command::Map => self.toggle_folder_view(FolderView::Map),
            Command::GpsMarkers => self.toggle_gps_markers(),
            Command::TileKeywords => self.toggle_tile_keywords(),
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
                } else if matches!(self.folder_view, FolderView::Statistics | FolderView::Map) {
                    self.folder_view = self.home;
                    self.scroll_to_current = true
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
            Command::InfoOverlay => self.step_overlay(),
            Command::Keywords => self.show_keywords(),
            Command::Location => self.open_location_editor(Vec::new()),
            Command::Folders => self.toggle_folders(),
            Command::Subfolders => self.toggle_subfolders(),
            Command::UndoKeywords => self.undo_keywords(),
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
            Command::Preferences => self.open_preferences(),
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
        // The location editor's arrows walk its list.
        if let Some(editor) = self.place.editor.as_ref().filter(|_| self.location_editing()) {
            let at = editor.active.as_ref().and_then(|active| editor.photos.iter().position(|photo| photo == active));
            return (at.map_or(0, |at| at + 1), editor.photos.len());
        }
        // In a place opened on the map, its photos.
        if let Some(position) = self.place_position() {
            return position;
        }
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
        let color = if filtered { pal().accent } else { pal().muted };
        let text = format!("{index} / {count}");
        // At least 58 wide, so the row does not move while stepping through
        // a folder; wider for a folder of thousands.
        let width = ui.painter().layout_no_wrap(text.clone(), FontId::proportional(theme::SMALL), color).size().x + 12.;
        let response = ui.add_sized([width.max(58.), 28.], egui::Label::new(RichText::new(text).size(theme::SMALL).color(color)));
        if filtered {
            ui.painter().circle_filled(
                egui::pos2(response.rect.right() - 2., response.rect.top() + 7.),
                2.5,
                pal().accent,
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
        let dark = self.photo_dark();
        let response = egui::Area::new(Id::unique("photo-island"))
            .pivot(egui::Align2::CENTER_TOP)
            .fixed_pos(egui::pos2(area.center().x, area.top() + 10.))
            .constrain_to(area.shrink(8.))
            .movable(false)
            .fade_in(false)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| theme::on_photo(ui, dark, |ui| {
                ui.set_max_width(layout.width);
                egui::Frame::new()
                    .fill(theme::island_fill())
                    .stroke(Stroke::new(1.0_f32, pal().tint(30)))
                    .corner_radius(22)
                    .inner_margin(egui::Margin::symmetric(9, 7))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 3],
                        blur: 14,
                        spread: 1,
                        color: theme::island_shadow(),
                    })
                    .show(ui, |ui| self.island_contents(ui, &layout));
            }));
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
        ui.style_mut().visuals.widgets.hovered.bg_fill = pal().tint(20);
        ui.style_mut().visuals.widgets.hovered.weak_bg_fill = pal().tint(20);
        ui.style_mut().visuals.widgets.hovered.bg_stroke = Stroke::NONE;
        ui.style_mut().visuals.widgets.active.bg_stroke = Stroke::NONE;
        ui.style_mut().visuals.widgets.inactive.corner_radius = 14.into();
        ui.style_mut().visuals.widgets.hovered.corner_radius = 14.into();
        ui.style_mut().visuals.widgets.active.corner_radius = 14.into();
        let back = if self.map.back_to_map {
            self.hint(t("map.back_to_map"), Command::Exit)
        } else {
            self.hint(t("toolbar.browse"), Command::Grid)
        };
        ui.horizontal(|ui| {
            if island_icon(ui, "browse", IslandIcon::Back, &back, true, false).clicked()
                // Opened from the map: back to it.
                && !self.return_to_map()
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
                        // Two lines in the toolbar's fixed height: the folder
                        // in the squeezed size, with no gap above it.
                        ui.spacing_mut().item_spacing.y = 0.;
                        ui.add(
                            egui::Label::new(
                                RichText::new(&name)
                                    .size(12.)
                                    .color(pal().text_strong),
                            )
                            .truncate(),
                        );
                        ui.add(
                            egui::Label::new(RichText::new(detail).size(theme::TINY).color(pal().muted))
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
            self.zoom_menu(ui, "zoom", ISLAND_ZOOM_POPUP);
            if layout.show_zoom_steps
                && island_icon(ui, "zoom-in", IslandIcon::Plus, &self.hint(t("command.zoom-in"), Command::ZoomIn), true, false)
                    .clicked()
            {
                self.view.sizing = Sizing::Manual;
                self.view.zoom *= 1.25;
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
                        // Two lines in the toolbar's fixed height, as the title.
                        ui.spacing_mut().item_spacing.y = 0.;
                        ui.add(
                            egui::Label::new(
                                RichText::new(dimensions)
                                    .size(theme::TINY)
                                    .color(pal().text_soft),
                            )
                            .truncate(),
                        );
                        ui.add(
                            egui::Label::new(RichText::new(&details).size(theme::TINY).color(pal().muted))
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
                                egui::Label::new(RichText::new(&name).size(theme::SMALL).color(pal().muted))
                                    .truncate(),
                            );
                            ui.separator();
                        }
                        self.toolbar_menu(ui, *layout);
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
    /// The folder view's single toolbar: the File, View and Tools menus, photo
    /// position, the filter button, the view switch and an active-filter chip
    /// on the left; zoom and view controls on the right. It uses the same
    /// controls as the floating photo toolbar.
    fn top_bar(&mut self, root: &mut egui::Ui) {
        // With the title bar merged in: the stretch of the row that no
        // control takes, which is what the window is moved by.
        let mut gap = None;
        let panel = egui::Panel::top("top-bar")
            .exact_size(44.)
            .frame(
                egui::Frame::new()
                    .fill(pal().raised)
                    .inner_margin(panel_padding(10, 8, PanelEdge::Bottom)),
            )
            .show(root, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(4., 0.);
                ui.horizontal_centered(|ui| {
                    let folders = self.folders_showing();
                    let hint = self.hint(t("command.folders"), Command::Folders);
                    if island_icon(ui, "bar-folders", IslandIcon::Sidebar, &hint, true, folders).clicked() {
                        self.toggle_folders();
                    }
                    if self.menus_in_window {
                        self.menu_bar(ui);
                    }
                    island_separator(ui);
                    // Stepping is done with the arrow keys, the filmstrip and
                    // the grid; the row only says where in the list one is.
                    // With nothing open there is nothing to count or filter.
                    let nothing_open = self.nothing_open();
                    let bar_shown = self.settings.preferences.show_filter_bar && !self.distraction;
                    if !nothing_open {
                        let (index, count) = if self.location_editing() { self.stepping_position() } else { self.position() };
                        self.position_label(ui, index, count);
                        island_separator(ui);
                        // With the title bar merged into a narrow row, the
                        // button keeps its icon and leaves its name to the
                        // tooltip, so the window can still be moved by the row.
                        let tight = ui.available_width() - self.caption_reserve() - BAR_RIGHT_GROUP.0 < 430.;
                        self.filter_button(ui, bar_shown, tight && self.merged());
                    }
                    self.view_switch(ui);
                    // With the bar hidden, the filter in use is still named
                    // here, sized to the space the right-hand controls leave.
                    let comparing = self.comparing();
                    let shown = self.folder_view;
                    let room = ui.available_width() - BAR_RIGHT_GROUP.0 - self.caption_reserve();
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
                    let gap_from = ui.cursor().left() + 6.;
                    let right = ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        // The window's buttons stand right of these; the
                        // row's own margin is theirs too.
                        let room = self.caption_room();
                        if room > 0. {
                            ui.add_space(room - 6.);
                        }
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
                        // The zoom is the photo's: it is shown while a photo
                        // is. The wheel and a double-click zoom; its menu has
                        // the steps, the sizes and the turns.
                        if (self.folder_view == FolderView::Photo || self.focused) && self.current.is_some() {
                            island_separator(ui);
                            self.zoom_menu(ui, "bar-zoom", BAR_ZOOM_POPUP);
                        }
                    });
                    gap = Some((gap_from, right.response.rect.left() - 6.));
                });
            });
        self.caption_gap = gap.filter(|_| self.merged());
        if self.merged() {
            self.caption_buttons(root, panel.response.rect, gap);
        }
    }
    /// The Filter button opens and closes the filter bar. It is lit only
    /// while a filter is applied, with the number of its rules, so a lit
    /// button always means that photos are held back.
    fn filter_button(&mut self, ui: &mut egui::Ui, bar_shown: bool, compact: bool) {
        let applied = self.filter.active();
        let rules = self.filter.rules.iter().filter(|rule| rule.applies()).count();
        let label = if applied { format!("{} · {}", t("filter.title"), lang::count(rules)) } else { t("filter.title").to_owned() };
        let what = if bar_shown { t("filter.bar.hide") } else { t("filter.bar.show") };
        let hint = if applied { format!("{}\n{}\n{}", self.hint(what, Command::FilterBar), self.filter.summary(), self.count_text()) } else { self.hint(what, Command::FilterBar) };
        let response = if compact {
            island_icon(ui, "bar-filter", IslandIcon::Filter, &format!("{label}\n{hint}"), true, applied)
        } else {
            bar_chip(ui, "bar-filter", Some(IslandIcon::Filter), &label, false, applied, 110.).on_hover_text(hint)
        };
        if response.clicked() {
            self.run_command(Command::FilterBar);
        }
    }
    /// One switch for what the folder view shows: the photo, two photos side
    /// by side (Lightroom's Compare, C), the statistics, or the map. The view
    /// showing is lit; a second click on Compare, Statistics or Map goes back
    /// to the photo. Named where there is room, icons (with their names as
    /// tooltips) in a narrow window.
    fn view_switch(&mut self, ui: &mut egui::Ui) {
        let comparing = self.comparing();
        let shown = self.folder_view;
        let photo = shown == FolderView::Photo && !comparing;
        let grid = shown == FolderView::Grid;
        let views = [
            Segment { key: "bar-grid", icon: Some(IslandIcon::Grid), label: t("grid.title"), hint: Some(self.hint(t("command.grid"), Command::Grid)) },
            Segment { key: "bar-photo", icon: Some(IslandIcon::Photo), label: t("menu.photo"), hint: Some(self.hint(t("command.photo"), Command::Photo)) },
            Segment {
                key: "bar-compare",
                icon: Some(IslandIcon::Compare),
                label: t("compare.title"),
                hint: Some(self.hint(if comparing { t("compare.leave") } else { t("compare.enter") }, Command::Compare)),
            },
            Segment { key: "bar-stats", icon: Some(IslandIcon::Chart), label: t("stats.heading"), hint: Some(self.hint(t("command.statistics"), Command::Statistics)) },
            Segment { key: "bar-map", icon: Some(IslandIcon::MapPin), label: t("map.title"), hint: Some(self.hint(t("command.map"), Command::Map)) },
        ];
        let chosen = if grid {
            0
        } else if photo {
            1
        } else if comparing {
            2
        } else if shown == FolderView::Statistics {
            3
        } else {
            4
        };
        // What the named switch needs, beside the right-hand controls, the
        // compare controls and a little air.
        let named_width: f32 = views.iter().map(|view| chip_width(ui, view.label, true, false, 120.) + 4.).sum();
        let right_group = if shown == FolderView::Photo { BAR_RIGHT_GROUP.0 } else { BAR_RIGHT_GROUP.1 };
        let others = right_group + if comparing { 96. } else { 0. } + 40. + self.caption_reserve();
        let named = ui.available_width() - others >= named_width;
        let clicked = segmented(ui, &views, Some(chosen), named, pal().well);
        match clicked {
            Some(0) if !grid => self.show_home(FolderView::Grid),
            Some(1) if !photo => self.show_home(FolderView::Photo),
            Some(2) => self.toggle_compare(),
            Some(3) => self.toggle_folder_view(FolderView::Statistics),
            Some(4) => self.toggle_folder_view(FolderView::Map),
            _ => {}
        }
        if self.comparing() {
            self.compare_controls(ui);
        }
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
                    .fill(pal().window)
                    .inner_margin(panel_padding(16, 7, PanelEdge::Top)),
            )
            .show(root, |ui| {
                // The selected photo's name (formerly a separate status bar),
                // and at the line's end the order of the thumbnails below.
                // How many photos there are is told once, by the toolbar's
                // "12 / 37".
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        self.sort_link(ui);
                        ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
                            if let Some(current) = &self.current {
                                ui.add(egui::Label::new(RichText::new(file_name(current)).size(theme::SMALL).strong()).truncate());
                            }
                            if self.meta_done < self.meta_total {
                                ui.label(
                                    RichText::new(tf(
                                        "filter.reading",
                                        &[("done", &lang::count(self.meta_done)), ("total", &lang::count(self.meta_total))],
                                    ))
                                    .size(theme::SMALL)
                                    .color(pal().muted),
                                );
                            }
                        });
                    });
                });
                let count = self.visible.len();
                // The thumbnail fills what the name and stars leave of the
                // tile, at 13:8 (126 × 111 at the usual height).
                let tile_height = ui.available_height().floor().max(90.);
                // The keywords take a line from the thumbnail; in a strip
                // too low for that, they are left out.
                let keywords = self.settings.preferences.tile_keywords
                    && tile_height - tile::Tiles::below(true) >= tile::KEYWORDS_LEAVE;
                let below = tile::Tiles::below(keywords);
                let tiles = tile::Tiles {
                    image: egui::vec2((tile_height - below) * 1.625, tile_height - below),
                    request: true,
                    keywords,
                };
                let tile = tiles.size();
                let mut events = tile::TileEvents::default();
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
                        ui.set_min_size(egui::vec2(count as f32 * tile.x, tile.y));
                        if scroll_to {
                            if let Some(index) = self
                                .current
                                .as_ref()
                                .and_then(|p| self.visible.iter().position(|x| x == p))
                            {
                                let rect = Rect::from_min_size(
                                    origin + egui::vec2(index as f32 * tile.x, 0.),
                                    tile,
                                );
                                // As in Lightroom, only as far as needed, unless
                                // the photo is to stay in the middle.
                                let centred = self.settings.preferences.filmstrip_centred;
                                ui.scroll_to_rect(rect, centred.then_some(Align::Center));
                            }
                        }
                        let start = (viewport.min.x / tile.x).floor().max(0.) as usize;
                        let end = ((viewport.max.x / tile.x).ceil() as usize + 2).min(count);
                        // The strip may still be scrolled to where a longer
                        // list (the folder shown before) had photos.
                        let first = start.saturating_sub(1).min(end);
                        let shown = self.visible[first..end].to_vec();
                        for (index, path) in (first..).zip(&shown) {
                            let rect = Rect::from_min_size(
                                origin + egui::vec2(index as f32 * tile.x, 0.),
                                tile,
                            )
                            .shrink(3.);
                            self.photo_tile(ui, rect, path, &tiles, &mut events);
                        }
                    });
                self.tile_events(events);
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
                .hline(strip.x_range(), strip.top(), Stroke::new(2.0_f32, pal().accent));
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
            self.want_information(path);
        }
        // Set from a value's right-click menu; applied once the panel is drawn.
        let mut filter_request: Option<(String, String, &'static str)> = None;
        egui::Panel::right("photo-info")
            .default_size(340.)
            .size_range(280.0..=520.0)
            .resizable(true)
            .frame(
                egui::Frame::new()
                    .fill(pal().raised)
                    .inner_margin(panel_padding(19, 16, PanelEdge::Left)),
            )
            .show(root, |ui| {
                // egui keeps a panel as wide as its content was; without
                // this, a first frame before any photo (the folder still
                // being listed) would leave the panel at its narrowest.
                ui.set_min_width(ui.available_width());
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
                // A 35 mm equivalent the file leaves out, worked out with the
                // camera's crop factor, is shown and marked as calculated.
                if let crate::filters::Equivalent::ByFactor(length) = crate::filters::equivalent_focal(&metadata) {
                    metadata.insert("focal_length_35mm".into(), tf("info.calculated", &[("value", &format!("{length:.0} mm"))]));
                }
                let detail_error = detailed.is_some_and(Result::is_err);
                // Values as the folder's metadata index records them, so a
                // "Filter by this value" rule matches this photo exactly.
                let indexed: HashMap<String, String> = detailed
                    .and_then(|result| result.as_ref().ok())
                    .map(|m| {
                        let mut indexed: HashMap<String, String> = m
                            .iter()
                            .filter(|(key, value)| {
                                crate::filters::filterable(key) && !value.trim().is_empty()
                            })
                            .map(|(k, v)| (k.clone(), v.clone()))
                            .collect();
                        // Focal lengths as the filter reads them: a stated 0 is no
                        // value, and the equivalent may come from a crop factor.
                        for field in ["focal_length", "focal_length_35mm"] {
                            match crate::filters::metadata_value(m, field) {
                                Some(value) => indexed.insert(field.into(), value.into_owned()),
                                None => indexed.remove(field),
                            };
                        }
                        indexed
                    })
                    .unwrap_or_default();
                self.side_tabs(ui);
                ui.add_space(5.);
                if self.side_tab != place::SideTab::Information {
                    // The tab takes the height the rating row leaves.
                    let height = (ui.available_height() - self.rating_block_height).max(100.);
                    ui.allocate_ui(egui::vec2(ui.available_width(), height), |ui| {
                        ui.set_min_height(height);
                        if self.side_tab == place::SideTab::Keywords {
                            self.keywords_tab(ui);
                        } else if self.place.editor.is_some() {
                            // Positions are typed in one place at a time.
                            ui.label(RichText::new(t("position.in_editor")).size(theme::SMALL).color(pal().muted));
                            ui.add_space(6.);
                            if ui.add(crate::dialogs::button(t("position.show_editor"))).clicked() {
                                self.place.front = true;
                            }
                        } else {
                            self.location_tab(ui);
                        }
                    });
                } else {
                if target.is_none() {
                    // With no photo there is nothing to describe or to rate.
                    ui.add_space(12.);
                    ui.label(RichText::new(t("info.no_photo")).color(pal().muted));
                    return;
                }
                let query = self.metadata_search.trim().to_lowercase();
                let sections =
                    metadata_sections(&metadata, self.settings.preferences.show_empty_metadata);
                // Metadata takes all the height the rating row (measured last
                // frame) leaves, so rating and flags sit at the panel's bottom.
                egui::ScrollArea::vertical()
                    .id_salt("metadata-scroll")
                    .auto_shrink([false, false])
                    .max_height((ui.available_height() - self.rating_block_height).max(100.))
                    .show(ui, |ui| {
                        // The picture's tones first, under a header of its own;
                        // the search and the switch below it act on the list.
                        egui::CollapsingHeader::new(RichText::new(t("info.tones")).strong().size(12.))
                            .id_salt("metadata-histogram")
                            .default_open(true)
                            .show(ui, |ui| {
                                if self.tones_switch(ui) {
                                    self.tone_wheel(ui, data.as_deref());
                                    return;
                                }
                                let (rect, _) = ui.allocate_exact_size(
                                    egui::vec2(ui.available_width(), 65.),
                                    Sense::hover(),
                                );
                                ui.painter().rect_filled(rect, 0., pal().well);
                                if let Some(d) = &data {
                                    // Each channel as a translucent area with its
                                    // outline, so overlaps read as mixed colors.
                                    let curves = histogram_curves(&d.histogram);
                                    for (c, color) in pal().histogram.into_iter().enumerate() {
                                        let points: Vec<Pos2> = (0..256)
                                            .map(|i| {
                                                egui::pos2(
                                                    rect.left() + i as f32 / 255. * rect.width(),
                                                    rect.bottom() - curves[c][i] * (rect.height() - 1.),
                                                )
                                            })
                                            .collect();
                                        let fill = pal().wash(color, 56);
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
                                        ui.painter().add(egui::Shape::line(points, Stroke::new(1.0_f32, color)));
                                    }
                                }
                            });
                        ui.add_space(6.);
                        ui.add(
                            text_field(&mut self.metadata_search)
                                .id_salt("metadata-search")
                                .hint_text(t("info.search"))
                                .desired_width(f32::INFINITY),
                        );
                        if switch_line(ui, t("info.show_empty"), self.settings.preferences.show_empty_metadata) {
                            self.settings.preferences.show_empty_metadata ^= true;
                            self.save_settings();
                        }
                        if detail_error {
                            ui.label(RichText::new(t("info.partial")).size(theme::SMALL).color(pal().muted));
                        }
                        ui.add_space(4.);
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
                                                                .size(theme::SMALL)
                                                                .color(pal().muted),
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
                                                    .size(theme::SMALL)
                                                    .color(if empty {
                                                        pal().muted
                                                    } else {
                                                        pal().text
                                                    }),
                                                )
                                                .wrap()
                                                .selectable(true),
                                            );
                                            if !empty {
                                                response.context_menu(|ui| {
                                                    if self.menu_line(ui, Mark::Icon(IslandIcon::Copy), t("info.copy"), None, true, None) {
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
                                                        if self.menu_line(ui, Mark::Icon(IslandIcon::Filter), t(label), None, true, None) {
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
                                .size(theme::SMALL)
                                .color(pal().muted),
                            );
                        }
                    });
                }
                if target.is_none() {
                    return;
                }
                let block_top = ui.min_rect().bottom();
                ui.add_space(2.);
                ui.separator();
                ui.label(RichText::new(t("info.review")).size(theme::SMALL).color(pal().muted));
                self.review_row(ui);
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
    /// The photo's rating and flag, which a click sets: in the info panel
    /// and in the map's panel.
    pub(super) fn review_row(&mut self, ui: &mut egui::Ui) {
        let rating = self.review_target().map_or(0, |p| self.reviews.rating(&p));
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
                    Some(hover) if stars <= hover => pal().accent.gamma_multiply(0.75),
                    _ if stars <= rating => pal().accent,
                    // Unlit, but still seen: 3:1 against the panel.
                    _ => pal().dim,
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
                Stroke::new(1.0_f32, pal().tint(28)),
            );
            ui.add_space(8.);
            // Picked, unflagged, rejected: Lightroom's three flag states.
            for (value, label, color, command) in [
                ("pick", t("review.pick"), pal().pick, Command::Pick),
                ("none", t("flag.none"), pal().text, Command::Unflag),
                ("reject", t("review.reject"), pal().reject, Command::Reject),
            ] {
                // Unflagged is the absence of a flag: it is never lit.
                let active = flag == value && value != "none";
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
                            pal().tint(14)
                        },
                    );
                }
                let glyph = if active {
                    color
                } else if response.hovered() {
                    pal().text_soft
                } else {
                    pal().dim
                };
                paint_flag(ui.painter(), rect.center(), value, 17., glyph);
                if response.clicked() {
                    self.set_flag(if active { "none" } else { value });
                }
            }
        });
    }
    /// A menu entry with its current shortcut shown on the right; ticked
    /// while `selected`.
    fn menu_item(&self, ui: &mut egui::Ui, label: &str, command: Option<Command>, selected: bool) -> bool {
        self.menu_entry(ui, label, command, selected, true)
    }
    /// A menu entry that can be greyed out (see `menu_line`).
    pub(super) fn menu_entry(&self, ui: &mut egui::Ui, label: &str, command: Option<Command>, selected: bool, enabled: bool) -> bool {
        self.menu_line(ui, Mark::Tick(selected), label, command, enabled, None)
    }
    /// A menu entry with a tooltip that says more than its label.
    pub(super) fn menu_entry_with_hint(
        &self,
        ui: &mut egui::Ui,
        label: &str,
        command: Option<Command>,
        selected: bool,
        enabled: bool,
        hint: Option<&str>,
    ) -> bool {
        self.menu_line(ui, Mark::Tick(selected), label, command, enabled, hint)
    }
    /// The licences of the parts the app is built from, in Explorer.
    fn open_licenses(&mut self) {
        let folder = platform::resources()
            .map(|resources| resources.join("licenses"))
            .filter(|dir| dir.is_dir());
        match folder {
            Some(folder) => {
                platform::open_in_file_manager(&folder);
            }
            None => self.notice(t("notice.licenses")),
        }
    }
    /// Help ▸ About: what the program is, its version, where it keeps its
    /// settings, and the licences of what it is built from.
    fn about_window(&mut self, ctx: &Context) {
        let icon = self
            .about_icon
            .get_or_insert_with(|| {
                let image = image::load_from_memory_with_format(include_bytes!("../../assets/photo-desk.png"), image::ImageFormat::Png)
                    .map(|image| image.into_rgba8())
                    .unwrap_or_default();
                let size = [image.width() as usize, image.height() as usize];
                ctx.load_texture("about-icon", egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw()), egui::TextureOptions::LINEAR)
            })
            .clone();
        let folder = self.settings.path.parent().map(Path::to_path_buf).unwrap_or_default();
        let mut open = true;
        let (mut close, mut licenses, mut show_folder) = (false, false, false);
        egui::Window::new(t("about.title"))
            .id(Id::unique("about"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(440.)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(6.);
                    ui.add(egui::Image::new(&icon).fit_to_exact_size(egui::vec2(64., 64.)));
                    ui.add_space(6.);
                    ui.label(RichText::new(t("about.name")).size(20.).color(pal().text_strong));
                    ui.label(RichText::new(tf("about.version", &[("version", env!("CARGO_PKG_VERSION"))])).size(theme::SMALL).color(pal().muted));
                    ui.add_space(10.);
                    ui.add(egui::Label::new(t("about.what")).wrap());
                    ui.add_space(10.);
                    ui.label(RichText::new(t("about.data")).size(theme::SMALL).color(pal().muted));
                    ui.add(egui::Label::new(RichText::new(folder.display().to_string()).size(theme::SMALL)).wrap());
                    ui.add_space(4.);
                    ui.add(egui::Label::new(RichText::new(t("about.store")).size(theme::SMALL).color(pal().muted)).wrap());
                });
                ui.add_space(14.);
                crate::dialogs::button_row(ui, |ui| {
                    close = ui.add(crate::dialogs::button(t("about.close"))).clicked();
                    licenses = ui.add(crate::dialogs::button(t("menu.licenses"))).clicked();
                    show_folder = ui.add(crate::dialogs::button(t("about.open_data"))).clicked();
                });
            });
        if licenses {
            self.open_licenses();
        }
        if show_folder {
            platform::open_in_file_manager(&folder);
        }
        self.about = open && !close;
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
                        .size(theme::SMALL)
                        .color(pal().muted),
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
                        // What the folder tree does with a click, explained
                        // here and not in the subfolder button's tooltip.
                        rows.push((
                            t("help.tree"),
                            [
                                (t("help.tree_click"), t("help.tree_click_does")),
                                (t("help.tree_ctrl"), t("help.tree_ctrl_does")),
                                (t("help.tree_shift"), t("help.tree_shift_does")),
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
                                    (format!("{}{}{}", t("key.alt"), shortcuts::BETWEEN_KEYS, key(Key::Enter)), "help.search_exclude"),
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
                                        ui.label(RichText::new(keys).color(pal().accent));
                                        ui.label(label);
                                        ui.end_row();
                                    }
                                });
                        }
                    });
                ui.add_space(6.);
                ui.separator();
                if ui.add(crate::dialogs::button(t("help.customize"))).clicked() {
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
        // With nothing opened yet, the grid has nothing to say that the
        // welcome does not say better.
        let nothing_open = self.nothing_open();
        let other = if self.focused || (nothing_open && self.folder_view == FolderView::Grid) {
            FolderView::Photo
        } else {
            self.folder_view
        };
        // The statistics page's panels belong to that page: leaving it, by
        // whichever way, closes them and keeps what they changed.
        if other != FolderView::Statistics {
            self.close_stats_panels();
        }
        // Photos lie on the background chosen in the preferences; the charts'
        // cards on a recessed surface of the appearance in use.
        let background = match other {
            FolderView::Statistics => pal().well,
            FolderView::Grid => pal().window,
            FolderView::Photo | FolderView::Map => self.photo_background(),
        };
        if other != FolderView::Grid {
            self.grid_hidden();
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(background).inner_margin(0))
            .show(root, |ui| {
                let comparing = self.comparing() && self.current.is_some();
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
                    FolderView::Grid => {
                        self.grid_canvas(ui, area);
                        return;
                    }
                    FolderView::Photo => {}
                }
                // What is drawn on the photo area (messages, labels, the
                // compare view) uses the colours of its background.
                let dark = self.photo_dark();
                theme::on_photo(ui, dark, |ui| {
                    if comparing {
                        self.compare_canvas(ui, area);
                        return;
                    }
                    self.view.update_scale(area.size());
                    self.overlay_frame();
                    if let Some(texture) = &self.texture {
                        paint_photo(ui.painter(), texture.id(), area, &self.view);
                        self.paint_overlay(ui, area);
                        if self.first_painted.is_none() {
                            self.first_painted =
                                Some(self.current_started.elapsed().as_secs_f64() * 1000.);
                        }
                        if self.full_pending {
                            // In the other corner when the info overlay has this one.
                            let corner = if self.overlay_on_left() { egui::pos2(area.right() - 126., area.top() + 12.) } else { area.min + egui::vec2(12., 12.) };
                            let label = Rect::from_min_size(corner, egui::vec2(114., 26.));
                            ui.painter()
                                .rect_filled(label, 4., theme::label_scrim());
                            ui.painter().text(
                                label.center(),
                                egui::Align2::CENTER_CENTER,
                                t("canvas.loading_detail"),
                                FontId::proportional(theme::TINY),
                                theme::label_text(),
                            );
                        }
                    } else if self.current.is_none() && self.paths.is_empty() && self.empty_folder {
                        ui.painter().text(
                            area.center(),
                            egui::Align2::CENTER_CENTER,
                            t("grid.empty"),
                            FontId::proportional(14.),
                            theme::label_text(),
                        );
                    } else if nothing_open {
                        self.welcome(ui, area);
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
                            pal().muted,
                        );
                    }
                    if response.dragged() {
                        self.view.pan += ctx.input(|i| i.pointer.delta());
                        self.view.clamp(area.size());
                        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                    }
                    if response.hovered() {
                        if let Some(factor) = zoom_factor(&ctx, self.wheel_in_lines, 0.002) {
                            let pointer = ctx
                                .input(|i| i.pointer.hover_pos())
                                .unwrap_or(area.center());
                            self.view
                                .set_zoom(self.view.zoom * factor as f32, area, pointer);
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
                });
                if comparing {
                    return;
                }
                response.context_menu(|ui| {
                    ui.set_min_width(250.);
                    self.shown_photo_menu(&mut menus::Menu::Drawn(ui))
                });
            });
    }
    /// With nothing open: what to do first, and the two ways to open.
    fn welcome(&mut self, ui: &mut egui::Ui, area: Rect) {
        let place = Rect::from_center_size(area.center(), egui::vec2(area.width().min(560.), 230.));
        ui.scope_builder(egui::UiBuilder::new().max_rect(place), |ui| {
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(t("canvas.welcome")).size(26.));
                ui.add_space(10.);
                // With the tree shown, its folders are the quickest way in.
                let hint = if self.folders_showing() { t("canvas.welcome_tree") } else { t("canvas.welcome_hint") };
                ui.label(RichText::new(hint).color(pal().muted));
                ui.add_space(22.);
                let (open, choose) = (t("canvas.open_folder"), t("canvas.choose_images"));
                // The pair is centred as one: each button is as wide as its
                // text needs, but no narrower than the app's buttons are.
                let padding = 2. * ui.spacing().button_padding.x;
                let width = |text: &str, least: f32| {
                    let text = ui.painter().layout_no_wrap(text.to_owned(), egui::TextStyle::Button.resolve(ui.style()), pal().text).size().x;
                    (text + padding).max(least)
                };
                let pair = width(open, 108.) + ui.spacing().item_spacing.x + width(choose, 82.);
                ui.horizontal(|ui| {
                    ui.add_space(((ui.available_width() - pair) / 2.).max(0.));
                    if ui.add(crate::dialogs::primary(ui, open)).clicked() {
                        self.open_dialog(true);
                    }
                    if ui.add(crate::dialogs::button(choose)).clicked() {
                        self.open_dialog(false);
                    }
                });
                ui.add_space(20.);
                ui.label(RichText::new(t("canvas.formats")).size(theme::SMALL).color(pal().muted));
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
                    ui.label(RichText::new(self.count_text()).color(pal().muted));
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
                        if ui.add(crate::dialogs::button(&label)).clicked() {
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
        self.crop_factors_changed();
        self.ctx.set_theme(theme::preference(&self.settings.preferences.appearance));
        crate::caption::set_merged(self.settings.preferences.merge_title_bar);
        #[cfg(target_os = "macos")]
        self.update_menu_bar();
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
                    prefs.tile_keywords = self.settings.preferences.tile_keywords;
                    prefs.crop_factors = self.settings.preferences.crop_factors.clone();
                    let reading_files = !self.settings.preferences.write_xmp && prefs.write_xmp;
                    self.settings.preferences = prefs;
                    self.preferences_changed();
                    self.save_settings();
                    if reading_files {
                        self.read_folder_records();
                    }
                }
                Action::EditShortcuts => {
                    self.shortcut_editor
                        .open(&self.settings.preferences.shortcuts);
                }
                Action::OpenLicenses => self.open_licenses(),
                Action::EmptyStore => self.empty_store(),
                Action::ExportSettings => self.export_file(true),
                Action::ImportSettings => {
                    let reading_files = !self.settings.preferences.write_xmp;
                    self.import_file(true);
                    if reading_files && self.settings.preferences.write_xmp {
                        self.read_folder_records();
                    }
                }
                #[cfg(windows)]
                Action::SetupDefaults => match platform::register_default_viewer() {
                    Ok(()) => {
                        if let Err(e) = platform::open_default_apps() {
                            self.notice(e)
                        }
                    }
                    Err(e) => self.notice(e),
                },
                #[cfg(not(windows))]
                Action::SetupDefaults => self.become_default(),
            }
        }
    }
    /// Asks the system to open photos in this app. The answer can take as long
    /// as the user takes to give theirs; until then a second click does nothing.
    #[cfg(not(windows))]
    fn become_default(&mut self) {
        if self.becoming_default.is_some() {
            return;
        }
        let raw: BTreeSet<String> = self.paths.iter().filter(|path| library::is_raw(path)).map(|path| library::extension(path)).collect();
        let (tx, rx) = mpsc::channel();
        self.becoming_default = Some(rx);
        let ctx = self.ctx.clone();
        platform::become_default(raw.into_iter().collect(), move |made| {
            let _ = tx.send(made);
            ctx.request_repaint();
        });
    }
    #[cfg(not(windows))]
    fn became_default(&mut self, made: platform::MadeDefault) {
        use platform::MadeDefault;
        self.notice(match made {
            MadeDefault::Kinds(done, meant) if done == meant => t("notice.default_app").to_owned(),
            MadeDefault::Kinds(done, meant) => tf("notice.default_app_some", &[("done", &lang::count(done)), ("all", &lang::count(meant))]),
            MadeDefault::WrongPlace => t("error.default_app_place").to_owned(),
            MadeDefault::Failed => t("error.default_app").to_owned(),
        });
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
        let frame_started = Instant::now();
        let ctx = &root.ctx().clone();
        theme::follow(ctx);
        // The title bar takes the top bar's colour. Windows may refuse (before
        // Windows 11); it is asked once per appearance, not every frame, and
        // again only while the window is not there yet.
        if self.title_bar != Some(pal().dark) {
            let (bar, text) = (pal().raised, pal().text);
            if platform::tint_title_bar([bar.r(), bar.g(), bar.b()], [text.r(), text.g(), text.b()]).is_some() {
                self.title_bar = Some(pal().dark);
            }
        }
        #[cfg(windows)]
        self.poll();
        #[cfg(not(windows))]
        if !std::mem::take(&mut self.polled) {
            self.poll();
        }
        self.poll_paste();
        self.escape_from_typing();
        self.guard_close(ctx);
        self.location_editor_frame(ctx);
        self.nearby_frame();
        self.map_frame();
        self.finish_startup(ctx);
        #[cfg(target_os = "macos")]
        self.follow_fullscreen(ctx);
        self.track_window(ctx);
        // Previews are decoded for the screen size, not a fixed 1920 pixels.
        let screen = ctx.content_rect().size() * ctx.pixels_per_point();
        self.loader
            .set_display_edge(screen.x.max(screen.y).round() as u32);
        self.capture_before(ctx);
        #[cfg(target_os = "macos")]
        self.end_typing(false);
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
        // The location editor has a window of its own. Where it cannot
        // (tests, verification runs) it takes the room under the top bar:
        // the filter, the filmstrip and the side panels belong to browsing.
        let editing = self.location_embedded();
        let focused = (self.focused || self.fullscreen) && !editing;
        // With nothing open there is nothing to filter or to list.
        let nothing_open = self.nothing_open();
        let bar_shown = !focused && !editing && !self.distraction && !nothing_open && self.settings.preferences.show_filter_bar;
        self.filmstrip_rect = None;
        if focused && self.merged() {
            self.caption_strip(root);
        }
        if !focused {
            self.top_bar(root);
            if editing {
                self.as_editor(|app| app.editor_ui(root));
            } else if !self.distraction {
                if bar_shown {
                    self.filter_bar(root);
                }
                // The grid shows the same tiles, all of them; the map its
                // panel, beside it.
                if !matches!(self.folder_view, FolderView::Grid | FolderView::Map) && !nothing_open {
                    self.filmstrip(root);
                }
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
            self.info && !self.distraction && !editing
        } {
            self.sidebar(root);
        }
        if !focused && !self.distraction && !editing && self.folder_view == FolderView::Map && !nothing_open {
            self.map_panel(root);
        }
        if !focused && !self.distraction && !editing && self.folders_showing() {
            self.folders_panel(root);
        }
        if !editing {
            self.canvas(root);
        }
        self.filmstrip_edge(ctx);
        if focused {
            self.photo_island(ctx);
        } else {
            self.chrome.hide();
            self.chrome_rect = None;
            self.chrome_more_rect = None;
            self.chrome_menu_open = false;
        }
        // Leaving the editor is asked about in the editor's own window.
        if self.place.embedded || self.place.ask != Some(place::After::Leave) {
            self.positions_dialog(ctx);
        }
        self.keyword_dialog(ctx);
        self.rule_editor_popup(ctx);
        self.presets_menu(ctx);
        self.palette(ctx);
        self.import_dialog(ctx);
        self.notice_area(ctx);
        self.editor_window(ctx);
        self.actions();
        match self.shortcut_editor.show(ctx) {
            EditorResult::Save(overrides) => {
                self.settings.preferences.shortcuts = overrides;
                self.keymap = Keymap::new(&self.settings.preferences.shortcuts);
                #[cfg(target_os = "macos")]
                self.update_menu_bar();
                self.save_settings();
            }
            EditorResult::Open | EditorResult::Close => {}
        }
        if self.help {
            self.help_window(ctx);
        }
        if self.about {
            self.about_window(ctx);
        }
        if self.fullscreen
            && self.pointer_at.elapsed() > rest::POINTER_STAYS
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
        self.grid_timing_frame(ctx, frame_started.elapsed().as_secs_f64() * 1000.);
        self.caption_probe_frame(ctx);
        if let Some(delay) = self.next_look(ctx) {
            ctx.request_repaint_after(delay);
        }
    }
}
impl eframe::App for PhotoApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.render(ui);
        // Whatever this drawing has changed: Quit may be next.
        #[cfg(target_os = "macos")]
        self.tell_about_quitting();
    }
    #[cfg(not(windows))]
    fn logic(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.go_on_unseen(ctx);
    }
    /// Verification screenshots can show a pointer resting on a control.
    fn raw_input_hook(&mut self, ctx: &Context, raw_input: &mut egui::RawInput) {
        if let Some(capture) = self.capture.as_mut() {
            let ring = self.folders.ring_at.filter(|_| capture.hover_ring);
            match (capture.hover_popup, ring) {
                (Some((popup, offset)), _) => {
                    if let Some(rect) = ctx.memory(|memory| memory.area_rect(Id::unique(popup))) {
                        raw_input.events.push(egui::Event::PointerMoved(rect.min + offset));
                        capture.pointer_parked = true;
                    }
                }
                (None, Some(ring)) => {
                    // Moved there once: every move, even to the same place,
                    // starts the tooltip's wait again.
                    if ctx.input(|input| input.pointer.latest_pos()) != Some(ring) {
                        raw_input.events.push(egui::Event::PointerMoved(ring));
                    }
                    capture.pointer_parked = true;
                }
                (None, None) if std::mem::take(&mut capture.pointer_parked) => raw_input.events.push(egui::Event::PointerGone),
                (None, None) => {}
            }
        }
        if let Some(offset) = self.capture.as_ref().and_then(|capture| capture.hover_editor) {
            if let Some(icon) = self.fui.done_icon {
                raw_input
                    .events
                    .push(egui::Event::PointerMoved(icon.center() + egui::vec2(offset, 0.)));
            }
        }
    }
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.finish_photo_writes();
        if let Some(size) = self.window_normal_size {
            self.settings.window_size = [size.x, size.y];
        }
        self.settings.window_position = self.window_normal_position;
        self.settings.window_maximized = self.window_maximized;
        self.settings.window_scale = self.window_scale;
        self.save_settings();
        self.meta_token.fetch_add(1, Ordering::Relaxed);
        self.finish_record_writes();
        self.loader.finish_thumbnail_writes(Duration::from_millis(500));
        self.finish_preparer();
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

#[derive(Clone, Copy, PartialEq)]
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
    Filter,
    ChevronDown,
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
    /// A framed picture: the photo view.
    Photo,
    /// Four tiles: the thumbnail grid.
    Grid,
    /// Lines growing or shrinking: the order, descending when true.
    Sort(bool),
    /// A folder with a plus: add one to the tree.
    FolderPlus,
    /// A window with a side panel: the folder tree.
    Sidebar,
    /// A small tree: a folder's photos come with those of its subfolders.
    Subfolders,
    /// A tag with a plus: a new keyword.
    TagPlus,
    /// A folder: open one.
    Folder,
    /// A cog: the preferences.
    Settings,
    /// A clock turning back: recent folders.
    History,
    /// A page with an arrow out: the CSV export.
    Export,
    /// An arrow bending back: undo.
    Undo,
    /// A dashed square with a tick: select all.
    SelectAll,
    /// A dashed square with a cross: select none.
    Deselect,
    /// Two sheets: copy.
    Copy,
    /// A folder with an arrow: move into a folder.
    Move,
    /// A box with an arrow out: show in another program.
    Explorer,
    /// The keyboard shortcuts.
    Keyboard,
    /// The counterclockwise turn.
    RotateLeft,
    /// Cross hairs: a position as coordinates.
    Coordinates,
    /// Lines of text: the info overlay.
    Overlay,
    /// A clipboard: paste.
    Paste,
    /// Two sheets stacked: the kind of map and what is drawn on it.
    Layers,
    /// A magnifier in a frame: zoom to show everything.
    ShowAll,
    /// A cross: close.
    Close,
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
        pal().accent_tint(40)
    } else if response.is_pointer_button_down_on() {
        pal().tint(30)
    } else if response.hovered() {
        pal().tint(18)
    } else {
        Color32::TRANSPARENT
    };
    round_fill(ui.painter(), rect, fill);
    if response.has_focus() {
        if rect.width() - rect.height() < 0.5 {
            ui.painter()
                .circle_stroke(rect.center(), rect.height() / 2. - 0.5, Stroke::new(1.0_f32, pal().accent));
        } else {
            ui.painter().rect_stroke(
                rect,
                14.,
                Stroke::new(1.0_f32, pal().accent),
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
/// How wide `island_text` gets: `width` suits the English label; a longer
/// translation gets the room it needs.
fn island_text_width(ctx: &Context, text: &str, width: f32) -> f32 {
    let text = ctx.fonts_mut(|fonts| fonts.layout_no_wrap(text.to_owned(), FontId::proportional(12.), pal().text));
    width.max(text.size().x + 14.)
}
fn island_text(
    ui: &mut egui::Ui,
    key: &str,
    text: &str,
    width: f32,
    selected: bool,
) -> egui::Response {
    let width = island_text_width(ui.ctx(), text, width);
    let response = island_control(ui, key, width, true, selected, text);
    ui.painter().text(
        response.rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        FontId::proportional(12.),
        if selected {
            pal().lit
        } else {
            pal().text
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
        pal().disabled
    } else if selected {
        pal().lit
    } else {
        pal().text
    };
    paint_icon(ui.painter(), center, icon, color);
    response
        .on_hover_text(tooltip)
        .on_disabled_hover_text(tooltip)
}
impl IslandIcon {
    /// The icon's place in the icon font.
    fn glyph(self) -> char {
        match self {
            Self::Back => icons::ARROW_LEFT,
            Self::Previous => icons::CHEVRON_LEFT,
            Self::Next => icons::CHEVRON_RIGHT,
            Self::Minus => icons::MINUS,
            Self::Plus => icons::PLUS,
            Self::Rotate => icons::ROTATE_CLOCKWISE,
            Self::Info => icons::INFO_CIRCLE,
            Self::Fullscreen(false) => icons::MAXIMIZE,
            Self::Fullscreen(true) => icons::MINIMIZE,
            Self::Pin => icons::PINNED,
            Self::Play(true) => icons::PLAYER_PLAY,
            Self::Play(false) => icons::PLAYER_PAUSE,
            Self::Filter => icons::FILTER,
            Self::ChevronDown => icons::CHEVRON_DOWN,
            Self::Check => icons::CHECK,
            Self::Trash => icons::TRASH,
            Self::Pencil => icons::PENCIL,
            Self::Compare => icons::COLUMNS_2,
            Self::Swap => icons::ARROWS_EXCHANGE,
            Self::MakeSelect => icons::ARROW_BAR_TO_LEFT,
            Self::Link(true) => icons::LOCK,
            Self::Link(false) => icons::LOCK_OPEN,
            Self::Chart => icons::CHART_BAR,
            Self::MapPin => icons::MAP_PIN,
            Self::Photo => icons::PHOTO,
            Self::Grid => icons::LAYOUT_GRID,
            Self::Sort(false) => icons::SORT_ASCENDING,
            Self::Sort(true) => icons::SORT_DESCENDING,
            Self::FolderPlus => icons::FOLDER_PLUS,
            Self::Sidebar => icons::LAYOUT_SIDEBAR,
            Self::Subfolders => icons::SUBTASK,
            Self::TagPlus => icons::TAG_PLUS,
            Self::Folder => icons::FOLDER,
            Self::Settings => icons::SETTINGS,
            Self::History => icons::HISTORY,
            Self::Export => icons::FILE_EXPORT,
            Self::Undo => icons::ARROW_BACK_UP,
            Self::SelectAll => icons::SELECT_ALL,
            Self::Deselect => icons::DESELECT,
            Self::Copy => icons::COPY,
            Self::Move => icons::FOLDER_SYMLINK,
            Self::Explorer => icons::EXTERNAL_LINK,
            Self::Keyboard => icons::KEYBOARD,
            Self::RotateLeft => icons::ROTATE,
            Self::Coordinates => icons::CURRENT_LOCATION,
            Self::Overlay => icons::LIST_DETAILS,
            Self::Paste => icons::CLIPBOARD,
            Self::Layers => icons::STACK_2,
            Self::ShowAll => icons::ZOOM_SCAN,
            Self::Close => icons::X,
        }
    }
}
/// A toolbar icon, about 14 points across, centred on `center`.
fn paint_icon(p: &egui::Painter, center: Pos2, icon: IslandIcon, color: Color32) {
    icons::paint(p, center, icon.glyph(), icons::SIZE, color);
}
/// A value with a small arrow that opens a menu. Its width is fixed, so the
/// controls beside it stay where they are while the value changes.
fn island_dropdown(ui: &mut egui::Ui, key: &str, text: &str, width: f32, selected: bool) -> egui::Response {
    let response = island_control(ui, key, width, true, selected, text);
    let color = if selected { pal().lit } else { pal().text };
    let rect = response.rect;
    ui.painter().text(
        egui::pos2(rect.left() + 6. + (width - 24.) / 2., rect.center().y),
        egui::Align2::CENTER_CENTER,
        text,
        FontId::proportional(12.),
        color,
    );
    icons::paint(
        ui.painter(),
        egui::pos2(rect.right() - 13., rect.center().y),
        icons::CHEVRON_DOWN,
        12.,
        if selected { pal().lit } else { pal().muted },
    );
    response
}
/// How wide `bar_chip` draws a chip with this text.
fn chip_width(ui: &egui::Ui, text: &str, icon: bool, chevron: bool, max_text: f32) -> f32 {
    let text_width = ui
        .painter()
        .layout(text.to_owned(), FontId::proportional(12.), pal().text, max_text)
        .size()
        .x
        .min(max_text);
    10. + if icon { 20. } else { 0. } + text_width + if chevron { 16. } else { 0. } + 10.
}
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
        pal().lit
    } else {
        pal().text
    };
    let galley = ui.painter().layout(
        text.to_owned(),
        FontId::proportional(12.),
        color,
        max_text,
    );
    let width = chip_width(ui, text, icon.is_some(), chevron, max_text);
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
    Right,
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
        PanelEdge::Right => margin.right -= 1,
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
/// Menu look for the toolbars' popups: frameless entries and menu spacing.
fn popup_style(ui: &mut egui::Ui, min_width: f32) {
    ui.set_min_width(min_width);
    ui.spacing_mut().item_spacing = egui::vec2(8., 6.);
    ui.spacing_mut().button_padding = egui::vec2(10., 6.);
    ui.style_mut().visuals.button_frame = false;
}
/// How far the light behind a menu entry reaches past the entry.
const MENU_LIGHT: egui::Vec2 = egui::vec2(4., 3.);
/// A popup menu's entry, lit while the pointer is on it.
fn menu_button(ui: &mut egui::Ui, enabled: bool, button: egui::Button<'_>) -> egui::Response {
    let backdrop = ui.painter().add(egui::Shape::Noop);
    let response = ui.add_enabled(enabled, button);
    light_menu_entry(ui, backdrop, &response, false);
    response
}
/// The light behind an entry of a frameless menu (`popup_style`), where
/// egui paints no background at all, not even under the pointer. It is
/// painted at `backdrop`, a place kept before the entry was drawn: while the
/// pointer is on the entry, while it is pressed, and while its submenu is
/// `open`. A framed menu's entries egui lights itself, in the same colours.
fn light_menu_entry(ui: &egui::Ui, backdrop: egui::layers::ShapeIdx, response: &egui::Response, open: bool) {
    if ui.visuals().button_frame || !response.enabled() {
        return;
    }
    let fill = if response.is_pointer_button_down_on() {
        pal().button_active
    } else if response.hovered() || open {
        pal().button_hover
    } else {
        return;
    };
    // It reaches into the menu's margin, past a scrolling menu's edge.
    let clip = ui.clip_rect().expand2(egui::vec2(MENU_LIGHT.x, 0.));
    ui.painter()
        .with_clip_rect(clip)
        .set(backdrop, egui::Shape::rect_filled(response.rect.expand2(MENU_LIGHT), 3., fill));
}
fn island_separator(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(9., 28.), Sense::hover());
    ui.painter().line_segment(
        [
            rect.center() - egui::vec2(0., 8.),
            rect.center() + egui::vec2(0., 8.),
        ],
        Stroke::new(1.0_f32, pal().tint(25)),
    );
}
/// "IMG_0412.jpg · 2026 Iceland · Photo Desk": the photo and its folder.
fn window_title(path: &Path) -> String {
    let folder = path.parent().map(file_name).filter(|name| !name.is_empty());
    match folder {
        Some(folder) => format!("{} · {folder} · Photo Desk", file_name(path)),
        None => format!("{} · Photo Desk", file_name(path)),
    }
}
fn color_image(pixels: &[u8], width: u32, height: u32) -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied([width as usize, height as usize], pixels)
}
/// The photo area's background, as the preferences name it: `auto` is the
/// appearance's recessed surface (a light gray or charcoal), `dark` the dark
/// appearance's charcoal in both appearances.
fn photo_background(value: &str) -> Color32 {
    if value == "dark" { theme::DARK.well } else { pal().well }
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
fn paint_gps_badge(painter: &egui::Painter, rect: Rect, pin: Color32) {
    painter.rect_filled(rect, 4., theme::BADGE_SCRIM);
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
    painter.add(egui::Shape::convex_polygon(points, pin, Stroke::NONE));
    painter.circle_filled(head, 1.45 * scale, theme::BADGE_HOLE);
}
/// The badge of a photo without a position that could get one proposed:
/// the pin's outline, empty, in the colour of positions that wait (a
/// proposed one is that pin filled).
fn paint_gps_badge_hollow(painter: &egui::Painter, rect: Rect) {
    painter.rect_filled(rect, 4., theme::BADGE_SCRIM);
    let scale = rect.height() / 16.;
    let head = rect.center() + egui::vec2(0., -1.6 * scale);
    let radius = 3.4 * scale;
    let tip = rect.center() + egui::vec2(0., 5.3 * scale);
    let spread = (radius / (tip.y - head.y)).acos();
    let down = std::f32::consts::FRAC_PI_2;
    let steps = 20;
    let mut points = vec![tip];
    for step in 0..=steps {
        let angle = down + spread + (std::f32::consts::TAU - 2. * spread) * step as f32 / steps as f32;
        points.push(head + radius * egui::vec2(angle.cos(), angle.sin()));
    }
    painter.add(egui::Shape::closed_line(points, Stroke::new(1.5 * scale, theme::MARKER_PENDING)));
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
        // Rejected: the pick flag, with a cross below its cloth, so it reads
        // as a flag like the other two and not as "close".
        "reject" => {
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
            let (middle, r) = (center + egui::vec2(h * 0.45, h * 0.62), h * 0.34);
            let cross = Stroke::new((height / 8.).max(1.1), color);
            painter.line_segment([middle + egui::vec2(-r, -r), middle + egui::vec2(r, r)], cross);
            painter.line_segment([middle + egui::vec2(-r, r), middle + egui::vec2(r, -r)], cross);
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
        pal().accent
    } else {
        pal().text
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
        pal().accent_tint(if body.hovered() { 60 } else { 40 })
    } else if body.hovered() {
        pal().tint(26)
    } else {
        pal().tint(14)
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
        ui.painter().circle_filled(mark, 8., pal().tint(28));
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
            color: theme::NO_TINT,
        });
    }
    mesh.indices.extend([0, 1, 2, 0, 2, 3]);
    painter.with_clip_rect(area).add(egui::Shape::mesh(mesh));
}
/// The sizes this app was laid out with. They were egui's defaults up to
/// 0.31; later versions ship larger ones. Colours are in `theme.rs`.
fn classic_metrics(style: &mut egui::Style) {
    use egui::{FontFamily::{Monospace, Proportional}, FontId, TextStyle};
    style.spacing.interact_size = egui::vec2(40., 18.);
    style.spacing.button_padding = egui::vec2(10., 7.);
    style.spacing.item_spacing = egui::vec2(8., 7.);
    style.text_styles.insert(TextStyle::Body, FontId::new(12.5, Proportional));
    style.text_styles.insert(TextStyle::Button, FontId::new(12.5, Proportional));
    style.text_styles.insert(TextStyle::Monospace, FontId::new(12., Monospace));
    style.animation_time = 1. / 12.;
    style.interaction.resize_grab_radius_side = 5.;
    // Later versions shade the edges of a scroll area where more follows, which
    // would dim the thumbnails along the edge of the grid and the filmstrip.
    style.spacing.scroll.fade.strength = 0.;
}
/// Sizes, both appearances' colours, the appearance to use, and the fonts.
/// What one line of a wheel notch scrolls: 100 points for Windows' usual
/// 3 lines, as web browsers on Windows scroll.
const POINTS_PER_WHEEL_LINE: f32 = 100. / 3.;
/// The scroll a mouse's wheel notch counts as for zooming: the step zooming
/// was made for, whatever lists scroll per notch.
const ZOOM_NOTCH: f32 = 40.;

/// The wheel's turn this frame, for zooming the photo or the map.
/// `in_lines`: the wheel last turned in notches (a mouse), not points (a
/// touchpad, which keeps its own pace).
fn zoom_delta(ctx: &Context, in_lines: bool) -> f32 {
    let delta = ctx.input(|i| i.smooth_scroll_delta.y);
    if in_lines {
        delta * ZOOM_NOTCH / ctx.options(|o| o.input_options.line_scroll_speed).max(1.)
    } else {
        delta
    }
}

/// How much the photo or the map is zoomed this frame, as a factor; `None`
/// when it is not. `per_point`: what one point of the wheel's turn does.
fn zoom_factor(ctx: &Context, in_lines: bool, per_point: f32) -> Option<f64> {
    let delta = zoom_delta(ctx, in_lines);
    let turned = if delta.abs() > 0.1 { f64::from(delta * per_point).exp() } else { 1. };
    // Two fingers spread on a Mac's trackpad.
    let pinched = if cfg!(target_os = "macos") { f64::from(ctx.input(|i| i.zoom_delta())) } else { 1. };
    let factor = turned * pinched;
    (factor != 1.).then_some(factor)
}

/// A Mac's click with the Control key held is a right-click, in every window
/// of the app.
#[cfg(target_os = "macos")]
#[derive(Default)]
struct ControlClick {
    /// The button is down, and went down as the right one.
    held: bool,
}
#[cfg(target_os = "macos")]
impl egui::Plugin for ControlClick {
    fn debug_name(&self) -> &'static str {
        "control-click"
    }
    fn input_hook(&mut self, _: &Context, input: &mut egui::RawInput) {
        for event in &mut input.events {
            let egui::Event::PointerButton { button, pressed, modifiers, .. } = event else {
                continue;
            };
            if *button == egui::PointerButton::Primary {
                if *pressed {
                    self.held = modifiers.ctrl;
                }
                if self.held {
                    *button = egui::PointerButton::Secondary;
                }
                self.held &= *pressed;
            }
        }
    }
}

fn configure(ctx: &Context, appearance: &str) {
    #[cfg(target_os = "macos")]
    ctx.add_plugin(ControlClick::default());
    #[cfg(target_os = "linux")]
    ctx.add_plugin(crate::caption::Frames::default());
    // A mouse wheel notch scrolls lists and the grid as far as Windows'
    // mouse settings say, not egui's shorter step.
    let line = platform::wheel_scroll_lines() * POINTS_PER_WHEEL_LINE;
    ctx.options_mut(|o| o.input_options.line_scroll_speed = line);
    for palette in [&theme::DARK, &theme::LIGHT] {
        let of = if palette.dark { egui::Theme::Dark } else { egui::Theme::Light };
        ctx.style_mut_of(of, |style| {
            classic_metrics(style);
            style.visuals = theme::visuals(palette);
        });
    }
    ctx.set_theme(theme::preference(appearance));
    ctx.set_fonts(fonts(platform::interface_font()));
}

/// The app's fonts: `interface`, the system's own, before the ones that come
/// along.
pub(crate) fn fonts(interface: std::io::Result<Vec<u8>>) -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    icons::install(&mut fonts);
    if let Ok(bytes) = interface {
        let mut font = egui::FontData::from_owned(bytes);
        if cfg!(target_os = "macos") {
            // The Mac's font has its letters in many sizes, and gives those
            // of a headline unless asked for the ones of small text.
            font.tweak.coords = egui::epaint::text::VariationCoords::new([(b"opsz", 17.)]);
        } else if cfg!(target_os = "linux") {
            // A font there may hold every weight from thin to heavy.
            font.tweak.coords = egui::epaint::text::VariationCoords::new([(b"wght", 400.)]);
        }
        fonts.font_data.insert("interface".into(), Arc::new(font));
        fonts
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default()
            .insert(0, "interface".into());
    }
    // Without a font of the system, only the one of fixed width has arrows.
    if cfg!(not(windows)) {
        fonts.families.entry(egui::FontFamily::Proportional).or_default().push("Hack".into());
    }
    fonts
}

// Automated real-window capture and codec checks use isolated review/settings
// files. Normal launches never enable this mode.
struct Capture {
    output: PathBuf,
    paths: Vec<PathBuf>,
    /// Rest the pointer on the open rule editor's icons: this far right of
    /// the "done" icon's centre.
    hover_editor: Option<f32>,
    /// Rest the pointer this far inside an open popup, named by its id, so
    /// the entry under it shows lit.
    hover_popup: Option<(&'static str, egui::Vec2)>,
    /// Rest the pointer on the preparer's ring beside the folder tree's
    /// title, so its tooltip shows.
    hover_ring: bool,
    /// The pointer was put into a popup; the next step takes it away again,
    /// so the steps after it see no pointer, as before.
    pointer_parked: bool,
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
            hover_popup: None,
            hover_ring: false,
            pointer_parked: false,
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
            cap.hover_popup = None;
            cap.hover_ring = false;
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
                        self.capture_store_sample();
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
                        // The View menu, with the pointer on its third entry.
                        self.clear_filter();
                        egui::Popup::open_id(ctx, Id::unique(VIEW_POPUP));
                        cap.hover_popup = Some((VIEW_POPUP, egui::vec2(60., 64.)));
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
                            .paths
                            .iter()
                            .filter_map(|path| self.metadata.get(path)?.get("captured_at"))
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
                            // The starting charts, whatever an earlier run
                            // in this output folder left in its settings.
                            self.settings.preferences.charts = None;
                            self.settings.preferences.crop_factors.clear();
                            self.crop_factors_changed();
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
                        self.positions_rev += 1;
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
                    34..=36 => {
                        // The File menu, and the zoom menu in the folder view
                        // and on the photo view's toolbar.
                        egui::Popup::close_all(ctx);
                        self.selection.clear();
                        self.settings.preferences.gps_markers = false;
                        self.browser();
                        let popup = match mode {
                            34 => FILE_POPUP,
                            35 => {
                                // The zoom number is in the top row only
                                // while a photo is shown.
                                self.show_folder_view(FolderView::Photo);
                                BAR_ZOOM_POPUP
                            }
                            _ => {
                                self.focus();
                                self.settings.preferences.show_ribbon = true;
                                ISLAND_ZOOM_POPUP
                            }
                        };
                        egui::Popup::open_id(ctx, Id::unique(popup));
                    }
                    37 | 38 => {
                        // The Keywords tab: for one photo, and for a selection
                        // of two with a keyword being typed.
                        egui::Popup::close_all(ctx);
                        self.browser();
                        self.info = true;
                        self.side_tab = place::SideTab::Keywords;
                        self.capture_sample_keywords();
                        let shown = self.visible.clone();
                        self.selection.clear();
                        // The first sample photo is a GIF, which holds no keywords.
                        if let Some(photo) = shown.get(1) {
                            self.select(photo.clone());
                        }
                        if mode == 38 && shown.len() >= 3 {
                            let active = self.selection.click(&shown, self.current.as_ref(), &shown[2], Click { ctrl: true, shift: false });
                            self.select(active);
                            self.capture_keyword_entry("b");
                        }
                    }
                    39 | 40 => {
                        // Placing: a photo given a new place on the map, which
                        // waits for Apply; then the Location tab beside it.
                        // Isolated settings; no files change.
                        egui::Popup::close_all(ctx);
                        self.selection.clear();
                        self.browser();
                        self.capture_sample_metadata();
                        self.settings.preferences.write_xmp = true;
                        self.settings.preferences.map_layer = "builtin".into();
                        self.map.route = false;
                        self.map.fitted = None;
                        self.discard_positions();
                        self.show_folder_view(FolderView::Map);
                        let shown = self.visible.clone();
                        if let Some(photo) = shown.get(1) {
                            self.select(photo.clone());
                            self.place(&[photo.clone()], crate::gps::Position::new(64.9, -18.6));
                        }
                        self.info = mode == 40;
                        self.side_tab = place::SideTab::Location;
                    }
                    41 | 42 => {
                        // The thumbnail grid, with two photos selected; then
                        // its menu of orders, newest capture first.
                        egui::Popup::close_all(ctx);
                        self.discard_positions();
                        self.capture_sample_metadata();
                        self.info = true;
                        self.side_tab = place::SideTab::Information;
                        self.show_home(FolderView::Grid);
                        self.settings.browsing.tile = 168.;
                        let shown = self.visible.clone();
                        if let (Some(first), Some(third)) = (shown.first(), shown.get(2)) {
                            self.select(first.clone());
                            self.selection.click(&shown, Some(first), third, Click { ctrl: true, shift: false });
                        }
                        if mode == 42 {
                            self.sort_by(sorting::SortKey::Captured, true);
                            egui::Popup::open_id(ctx, Id::unique("grid-sort-menu"));
                        }
                    }
                    43 => {
                        // The folder tree beside the grid, the pointer on
                        // the preparer's ring beside its title.
                        egui::Popup::close_all(ctx);
                        self.selection.clear();
                        self.sort_by(sorting::SortKey::Name, false);
                        self.capture_sample_folders();
                        self.info = false;
                        cap.hover_ring = true;
                    }
                    44 => {
                        // The tree beside the photo and its filmstrip.
                        self.show_home(FolderView::Photo);
                        self.info = true;
                    }
                    45 => {
                        // The tree beside the map.
                        self.settings.preferences.map_layer = "builtin".into();
                        self.map.fitted = None;
                        self.show_folder_view(FolderView::Map);
                        self.info = false;
                    }
                    47 | 48 => {
                        // The info overlay over the photo, set 1 at the top
                        // left and set 2 at the top right, and the colour
                        // wheel in the information panel.
                        self.discard_positions();
                        self.place.editor = None;
                        self.capture_sample_metadata();
                        self.show_home(FolderView::Photo);
                        let shown = self.visible.clone();
                        if let Some(photo) = shown.get(1) {
                            self.select(photo.clone());
                        }
                        self.info = true;
                        self.side_tab = place::SideTab::Information;
                        self.settings.preferences.tones = "wheel".into();
                        self.settings.preferences.overlay.shown = if mode == 47 { 1 } else { 2 };
                        self.settings.preferences.overlay.right = mode == 48;
                    }
                    49 | 50 => {
                        // Keywords under the grid's thumbnails, with the
                        // keyword tree beside; then the dialog that asks
                        // before a keyword is deleted. No files change.
                        egui::Popup::close_all(ctx);
                        self.place.editor = None;
                        self.settings.preferences.overlay.shown = 0;
                        self.settings.preferences.tones = "histogram".into();
                        self.capture_sample_keywords();
                        self.capture_keyword_entry("");
                        self.settings.preferences.tile_keywords = true;
                        self.show_home(FolderView::Grid);
                        self.info = true;
                        self.side_tab = place::SideTab::Keywords;
                        let shown = self.visible.clone();
                        self.selection.clear();
                        if let Some(photo) = shown.get(1) {
                            self.select(photo.clone());
                        }
                        if mode == 50 {
                            let keyword = vec!["Building".to_owned()];
                            let below = self.kw.list.count_below(&keyword);
                            self.kw.confirm = Some(keyword_panel::Confirm::Delete { keyword, photos: 3, below });
                        }
                    }
                    51..=53 | 55 | 56 => {
                        // The preferences' other sections, in the smallest
                        // window the program allows.
                        egui::Popup::close_all(ctx);
                        self.kw.confirm = None;
                        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(960., 640.)));
                        self.dialogs.open_preferences(&self.settings.preferences);
                        self.capture_store_sample();
                        use crate::dialogs::Section;
                        self.dialogs.section = match mode {
                            51 => Section::Appearance,
                            52 => Section::Overlay,
                            53 => Section::System,
                            55 => Section::Viewing,
                            _ => Section::Files,
                        };
                    }
                    54 => {
                        // The keyword lists' menu, with a second list made.
                        self.dialogs = Dialogs::default();
                        let _ = self.kw.list.create_list("Tiere");
                        self.kw.list.use_list(0);
                        egui::Popup::open_id(ctx, Id::unique("keyword-list-menu"));
                    }
                    46 => {
                        // The location editor: the map, the list of photos
                        // with one that has no position and one that waits,
                        // and the picked row's details. No files change.
                        self.settings.browsing.folders = false;
                        self.settings.preferences.write_xmp = true;
                        self.capture_sample_metadata();
                        let shown = self.visible.clone();
                        if let Some(data) = shown.get(2).and_then(|third| self.metadata.get_mut(third)) {
                            data.remove("latitude");
                            data.remove("longitude");
                        }
                        self.browser();
                        if let Some(photo) = shown.get(1) {
                            self.select(photo.clone());
                        }
                        // As after selecting all the photos: one marked
                        // photo would be listed alone.
                        self.edit_locations_of(shown.clone());
                        if let Some(editor) = &mut self.place.editor {
                            editor.go = Some(true);
                        }
                        if let Some(photo) = shown.get(3) {
                            self.place(&[photo.clone()], crate::gps::Position::new(64.9, -18.6));
                        }
                    }
                    59 => {
                        // A place opened on the map: five photos taken
                        // around one spot, in Reykjavík, beside the map, one
                        // of them large. Isolated settings; no files change.
                        self.about = false;
                        self.selection.clear();
                        self.set_filter(PhotoFilter::default());
                        self.browser();
                        self.capture_sample_metadata();
                        let spot: Vec<PathBuf> = self.paths.iter().take(5).cloned().collect();
                        for (i, path) in spot.iter().enumerate() {
                            if let Some(data) = self.metadata.get_mut(path) {
                                data.insert("latitude".into(), format!("{:.6}° N", 64.1466 + 0.0004 * i as f64));
                                data.insert("longitude".into(), format!("{:.6}° W", 21.9426 - 0.0006 * i as f64));
                                data.insert("city".into(), "Reykjavík".into());
                            }
                        }
                        self.settings.preferences.map_layer = "builtin".into();
                        self.map.route = true;
                        self.map.fitted = None;
                        self.info = false;
                        self.show_folder_view(FolderView::Map);
                        self.open_photos(spot);
                    }
                    60 => {
                        // Statistics with cameras that state no 35 mm
                        // equivalent: an older Canon whose files give the
                        // sensor size, and a phone with a crop factor set.
                        // Isolated settings; no files change.
                        self.dialogs = Dialogs::default();
                        self.set_filter(PhotoFilter::default());
                        self.browser();
                        self.capture_sample_metadata();
                        for (i, path) in self.paths.clone().iter().enumerate() {
                            let Some(data) = self.metadata.get_mut(path) else {
                                continue;
                            };
                            let sample: &[(&str, &str)] = match i % 6 {
                                1 => &[
                                    ("camera", "Canon EOS 350D DIGITAL"),
                                    ("lens", "EF 50mm f/1.8 II"),
                                    ("focal_length", "50.0 mm"),
                                    ("EXIF/Photo/FocalPlaneXResolution", "3954.2 pixels per inch"),
                                    ("EXIF/Photo/FocalPlaneResolutionUnit", "inch"),
                                    ("EXIF/Photo/PixelXDimension", "3456 pixels"),
                                ],
                                4 => &[("camera", "OnePlus Nord 2T"), ("lens", ""), ("focal_length", "5.6 mm"), ("focal_length_35mm", "0 mm")],
                                _ => continue,
                            };
                            if i % 6 == 1 {
                                data.remove("focal_length_35mm");
                            }
                            data.extend(sample.iter().map(|(key, value)| (key.to_string(), value.to_string())));
                        }
                        self.settings.preferences.charts = Some(vec![
                            crate::charts::ChartSpec::new(crate::charts::ChartKind::Bars, "focal_length"),
                            // A long title beside the unit switch.
                            crate::charts::ChartSpec {
                                measure: crate::charts::Measure::Average,
                                value_field: "focal_length".into(),
                                ..crate::charts::ChartSpec::new(crate::charts::ChartKind::Bars, "camera")
                            },
                            crate::charts::ChartSpec::new(crate::charts::ChartKind::Bars, "iso"),
                            crate::charts::ChartSpec::new(crate::charts::ChartKind::Bars, "exposure"),
                        ]);
                        self.settings.preferences.crop_factors = std::collections::BTreeMap::from([("OnePlus Nord 2T".to_owned(), 4.3)]);
                        self.crop_factors_changed();
                        self.show_folder_view(FolderView::Statistics);
                        self.open_crop_factors(self.canvas_rect.left_top() + egui::vec2(280., 318.));
                    }
                    62..=64 => {
                        // The time charts, over dates spread across three
                        // years: a timeline and a typical year (62), the
                        // grids of years (63), the editor on a grid (64).
                        // Isolated settings; no files change.
                        use crate::charts::{ChartKind, ChartSpec, Cycle, HeatLayout};
                        self.dialogs = Dialogs::default();
                        // The scene before left its editor open.
                        self.close_stats_panels();
                        self.set_filter(PhotoFilter::default());
                        self.browser();
                        self.capture_sample_metadata();
                        for (i, path) in self.paths.clone().iter().enumerate() {
                            let date = format!("{}:{:02}:{:02} {:02}:15:00", 2024 + i / 5, (i * 5) % 12 + 1, 3 + i * 2, 7 + (i * 3) % 14);
                            self.metadata.entry(path.clone()).or_default().insert("captured_at".into(), date);
                        }
                        let dates = |kind: ChartKind| ChartSpec::new(kind, "captured_at");
                        let grid = |layout: HeatLayout| ChartSpec { layout, ..dates(ChartKind::Heatmap) };
                        self.settings.preferences.charts = Some(match mode {
                            62 => vec![
                                dates(ChartKind::Timeline),
                                dates(ChartKind::Typical),
                                ChartSpec { cycle: Cycle::Week, ..dates(ChartKind::Typical) },
                                ChartSpec { cycle: Cycle::Day, ..dates(ChartKind::Typical) },
                            ],
                            63 => vec![grid(HeatLayout::YearMonth), grid(HeatLayout::Calendar)],
                            _ => vec![grid(HeatLayout::WeekdayHour), grid(HeatLayout::YearMonth)],
                        });
                        self.show_folder_view(FolderView::Statistics);
                        if mode == 64 {
                            self.open_chart_editor(0, false);
                        }
                    }
                    61 => {
                        // The chart editor beside its card, on edges of the
                        // user's own. Isolated settings; no files change.
                        self.dialogs = Dialogs::default();
                        self.set_filter(PhotoFilter::default());
                        self.browser();
                        self.capture_sample_metadata();
                        let chart = |field: &str| crate::charts::ChartSpec::new(crate::charts::ChartKind::Bars, field);
                        self.settings.preferences.charts = Some(vec![
                            crate::charts::ChartSpec { groups: crate::charts::Groups::Own, edges: vec![24., 50., 100.], ..chart("focal_length") },
                            chart("lens"),
                            chart("iso"),
                            chart("aperture"),
                        ]);
                        self.settings.preferences.crop_factors.clear();
                        self.crop_factors_changed();
                        self.show_folder_view(FolderView::Statistics);
                        self.open_chart_editor(0, false);
                    }
                    57 => {
                        // The Photos menu for a selection of three: the
                        // rating and flag say how many they change.
                        egui::Popup::close_all(ctx);
                        self.dialogs = Dialogs::default();
                        self.browser();
                        let shown = self.visible.clone();
                        if shown.len() > 2 {
                            self.select(shown[0].clone());
                            let active = self.selection.click(&shown, self.current.as_ref(), &shown[2], Click { ctrl: false, shift: true });
                            self.select(active);
                        }
                        egui::Popup::open_id(ctx, Id::unique(PHOTOS_POPUP));
                    }
                    58 => {
                        // Help ▸ About.
                        egui::Popup::close_all(ctx);
                        self.selection.clear();
                        self.about = true;
                    }
                    65..=67 => {
                        // Positions proposed from nearby photos, in the
                        // location editor: one camera's morning, whose
                        // first photos have no position yet. One proposal
                        // is left out, one is copied from a later photo
                        // (65: picked), one lies between two photos (66:
                        // picked). 67: the grid before any of it, with a
                        // hollow pin on the photos a position can be
                        // proposed for. Isolated settings; no files change.
                        self.dialogs = Dialogs::default();
                        self.close_stats_panels();
                        self.set_filter(PhotoFilter::default());
                        self.place.editor = None;
                        self.discard_positions();
                        self.settings.browsing.folders = false;
                        self.settings.preferences.write_xmp = true;
                        self.settings.preferences.map_layer = "builtin".into();
                        self.settings.preferences.nearby_minutes = 10;
                        self.map.route = false;
                        self.capture_sample_metadata();
                        // Minutes after nine, and where: nowhere for the
                        // photos taken before the camera had found its place.
                        let morning = [(0, None), (3, None), (5, Some((64.1466, -21.9426))), (9, None), (13, Some((64.2620, -21.1240))), (45, None)];
                        let photos = self.visible.clone();
                        for (i, path) in photos.iter().enumerate() {
                            let Some(data) = self.metadata.get_mut(path) else {
                                continue;
                            };
                            data.insert("camera".into(), "SONY ILCE-7M4".into());
                            data.insert("camera_serial".into(), "4711".into());
                            // The rest of the day keeps its sample places.
                            let (minutes, place) = morning.get(i).copied().map_or((60 + 25 * i, None), |(minutes, place)| (minutes, Some(place)));
                            data.insert("captured_at".into(), format!("2026:06:14 {:02}:{:02}:00", 9 + minutes / 60, minutes % 60));
                            match place {
                                Some(Some((latitude, longitude))) => {
                                    data.insert("latitude".into(), format!("{latitude:.6}° N"));
                                    data.insert("longitude".into(), format!("{:.6}° W", -longitude));
                                }
                                Some(None) => {
                                    data.remove("latitude");
                                    data.remove("longitude");
                                }
                                None => {}
                            }
                            match i {
                                2 => drop(data.insert("city".into(), "Reykjavík".into())),
                                4 => drop(data.insert("city".into(), "Þingvellir".into())),
                                _ => {}
                            }
                        }
                        self.positions_rev += 1;
                        self.browser();
                        self.selection.clear();
                        if let Some(first) = photos.first() {
                            self.select(first.clone());
                        }
                        self.settings.preferences.gps_markers = mode == 67;
                        if mode == 67 {
                            self.show_folder_view(FolderView::Grid);
                        } else {
                            self.edit_locations_of(photos.clone());
                            self.propose_nearby(photos.clone());
                            if let Some(first) = photos.first() {
                                self.leave_proposal(first);
                            }
                            if let Some(picked) = photos.get(if mode == 65 { 1 } else { 3 }) {
                                self.location_pick(picked.clone());
                            }
                            if let Some(editor) = &mut self.place.editor {
                                editor.go = Some(true);
                            }
                        }
                        // The notice lies over the buttons under the list.
                        self.message_until = Instant::now();
                        // 65 in the smallest window, as left by the scenes
                        // before; 66 in the window the program starts with.
                        if mode == 66 {
                            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(1280., 850.)));
                        }
                    }
                    _ => {
                        egui::Popup::close_all(ctx);
                        self.about = false;
                        // Nothing waits when the window closes.
                        self.discard_positions();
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
                // Full-frame cameras: the equivalent is the focal length itself.
                ("focal_length_35mm", [24, 85, 16, 200, 35, 70][i % 6].to_string() + " mm"),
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
        self.positions_rev += 1;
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
        // Pictures of the menus, which on a Mac are not in the window.
        if !self.menus_in_window && matches!(cap.step.checked_sub(photos), Some(18 | 34 | 57)) {
            cap.step += 1;
            cap.prepared = false;
            return;
        }
        let ready = if cap.step < photos {
            self.stage.is_some_and(|s| s >= Stage::Preview)
                && self.current.as_ref() == Some(&cap.paths[cap.step])
        } else {
            let settle_ms = match cap.step - photos {
                2 | 3 | 10 => 1700,
                // The metadata index feeds the search, the slider and the calendar.
                17 | 19 | 21 | 24 | 25 | 26 | 36 | 41..=50 => 1200,
                27..=30 | 33 | 59..=67 => 1500,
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
                    "bar-view-menu",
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
                    "bar-file-menu",
                    "bar-zoom-menu",
                    "viewer-zoom-menu",
                    "keywords-tab",
                    "keywords-selection",
                    "map-placing",
                    "location-tab",
                    "grid",
                    "grid-sort",
                    "folders",
                    "folders-photo",
                    "folders-map",
                    "location-editor",
                    "overlay-wheel",
                    "overlay-right",
                    "grid-keywords",
                    "keyword-dialog",
                    "preferences-appearance",
                    "preferences-overlay",
                    "preferences-system",
                    "keyword-lists",
                    "preferences-viewing",
                    "preferences-files",
                    "photos-menu",
                    "about",
                    "map-place",
                    "statistics-crop",
                    "statistics-editor",
                    "statistics-time",
                    "statistics-grids",
                    "statistics-grid-editor",
                    "location-proposals",
                    "location-proposals-between",
                    "thumbnails-proposable",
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
    #[cfg(windows)]
    if arguments
        .first()
        .is_some_and(|a| a == "--register-only" || a == "--setup-defaults")
    {
        let result = platform::register_default_viewer();
        if result.is_ok() && arguments[0] == "--setup-defaults" {
            if let Err(e) = platform::open_default_apps() {
                platform::show_error(&e);
            }
        }
        if let Err(e) = result {
            platform::show_error(&e);
        }
        return;
    }
    // For the uninstaller, which nobody may be watching: it says nothing.
    #[cfg(windows)]
    if arguments.first().is_some_and(|a| a == "--unregister") {
        std::process::exit(i32::from(platform::unregister_default_viewer().is_err()));
    }
    // `--measure-grid <record.json> <folder>`: a timed run of the grid.
    let grid_mode = arguments.first().is_some_and(|a| a == "--measure-grid");
    // `--probe-caption <record.json>`: a check of the merged title bar.
    let probe_mode = arguments.first().is_some_and(|a| a == "--probe-caption");
    let measure_mode = grid_mode || probe_mode || arguments.first().is_some_and(|a| a == "--measure");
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
    // A separate window: the right-click "Open in new Photo Desk window"
    // entry, or Ctrl still held from a Ctrl+double-click in Explorer.
    #[cfg(not(windows))]
    let new_window = false;
    #[cfg(windows)]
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
    crate::filters::set_crop_factors(&settings.preferences.crop_factors);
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
        #[cfg(windows)]
        let _ = std::thread::Builder::new()
            .name("registration-refresh".into())
            .spawn(platform::refresh_stale_registration);
    }
    let size = settings.window_size;
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Photo Desk")
        .with_inner_size(size)
        .with_min_inner_size([960., 640.])
        .with_decorations(!caption_bar::OWN_FRAME);
    // Reopen where the window was, if that place is still on a connected monitor.
    if let Some([x, y]) = settings.window_position {
        let scale = settings.window_scale.clamp(0.5, 4.);
        if platform::point_on_monitor(x + 40., y + 20., scale) {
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
    if cfg!(target_os = "macos") {
        // The Dock shows the icon of the app itself. An empty one here keeps
        // eframe from putting another in its place.
        options.viewport = options.viewport.with_icon(egui::IconData::default());
    } else if let Ok(icon) = image::load_from_memory_with_format(
        include_bytes!("../../assets/photo-desk.png"),
        image::ImageFormat::Png,
    ) {
        let icon = icon.into_rgba8();
        options.viewport = options.viewport.with_icon(egui::IconData {
            width: icon.width(),
            height: icon.height(),
            rgba: icon.into_raw(),
        });
    }
    let grid_timing = measure_output.clone().filter(|_| grid_mode).map(crate::measurement::GridTiming::new);
    let reads_files = grid_mode && arguments.iter().any(|a| a == "--read-files");
    let caption_probe = measure_output.clone().filter(|_| probe_mode).map(crate::caption::Probe::new);
    let measurement = measure_output.filter(|_| !grid_mode && !probe_mode).map(crate::measurement::Measurement::new);
    let capture = capture_output.map(|output| Capture::new(output, paths.clone()));
    let initial_paths = if capture.is_some() { Vec::new() } else { paths };
    let files_writable = !isolated_mode;
    if let Err(e) = eframe::run_native(
        "Photo Desk",
        options,
        Box::new(move |cc| {
            #[cfg(target_os = "linux")]
            platform::dialogs_belong_to(cc);
            #[cfg(not(windows))]
            platform::wakes(cc.egui_ctx.clone());
            let mut app = PhotoApp::new(
                cc.egui_ctx.clone(),
                settings,
                reviews,
                rx,
                Vec::new(),
                capture,
            );
            app.files_writable = files_writable;
            if files_writable {
                app.upkeep_after = Some(store_upkeep::FIRST_TRIM);
            }
            app.reads_files = reads_files;
            app.measurement = measurement;
            if grid_timing.is_some() {
                app.home = FolderView::Grid;
            }
            app.grid_timing = grid_timing;
            if caption_probe.is_some() {
                app.settings.preferences.merge_title_bar = true;
            }
            app.caption_probe = caption_probe;
            app.startup = Some(Startup::new(maximize));
            #[cfg(target_os = "macos")]
            {
                app.menus_in_window = false;
                app.update_menu_bar();
            }
            // While the window is still out of sight, so it is first seen
            // as it will stay.
            crate::caption::install(app.settings.preferences.merge_title_bar);
            if !initial_paths.is_empty() {
                app.open_paths(initial_paths, true);
            }
            #[cfg(target_os = "macos")]
            let app = mac_menus::Shared::new(app);
            Ok(Box::new(app))
        }),
    ) {
        platform::show_error(&format!("Photo Desk could not start: {e}"));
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

#[path = "caption_bar.rs"]
mod caption_bar;
#[path = "rest.rs"]
mod rest;
#[path = "controls.rs"]
mod controls;
use controls::{Mark, Segment, segmented, switch_line};
#[path = "menus.rs"]
mod menus;
#[cfg(target_os = "macos")]
#[path = "mac_menus.rs"]
mod mac_menus;
#[path = "compare.rs"]
mod compare;
#[path = "folders.rs"]
mod folders;
#[path = "store_upkeep.rs"]
mod store_upkeep;
#[path = "grid.rs"]
mod grid;
#[path = "sorting.rs"]
mod sorting;
#[path = "keyword_panel.rs"]
mod keyword_panel;
#[path = "map.rs"]
mod map;
#[path = "map_foot.rs"]
mod map_foot;
#[path = "map_panel.rs"]
mod map_panel;
#[path = "place.rs"]
mod place;
#[path = "place_list.rs"]
mod place_list;
#[path = "place_nearby.rs"]
mod place_nearby;
#[path = "overlay.rs"]
mod overlay;
#[path = "scope.rs"]
mod scope;
#[path = "stats.rs"]
mod stats;
#[path = "tile.rs"]
mod tile;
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
    use crate::review_xmp::FileReview;
    fn app() -> PhotoApp {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // Without the links on the way to it, as the app names folders.
        let root = library::absolute_path(&std::env::temp_dir()).unwrap().join(format!(
            "photo-desk-ui-test-{}-{unique}",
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
            quick: false,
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
    /// A drive that was out of reach for a moment leaves its photos' dates and
    /// sizes as they were: opening the folder again is what tries them again.
    #[cfg(not(windows))]
    #[test]
    fn a_folder_opened_again_tries_the_photos_that_could_not_be_read() {
        let mut app = app();
        let folder = app.settings.path.parent().unwrap().join("stumbled");
        std::fs::create_dir_all(&folder).unwrap();
        let photo = folder.join("photo.jpg");
        std::fs::write(&photo, b"no picture").unwrap();
        let answered = |app: &PhotoApp, patience: u64| {
            app.loader.request_thumbnail(&photo, false);
            app.loader.receiver.recv_timeout(Duration::from_millis(patience)).is_ok()
        };
        assert!(answered(&app, 10_000));
        assert!(!answered(&app, 200), "not again by itself");
        app.open_paths(vec![folder.clone()], false);
        assert!(answered(&app, 10_000), "tried again");
        std::fs::remove_dir_all(folder).unwrap();
    }
    /// The store's upkeep and the preparer as the app drives them: the tree
    /// is prepared in the background, its folders counting as never used;
    /// Preferences count the store; a folder taken out of the tree loses
    /// what was kept for it; "Empty" deletes the rest and says so.
    #[test]
    fn the_tree_is_prepared_and_what_it_kept_goes_with_the_folder_or_on_emptying() {
        let mut app = app();
        let base = app.settings.path.parent().unwrap().to_path_buf();
        let store = app.record_store_dir().unwrap();
        let photos = base.join("tree");
        let sub = photos.join("sub");
        for (path, width) in [(photos.join("a.png"), 16), (sub.join("b.png"), 20)] {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            image::RgbImage::from_pixel(width, 12, image::Rgb([40, 90, 140])).save(&path).unwrap();
        }
        app.settings.browsing.roots = vec![photos.to_string_lossy().into_owned()];
        app.upkeep_after = Some(Duration::ZERO);
        let until = |app: &mut PhotoApp, what: &str, done: &dyn Fn(&PhotoApp) -> bool| {
            let started = Instant::now();
            while !done(app) {
                assert!(started.elapsed() < Duration::from_secs(30), "still waiting for {what}");
                app.poll_upkeep();
                thread::sleep(Duration::from_millis(10));
            }
        };
        until(&mut app, "the preparer", &|app| {
            app.preparer.as_ref().is_some_and(|preparer| preparer.progress().state == crate::prepare::State::Done)
        });
        assert!(app.prepare_status().is_none(), "nothing to show once done");
        let kept = record_store::folder_dir(&store, &sub);
        assert!(kept.join("records.json.gz").is_file() && kept.join("thumbs").is_dir());
        let used = std::fs::metadata(kept.join("folder.txt")).unwrap().modified().unwrap();
        assert_eq!(used, std::time::SystemTime::UNIX_EPOCH, "prepared, never used");

        app.open_preferences();
        until(&mut app, "the count", &|app| app.dialogs.store_bytes.is_some());
        assert_eq!(app.dialogs.store_bytes, Some(crate::store_keeper::usage(&store).bytes));
        assert!(app.dialogs.store_bytes > Some(0));

        app.settings.browsing.roots.clear();
        app.tree_changed(Some(photos.clone()));
        until(&mut app, "the removal", &|_| !kept.exists() && !record_store::folder_dir(&store, &photos).exists());
        assert!(app.preparer.is_none());

        let other = store.join("0123456789abcdef");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("records.json.gz"), [7u8; 900]).unwrap();
        let passed = store.join(crate::prepare::PASSED_OVER);
        std::fs::write(&passed, "thumbnail\tD:\\crash.cr3\n").unwrap();
        app.empty_store();
        until(&mut app, "the emptying", &|app| !app.message.is_empty());
        assert!(!other.exists());
        assert_eq!(std::fs::read_to_string(&passed).unwrap(), "thumbnail\tD:\\crash.cr3\n", "what crashed stays passed over");
        assert_eq!(app.dialogs.store_bytes, Some(0));
        drop(app);
        let _ = std::fs::remove_dir_all(base);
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
        // The thumbnail writer may still be putting `next`'s thumbnail into
        // the store inside it.
        let _ = std::fs::remove_dir_all(folder);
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
            quick: false,
            result: Ok(pixels())
        }));
    }
    /// A photo's embedded picture is shown until its thumbnail comes: the
    /// thumbnail is still asked for, and replaces it; a picture that comes
    /// late does not replace a thumbnail.
    #[test]
    fn a_quick_picture_stands_in_until_the_thumbnail_comes() {
        let mut app = app();
        let path = PathBuf::from("camera.jpg");
        app.store_quick_thumb(path.clone(), &pixels());
        assert!(app.thumb(&path).is_some() && app.thumb_quick.contains(&path));
        app.store_thumb(path.clone(), &pixels());
        assert!(app.thumb(&path).is_some() && !app.thumb_quick.contains(&path));
        app.store_quick_thumb(path.clone(), &pixels());
        assert!(!app.thumb_quick.contains(&path), "a late quick picture is dropped");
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
        assert!(settings.editor_position.is_none() && settings.editor_size.is_none());
        settings.editor_position = Some([-1800., 220.]);
        settings.editor_size = Some([1000., 700.]);
        settings.editor_scale = 1.25;
        settings.save().unwrap();
        let reopened = SettingsStore::load(&settings.path);
        assert!(reopened.window_maximized);
        assert_eq!(reopened.window_position, Some([2100., 140.]));
        assert_eq!(reopened.window_scale, 1.5);
        assert_eq!(reopened.window_size, [1400., 900.]);
        assert_eq!(reopened.editor_position, Some([-1800., 220.]));
        assert_eq!(reopened.editor_size, Some([1000., 700.]));
        assert_eq!(reopened.editor_scale, 1.25);
    }
    /// Each photo is read once per session: back in a folder, photos that
    /// did not change are not read again, and the ratings their files hold
    /// are still at hand when writing ratings to files is switched on.
    /// A mouse wheel notch zooms as much as it did before lists scrolled
    /// further per notch; a touchpad's points are taken as they come.
    #[test]
    fn a_wheel_notch_zooms_the_same_whatever_lists_scroll() {
        let turned = |line: f32, unit: egui::MouseWheelUnit, in_lines: bool| {
            let ctx = Context::default();
            ctx.options_mut(|o| o.input_options.line_scroll_speed = line);
            let mut total = 0.;
            for frame in 0..120 {
                let events = if frame == 0 {
                    vec![egui::Event::MouseWheel {
                        unit,
                        delta: egui::vec2(0., 1.),
                        phase: egui::TouchPhase::Move,
                        source: egui::MouseWheelSource::Unknown,
                        modifiers: egui::Modifiers::NONE,
                    }]
                } else {
                    vec![]
                };
                let input = egui::RawInput { time: Some(frame as f64 / 60.), events, ..Default::default() };
                let _ = ctx.run_ui(input, |ui| total += zoom_delta(ui.ctx(), in_lines));
            }
            total
        };
        for line in [40., 100., 167.] {
            let notch = turned(line, egui::MouseWheelUnit::Line, true);
            assert!((notch - ZOOM_NOTCH).abs() < 0.5, "a notch at {line} points per notch zooms by {notch}");
        }
        let swipe = turned(100., egui::MouseWheelUnit::Point, false);
        assert!((swipe - 1.).abs() < 0.1, "a touchpad's point stays a point: {swipe}");
    }
    #[test]
    fn photos_are_read_once_per_session_and_again_when_they_change() {
        fn settle(app: &mut PhotoApp) {
            let deadline = Instant::now() + Duration::from_secs(5);
            while app.record_pass && Instant::now() < deadline {
                app.poll();
                thread::sleep(Duration::from_millis(5));
            }
            assert!(!app.record_pass, "the pass ends");
            app.poll();
        }
        fn open(app: &mut PhotoApp, paths: &[PathBuf]) {
            app.paths = paths.to_vec();
            app.read_folder_records();
        }
        let mut viewer = app();
        let root = viewer.settings.path.parent().unwrap().join("records");
        let (one, two) = (root.join("one"), root.join("two"));
        std::fs::create_dir_all(&one).unwrap();
        std::fs::create_dir_all(&two).unwrap();
        let (a, b, c) = (one.join("a.jpg"), one.join("b.jpg"), two.join("c.jpg"));
        for photo in [&a, &b, &c] {
            image::RgbImage::from_pixel(8, 8, image::Rgb([90, 120, 150])).save(photo).unwrap();
        }
        let (_, failed) = review_xmp::write_parts(&a, &review_xmp::Edit { review: Some((4, "pick".into())), ..Default::default() });
        assert!(failed.is_empty());
        viewer.files_writable = true;
        viewer.settings.preferences.write_xmp = false;
        let folder = [a.clone(), b.clone()];

        open(&mut viewer, &folder);
        assert_eq!(viewer.meta_total, 2, "both photos are new");
        assert!(viewer.review_import_running);
        settle(&mut viewer);
        assert!(!viewer.review_import_running);
        assert!(viewer.metadata.contains_key(&a) && viewer.kw.photos.contains_key(&b));
        // Ratings are not written to files: the file's rating stays out of
        // the library, but the record keeps it.
        assert_eq!(viewer.reviews.rating(&a), 0);
        assert_eq!(viewer.records[&a].file.as_ref().and_then(|review| review.rating), Some(4));

        // Another folder, then back: nothing is read again.
        open(&mut viewer, std::slice::from_ref(&c));
        settle(&mut viewer);
        for photo in [&a, &b] {
            viewer.metadata.get_mut(photo).unwrap().insert("marker".into(), "kept".into());
        }
        open(&mut viewer, &folder);
        assert_eq!(viewer.meta_total, 0, "no photo is new");
        settle(&mut viewer);
        assert!(viewer.metadata[&a].contains_key("marker") && viewer.metadata[&b].contains_key("marker"));
        assert!(viewer.metadata.contains_key(&c), "the other folder's records stay");

        // Switched on, the file's rating joins the library without a new read.
        viewer.settings.preferences.write_xmp = true;
        viewer.read_folder_records();
        settle(&mut viewer);
        assert_eq!(viewer.reviews.rating(&a), 4);
        assert_eq!(viewer.reviews.flag(&a), "pick");
        assert!(viewer.metadata[&a].contains_key("marker"));

        // A photo changed elsewhere is read again; the others are not.
        image::RgbImage::from_pixel(16, 16, image::Rgb([1, 2, 3])).save(&b).unwrap();
        open(&mut viewer, &folder);
        settle(&mut viewer);
        assert!(viewer.metadata[&a].contains_key("marker"));
        assert!(!viewer.metadata[&b].contains_key("marker"));
        assert_eq!(viewer.metadata[&b].get("width").map(String::as_str), Some("16"));

        // A pass replaced by a newer one leaves nothing waiting.
        viewer.records.clear();
        open(&mut viewer, &folder);
        open(&mut viewer, std::slice::from_ref(&c));
        settle(&mut viewer);
        thread::sleep(Duration::from_millis(50));
        viewer.poll();
        assert!(!viewer.record_pass && !viewer.review_import_running);
        assert_eq!(viewer.meta_done, viewer.meta_total);
        std::fs::remove_dir_all(root).unwrap();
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
        other.read_folder_records();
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
    /// A Mac's Quit ends the program without closing its window, and so
    /// without the window waiting for photos that are being written.
    #[test]
    fn the_program_ends_after_the_last_rating_is_in_its_photo() {
        let mut app = app();
        let folder = app.settings.path.parent().unwrap().join("ending");
        std::fs::create_dir_all(&folder).unwrap();
        let photo = folder.join("photo.jpg");
        image::RgbImage::from_pixel(8, 8, image::Rgb([90, 120, 150])).save(&photo).unwrap();
        app.files_writable = true;
        app.settings.preferences.write_xmp = true;
        app.paths = vec![photo.clone()];
        app.visible = app.paths.clone();
        app.current = Some(photo.clone());
        app.set_rating(4);
        assert_eq!(app.writes_waiting.get(), 1);
        eframe::App::on_exit(&mut app, None);
        assert_eq!(review_xmp::read_review(&photo).unwrap().rating, Some(4));
        // With nothing on its way it ends at once.
        let started = Instant::now();
        app.finish_photo_writes();
        assert!(started.elapsed() < Duration::from_millis(50));
        std::fs::remove_dir_all(folder).unwrap();
    }
    #[test]
    fn positions_reach_the_photo_files_and_a_refused_one_is_put_back() {
        use crate::gps::Position;
        let mut first = app();
        let folder = first.settings.path.parent().unwrap().join("placed");
        std::fs::create_dir_all(&folder).unwrap();
        let (good, bad) = (folder.join("good.jpg"), folder.join("bad.jpg"));
        image::RgbImage::from_pixel(8, 8, image::Rgb([90, 120, 150])).save(&good).unwrap();
        // The same picture with EXIF data that cannot be followed.
        let plain = std::fs::read(&good).unwrap();
        let block = b"Exif\0\0II*\0\xff\xff\xff\x7f not a directory";
        let mut broken = plain[..2].to_vec();
        broken.extend([0xFF, 0xE1]);
        broken.extend(((block.len() + 2) as u16).to_be_bytes());
        broken.extend(block);
        broken.extend(&plain[2..]);
        std::fs::write(&bad, &broken).unwrap();
        first.files_writable = true;
        first.settings.preferences.write_xmp = true;
        first.paths = vec![good.clone(), bad.clone()];
        first.visible = first.paths.clone();
        first.current = Some(good.clone());
        for photo in [&good, &bad] {
            first.metadata.insert(photo.clone(), decode::read_metadata_full(photo).unwrap());
        }
        let written = |app: &mut PhotoApp| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while app.writes_waiting.get() > 0 && Instant::now() < deadline {
                app.poll();
                thread::sleep(Duration::from_millis(10));
            }
            assert_eq!(app.writes_waiting.get(), 0, "the writer answered");
        };
        let in_file = |photo: &Path| place::position_in(&decode::read_metadata_full(photo).unwrap());

        // Placed: nothing is written while it waits.
        let target = Position::new(52.5165, 13.3777).unwrap().with_altitude(Some(63.));
        assert_eq!(first.place(&[good.clone(), bad.clone()], Some(target)), 2);
        assert_eq!(first.position_of(&good), Some(target));
        thread::sleep(Duration::from_millis(300));
        first.poll();
        assert_eq!(std::fs::read(&good).unwrap(), plain);
        assert_eq!(first.writes_waiting.get(), 0);

        // Applied: one photo takes it; the other refuses, is reported, and
        // shows what its file says again.
        assert!(first.apply_positions());
        assert!(!first.positions_wait());
        assert_eq!(first.writes_waiting.get(), 2);
        assert_eq!(first.stored_position(&bad), Some(target), "shown at once");
        written(&mut first);
        assert_eq!(in_file(&good), Some(target));
        assert_eq!(first.stored_position(&good), Some(target));
        assert!(image::open(&good).is_ok());
        assert_eq!(std::fs::read(&bad).unwrap(), broken);
        assert_eq!(first.stored_position(&bad), None, "put back");
        assert_eq!(first.positions_not_written().len(), 1);
        assert_eq!(first.positions_not_written()[0].0, "bad.jpg");

        // Moved (the altitude goes), rated in the same breath, then removed.
        let moved = Position::new(-33.8568, 151.2153).unwrap();
        first.place(&[good.clone()], Some(moved));
        first.apply_positions();
        first.set_rating(3);
        written(&mut first);
        assert_eq!(in_file(&good), Some(moved));
        assert_eq!(review_xmp::read_review(&good).unwrap().rating, Some(3));
        first.place(&[good.clone()], None);
        first.apply_positions();
        written(&mut first);
        assert_eq!(in_file(&good), None);
        assert_eq!(first.stored_position(&good), None);
        assert_eq!(review_xmp::read_review(&good).unwrap().rating, Some(3));
        assert!(image::open(&good).is_ok());

        // Tests and verification runs never touch photo files.
        let mut isolated = app();
        isolated.settings.preferences.write_xmp = true;
        isolated.metadata.insert(good.clone(), Metadata::new());
        let untouched = std::fs::read(&good).unwrap();
        isolated.place(&[good.clone()], Some(target));
        isolated.apply_positions();
        thread::sleep(Duration::from_millis(400));
        isolated.poll();
        assert_eq!(std::fs::read(&good).unwrap(), untouched);
        std::fs::remove_dir_all(folder).unwrap();
    }
    /// What a session read is on disk for the next one: one file per photo
    /// folder, used while the photos are unchanged.
    #[test]
    fn records_kept_on_disk_serve_the_next_session() {
        /// Opens `paths` as the program does, waits until the scan found
        /// `photos` photos and their records are read and handed to the
        /// writer; returns how many had no record when the pass began.
        fn open(app: &mut PhotoApp, paths: Vec<PathBuf>, photos: usize) -> usize {
            app.paths.clear();
            app.open_paths(paths, false);
            let deadline = Instant::now() + Duration::from_secs(5);
            // An opened photo is shown at once, before the scan.
            while app.paths.len() != photos && Instant::now() < deadline {
                app.poll();
                thread::sleep(Duration::from_millis(2));
            }
            let unknown = app.meta_total;
            while (app.record_pass || !app.records_unsaved.is_empty()) && Instant::now() < deadline {
                app.poll();
                thread::sleep(Duration::from_millis(2));
            }
            assert!(!app.record_pass && app.records_unsaved.is_empty(), "read and handed to the writer");
            unknown
        }
        fn session(settings: &Path) -> PhotoApp {
            let (_tx, rx) = mpsc::channel();
            let mut app = PhotoApp::new(
                Context::default(),
                SettingsStore::load(settings),
                ReviewStore::load(settings.with_file_name("reviews.json")),
                rx,
                vec![],
                None,
            );
            app.files_writable = true;
            app.settings.browsing.subfolders = true;
            app
        }
        let settings = app().settings.path;
        let root = settings.parent().unwrap().join("kept");
        let (photos, elsewhere) = (root.join("photos"), root.join("elsewhere"));
        let inner = photos.join("inner");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::create_dir_all(&elsewhere).unwrap();
        let (a, b, c, d) = (photos.join("a.jpg"), photos.join("b.jpg"), inner.join("c.jpg"), elsewhere.join("d.jpg"));
        for photo in [&a, &b, &c, &d] {
            image::RgbImage::from_pixel(8, 8, image::Rgb([90, 120, 150])).save(photo).unwrap();
        }
        for (photo, rating) in [(&a, 4), (&c, 1)] {
            let (_, failed) = review_xmp::write_parts(photo, &review_xmp::Edit { review: Some((rating, "pick".into())), ..Default::default() });
            assert!(failed.is_empty());
        }

        let mut first = session(&settings);
        assert_eq!(open(&mut first, vec![photos.clone()], 3), 3, "all new");
        first.finish_record_writes();
        let store = first.record_store_dir().unwrap();
        for folder in [&photos, &inner] {
            assert!(record_store::file_of(&store, folder).exists(), "one file per folder: {folder:?}");
        }

        // Another program changes a rating in between, inside the photo's
        // XMP packet: the size stays, only the time tells.
        let size = std::fs::metadata(&c).unwrap().len();
        let (_, failed) = review_xmp::write_parts(&c, &review_xmp::Edit { review: Some((2, "pick".into())), ..Default::default() });
        assert!(failed.is_empty());
        assert_eq!(std::fs::metadata(&c).unwrap().len(), size, "the rating fits the packet");

        // The next session reads nothing else. To be sure, the photo is made
        // unreadable with its size and time kept: read, it would lose its
        // details and its rating.
        let stat = std::fs::metadata(&a).unwrap();
        std::fs::write(&a, vec![0; stat.len() as usize]).unwrap();
        std::fs::File::options().write(true).open(&a).unwrap().set_modified(stat.modified().unwrap()).unwrap();
        let mut second = session(&settings);
        assert_eq!(open(&mut second, vec![photos.clone()], 3), 0, "every photo has its record");
        assert_eq!(second.metadata[&a].get("width").map(String::as_str), Some("8"));
        assert_eq!(second.records[&a].file.as_ref().and_then(|review| review.rating), Some(4));
        assert!(second.kw.photos.contains_key(&b));
        assert_eq!(second.records[&c].file.as_ref().and_then(|review| review.rating), Some(2), "read again");
        second.finish_record_writes();

        // A photo changed in between is read again. Two photos opened from
        // Explorer: the folder's other records stay in its file.
        image::RgbImage::from_pixel(16, 16, image::Rgb([1, 2, 3])).save(&b).unwrap();
        let mut third = session(&settings);
        assert_eq!(open(&mut third, vec![b.clone(), d.clone()], 2), 1, "only the photo from elsewhere is new");
        assert_eq!(third.metadata[&b].get("width").map(String::as_str), Some("16"));
        third.finish_record_writes();
        let kept = record_store::load(&store, &photos);
        assert_eq!(kept.len(), 2, "both photos stay in the folder's file");
        let changed = kept.iter().find(|record| record.path == b).unwrap();
        assert_eq!(changed.details.get("width").map(String::as_str), Some("16"));
        assert_eq!(record_store::load(&store, &elsewhere).len(), 1);
        let _ = std::fs::remove_dir_all(settings.parent().unwrap());
    }
    /// A change made here (keywords, a position) is never written to disk
    /// with the photo's old stamp, and a pass before it reaches the file
    /// keeps it.
    #[test]
    fn an_edited_photo_keeps_its_change_and_is_not_written_to_disk() {
        use crate::keywords::Step;
        fn settle(app: &mut PhotoApp) {
            let deadline = Instant::now() + Duration::from_secs(5);
            while app.record_pass && Instant::now() < deadline {
                app.poll();
                thread::sleep(Duration::from_millis(5));
            }
            assert!(!app.record_pass, "the pass ends");
        }
        let mut viewer = app();
        let folder = viewer.settings.path.parent().unwrap().join("edited");
        std::fs::create_dir_all(&folder).unwrap();
        let (a, b) = (folder.join("a.jpg"), folder.join("b.jpg"));
        for photo in [&a, &b] {
            image::RgbImage::from_pixel(8, 8, image::Rgb([90, 120, 150])).save(photo).unwrap();
        }
        viewer.settings.preferences.write_xmp = true;
        viewer.files_writable = true;
        viewer.paths = vec![a.clone(), b.clone()];
        viewer.visible = viewer.paths.clone();
        viewer.record_folders.insert(folder.clone());
        viewer.read_folder_records();
        settle(&mut viewer);
        assert!(viewer.records.contains_key(&a) && viewer.kw.photos.contains_key(&a));

        // The change stays in memory: nothing is written to the file.
        viewer.files_writable = false;
        viewer.current = Some(a.clone());
        let wald = vec!["Wald".to_owned()];
        viewer.change_keywords(vec![Step::Add(wald.clone())]);
        assert!(viewer.records[&a].edited);
        viewer.read_folder_records();
        settle(&mut viewer);
        assert!(viewer.kw.photos[&a].contains(&wald), "a pass keeps the change");

        viewer.records_unsaved.insert(folder.clone());
        viewer.finish_record_writes();
        let kept = record_store::load(&viewer.record_store_dir().unwrap(), &folder);
        assert_eq!(kept.iter().map(|record| record.path.clone()).collect::<Vec<_>>(), vec![b]);
        let _ = std::fs::remove_dir_all(viewer.settings.path.parent().unwrap());
    }
    /// The keywords of folders seen before stay known; renaming a keyword
    /// still changes the open folder's photos only.
    #[test]
    fn a_renamed_keyword_leaves_the_photos_of_other_folders_alone() {
        use crate::keywords::tests::{path as keyword, set};
        use crate::keywords::{Change, Step};
        let mut viewer = app();
        let root = viewer.settings.path.parent().unwrap().join("rename-scope");
        let (one, two) = (root.join("one"), root.join("two"));
        std::fs::create_dir_all(&one).unwrap();
        std::fs::create_dir_all(&two).unwrap();
        let (shown, other) = (one.join("a.jpg"), two.join("b.jpg"));
        for photo in [&shown, &other] {
            image::RgbImage::from_pixel(8, 8, image::Rgb([90, 120, 150])).save(photo).unwrap();
            let edit = review_xmp::Edit { keywords: Some(Change(vec![Step::Add(keyword("Wald"))])), ..Default::default() };
            assert!(review_xmp::write_parts(photo, &edit).1.is_empty());
        }
        let untouched = std::fs::read(&other).unwrap();
        viewer.files_writable = true;
        viewer.settings.preferences.write_xmp = true;
        viewer.kw.list.absorb(&set(&["Wald"]));
        let settle = |app: &mut PhotoApp, done: &dyn Fn(&PhotoApp) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !done(app) && Instant::now() < deadline {
                app.poll();
                thread::sleep(Duration::from_millis(10));
            }
            app.poll();
        };
        // The other folder first, then the one that is shown.
        for folder in [&other, &shown] {
            viewer.paths = vec![folder.clone()];
            viewer.visible = viewer.paths.clone();
            viewer.keywords_folder_changed();
            viewer.read_folder_records();
            settle(&mut viewer, &|app| !app.record_pass);
        }
        assert!(viewer.kw.photos.contains_key(&other), "known from before");
        viewer.rename_keyword(&keyword("Wald"), "Forst");
        let renamed = set(&["Forst"]);
        settle(&mut viewer, &|_| review_xmp::read_keywords(&shown).is_ok_and(|read| read.same_keywords(&renamed)));
        assert!(review_xmp::read_keywords(&shown).unwrap().same_keywords(&renamed));
        thread::sleep(Duration::from_millis(100));
        viewer.poll();
        assert_eq!(std::fs::read(&other).unwrap(), untouched, "the other folder's photo");
        assert!(viewer.kw.photos[&other].same_keywords(&set(&["Wald"])));
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn keywords_reach_the_photo_files_and_a_new_session_reads_them() {
        use crate::keywords::tests::{path as keyword, set};
        use crate::keywords::{KeywordSet, Step};
        let mut first = app();
        let folder = first.settings.path.parent().unwrap().join("tagged");
        std::fs::create_dir_all(&folder).unwrap();
        let photos: Vec<PathBuf> = ["a.jpg", "b.jpg", "c.bmp"].iter().map(|name| folder.join(name)).collect();
        for photo in &photos {
            image::RgbImage::from_pixel(8, 8, image::Rgb([90, 120, 150])).save(photo).unwrap();
        }
        let (a, b, c) = (photos[0].clone(), photos[1].clone(), photos[2].clone());
        let untouched = std::fs::read(&c).unwrap();
        first.files_writable = true;
        first.paths = photos.clone();
        first.visible = photos.clone();
        first.current = Some(a.clone());
        // Nothing can be changed before the photos' keywords are known.
        first.change_keywords(vec![Step::Add(keyword("Wald"))]);
        assert!(first.kw.photos.is_empty());
        for photo in [&a, &b] {
            first.keywords_read(photo.clone(), KeywordSet::default());
        }
        // One keyword for the whole selection, a second for one photo, and a
        // rating in between: all through the same queue.
        for photo in [&b, &c] {
            let active = first.selection.click(&photos, first.current.as_ref(), photo, Click { ctrl: true, shift: false });
            first.current = Some(active);
        }
        first.change_keywords(vec![Step::Add(keyword("Bauwerk/Turm"))]);
        first.selection.clear();
        first.current = Some(a.clone());
        first.set_rating(3);
        first.change_keywords(vec![Step::Add(keyword("Wald"))]);
        let both = set(&["Bauwerk", "Bauwerk/Turm"]);
        let three = set(&["Bauwerk", "Bauwerk/Turm", "Wald"]);
        assert_eq!(first.kw.photos[&a], three, "shown at once");
        let settle = |app: &mut PhotoApp, done: &dyn Fn() -> bool| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !done() && Instant::now() < deadline {
                app.poll();
                thread::sleep(Duration::from_millis(10));
            }
            app.poll();
        };
        // A read may fall into the moment a file is being replaced.
        let in_file = |photo: &PathBuf| {
            (0..50)
                .find_map(|_| {
                    let read = review_xmp::read_keywords(photo).ok();
                    if read.is_none() {
                        thread::sleep(Duration::from_millis(10));
                    }
                    read
                })
                .expect("the photo can be read")
        };
        settle(&mut first, &|| in_file(&a) == three && in_file(&b) == both);
        assert_eq!((in_file(&a), in_file(&b)), (three.clone(), both.clone()));
        settle(&mut first, &|| review_xmp::read_review(&a).is_ok_and(|review| review.rating == Some(3)));
        assert_eq!(std::fs::read(&c).unwrap(), untouched, "a format without room for keywords");
        assert!(!first.kw.photos.contains_key(&c));
        assert!(image::open(&a).is_ok());
        let listed: Vec<String> = first.kw.list.paths().iter().map(|p| p.join("/")).collect();
        assert_eq!(listed, ["Bauwerk", "Bauwerk/Turm", "Wald"]);
        assert!(first.settings.path.with_file_name("keywords.json").exists());

        // Ctrl+Z takes back the last change, in the file too.
        first.undo_keywords();
        assert_eq!(first.kw.photos[&a], both);
        settle(&mut first, &|| in_file(&a) == both);
        assert_eq!(in_file(&a), both);
        assert!((0..50).any(|_| {
            thread::sleep(Duration::from_millis(10));
            review_xmp::read_review(&a).is_ok_and(|review| review.rating == Some(3))
        }));

        // Renaming changes the list and the photos of the open folder.
        first.rename_keyword(&keyword("Bauwerk/Turm"), "Wachturm");
        let renamed = set(&["Bauwerk", "Bauwerk/Wachturm"]);
        settle(&mut first, &|| in_file(&a) == renamed && in_file(&b) == renamed);
        assert!(in_file(&a).same_keywords(&renamed) && in_file(&b).same_keywords(&renamed));
        assert!(!first.kw.list.contains(&keyword("Bauwerk/Turm")));

        // Another session reads them from the files and knows the names.
        let mut other = app();
        other.files_writable = true;
        other.paths = photos.clone();
        other.keywords_folder_changed();
        other.read_folder_records();
        let deadline = Instant::now() + Duration::from_secs(5);
        while (other.kw.photos.len() < 2 || other.review_import_running) && Instant::now() < deadline {
            other.poll();
            thread::sleep(Duration::from_millis(10));
        }
        assert!(other.kw.photos[&a].same_keywords(&renamed) && other.kw.photos[&b].same_keywords(&renamed));
        // What the photos carry does not join its list by itself; asked, it does.
        assert!(!other.kw.list.contains(&keyword("Bauwerk/Wachturm")));
        other.add_shown_keywords();
        assert!(other.kw.list.contains(&keyword("Bauwerk/Wachturm")));
        assert_eq!(other.reviews.rating(&a), 3);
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

