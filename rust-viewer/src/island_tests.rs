//! Real egui frames and pointer events exercise the floating viewer controls.
//! This is a child of app.rs so its fixtures cannot reach normal user settings.
use super::*;
use crate::filters::Rule;
use crate::shortcuts::CTRL;
use eframe::egui::{Event, FullOutput, Modifiers, PointerButton, RawInput};

/// One of these words, the one this system has.
const fn on(windows: &'static str, a_mac: &'static str, linux: &'static str) -> &'static str {
    if cfg!(target_os = "macos") {
        a_mac
    } else if cfg!(windows) {
        windows
    } else {
        linux
    }
}
const SHOW_IN_FOLDER: &str = on("Show in Explorer", "Show in Finder", "Show in folder");
/// The setting that makes the app the default for photos, and its button.
const OPEN_BY_DOUBLE_CLICK: (&str, &str) = (
    on("Open from Windows", "Open photos with Photo Desk", "Open photos with Photo Desk"),
    on("Set up double-click opening…", "Set up double-click opening…", "Set up double-click opening"),
);
const TURN_FILTER_OFF: &str = on("Turn filter off · Ctrl+L", "Turn filter off · ⌘L", "Turn filter off · Ctrl+L");
const EXTERNAL_FOCUSED: &str = on(
    "Show photos opened from Windows in the photo-only view",
    "Show photos opened from the Finder in the photo-only view",
    "Show photos opened from the file manager in the photo-only view",
);

fn viewer() -> PhotoApp {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "photo-desk-island-test-{}-{unique}",
        std::process::id()
    ));
    let (_tx, rx) = mpsc::channel();
    let mut app = PhotoApp::new(
        Context::default(),
        SettingsStore::load(root.join("settings.json")),
        ReviewStore::load(root.join("reviews.json")),
        rx,
        vec![],
        None,
    );
    app.focused = true;
    app.view.sizing = Sizing::Fill;
    app.settings.preferences.show_ribbon = false;
    app.current = Some(PathBuf::from(
        "A long photographic filename with spaces and camera metadata.jpg",
    ));
    app.paths = vec![app.current.clone().unwrap()];
    app.visible = app.paths.clone();
    app.display(
        Stage::Full,
        Arc::new(Decoded {
            pixels: Arc::from([127u8; 16]),
            width: 2,
            height: 2,
            original_size: [6000, 4000],
            metadata: Metadata::new(),
            histogram: [[0; 256]; 3],
            preview: false,
            frames: vec![],
            elapsed_ms: 4.,
            format: "JPG".into(),
        }),
    );
    app
}

thread_local! {
    /// The height of the window the frames of a test are drawn in.
    static WINDOW_HEIGHT: std::cell::Cell<f32> = const { std::cell::Cell::new(800.) };
}
fn frame(app: &mut PhotoApp, width: f32, time: f64, events: Vec<Event>) -> FullOutput {
    frame_with(app, width, time, Modifiers::NONE, events)
}

/// One frame with these modifier keys held. egui keeps the modifier state
/// between frames, so every frame states it first.
fn frame_with(
    app: &mut PhotoApp,
    width: f32,
    time: f64,
    modifiers: Modifiers,
    events: Vec<Event>,
) -> FullOutput {
    let ctx = app.ctx.clone();
    let mut all = vec![Event::ModifiersChanged(modifiers)];
    all.extend(events);
    ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(width, WINDOW_HEIGHT.get()))),
            time: Some(time),
            events: all,
            ..Default::default()
        },
        |ui| app.render(ui),
    )
}

fn find_text(output: &FullOutput, expected: &str) -> Option<Rect> {
    fn visit(shape: &egui::Shape, expected: &str) -> Option<Rect> {
        match shape {
            egui::Shape::Text(text) if text.galley.text() == expected => {
                Some(text.visual_bounding_rect())
            }
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| visit(shape, expected)),
            _ => None,
        }
    }
    output
        .shapes
        .iter()
        .find_map(|shape| visit(&shape.shape, expected))
}

/// The first text drawn that ends with `ending`, such as the zoom's "73%".
fn find_text_ending(output: &FullOutput, ending: &str) -> Option<Rect> {
    fn visit(shape: &egui::Shape, ending: &str) -> Option<Rect> {
        match shape {
            egui::Shape::Text(text) if text.galley.text().ends_with(ending) => Some(text.visual_bounding_rect()),
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| visit(shape, ending)),
            _ => None,
        }
    }
    output.shapes.iter().find_map(|shape| visit(&shape.shape, ending))
}

/// The first text drawn that starts with `start`.
fn find_text_starting(output: &FullOutput, start: &str) -> Option<Rect> {
    fn visit(shape: &egui::Shape, start: &str) -> Option<Rect> {
        match shape {
            egui::Shape::Text(text) if text.galley.text().starts_with(start) => Some(text.visual_bounding_rect()),
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| visit(shape, start)),
            _ => None,
        }
    }
    output.shapes.iter().find_map(|shape| visit(&shape.shape, start))
}

/// Every place `expected` is drawn, in drawing order.
fn find_texts(output: &FullOutput, expected: &str) -> Vec<Rect> {
    fn visit(shape: &egui::Shape, expected: &str, found: &mut Vec<Rect>) {
        match shape {
            egui::Shape::Text(text) if text.galley.text() == expected => found.push(text.visual_bounding_rect()),
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| visit(shape, expected, found)),
            _ => {}
        }
    }
    let mut found = Vec::new();
    for shape in &output.shapes {
        visit(&shape.shape, expected, &mut found);
    }
    found
}

fn click(app: &mut PhotoApp, width: f32, position: Pos2, time: f64) -> FullOutput {
    frame(app, width, time, vec![Event::PointerMoved(position)]);
    frame(
        app,
        width,
        time + 0.01,
        vec![Event::PointerButton {
            pos: position,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        }],
    );
    frame(
        app,
        width,
        time + 0.02,
        vec![Event::PointerButton {
            pos: position,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        }],
    );
    frame(app, width, time + 0.03, vec![])
}

fn reveal(app: &mut PhotoApp, width: f32) -> FullOutput {
    frame(
        app,
        width,
        0.,
        vec![Event::PointerMoved(egui::pos2(width / 2., 3.))],
    );
    frame(app, width, 0.02, vec![]);
    frame(app, width, 0.04, vec![])
}

#[test]
fn more_menu_survives_moving_below_the_top_edge_and_idle_timeout() {
    let mut app = viewer();
    let width = 1280.;
    let visible = reveal(&mut app, width);
    assert!(find_text(&visible, "More").is_some());
    let more = app.chrome_more_rect.expect("floating controls expose More");
    let open = click(&mut app, width, more.center(), 0.10);
    let item = find_text(&open, "Start slideshow").expect("More opens the actual photo menu");
    assert!(
        item.center().y > 60.,
        "test must leave the old top-edge hover band"
    );

    let idle = frame(
        &mut app,
        width,
        10.,
        vec![Event::PointerMoved(item.center())],
    );
    assert!(
        app.chrome_menu_open,
        "the toolbar retains ownership of its open menu"
    );
    assert!(
        find_text(&idle, "Start slideshow").is_some(),
        "the open popup must keep its toolbar rendered after auto-hide expires"
    );
    let idle_again = frame(&mut app, width, 30., vec![]);
    let info = find_text(&idle_again, "Start slideshow")
        .expect("popup remains usable without continuous pointer movement");
    click(&mut app, width, info.center(), 30.1);
    assert!(
        app.slideshow,
        "a delayed popup click still activates its command"
    );
    assert!(!app.chrome_menu_open, "selecting a command closes its menu");
}

#[test]
fn more_menu_lists_only_what_the_toolbar_does_not_show() {
    for (width, toolbar_has_info) in [(1280., true), (900., false)] {
        let mut app = viewer();
        reveal(&mut app, width);
        let more = app.chrome_more_rect.expect("floating controls expose More");
        let open = click(&mut app, width, more.center(), 0.10);
        assert!(find_text(&open, SHOW_IN_FOLDER).is_some(), "{width}");
        for always_on_toolbar in ["Fit entire photo", "Fill viewing area", "Keep toolbar visible", "Browse folder"] {
            assert!(
                find_text(&open, always_on_toolbar).is_none(),
                "{always_on_toolbar} is already on the toolbar at {width}"
            );
        }
        assert_eq!(
            find_text(&open, "Photo information").is_some(),
            !toolbar_has_info,
            "Photo information appears in More only when the toolbar hides it ({width})"
        );
        assert!(
            find_text(&open, "Rotate counterclockwise").is_none(),
            "counterclockwise rotation is keyboard-only"
        );
    }
}

#[test]
fn counterclockwise_rotation_is_keyboard_only() {
    // Not in the right-click menu either …
    let mut app = viewer();
    frame(&mut app, 1280., 0., vec![]);
    let center = app.canvas_rect.center();
    frame(&mut app, 1280., 0.05, vec![Event::PointerMoved(center)]);
    frame(
        &mut app,
        1280.,
        0.06,
        vec![Event::PointerButton {
            pos: center,
            button: PointerButton::Secondary,
            pressed: true,
            modifiers: Modifiers::NONE,
        }],
    );
    let menu = frame(
        &mut app,
        1280.,
        0.07,
        vec![Event::PointerButton {
            pos: center,
            button: PointerButton::Secondary,
            pressed: false,
            modifiers: Modifiers::NONE,
        }],
    );
    let menu = if find_text(&menu, SHOW_IN_FOLDER).is_some() {
        menu
    } else {
        frame(&mut app, 1280., 0.08, vec![])
    };
    assert!(find_text(&menu, SHOW_IN_FOLDER).is_some(), "right-click menu is open");
    assert!(find_text(&menu, "Rotate counterclockwise").is_none());
    // … but Ctrl+[ still rotates the view.
    let mut app = viewer();
    frame(&mut app, 1280., 0., vec![]);
    frame(
        &mut app,
        1280.,
        0.1,
        vec![Event::Key {
            key: egui::Key::OpenBracket,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: CTRL,
        }],
    );
    assert_eq!(app.view.quarter_turns, 3);
}

#[test]
fn escape_closes_more_before_leaving_the_photo_view() {
    let mut app = viewer();
    reveal(&mut app, 1280.);
    let more = app.chrome_more_rect.unwrap();
    click(&mut app, 1280., more.center(), 0.10);
    assert!(app.chrome_menu_open);
    frame(
        &mut app,
        1280.,
        0.20,
        vec![Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
    );
    assert!(!app.chrome_menu_open, "Escape dismisses the open menu");
    assert!(
        app.focused,
        "dismissing a menu must not leave the photo view"
    );
}

#[test]
fn revealed_controls_fit_narrow_and_wide_viewports_without_resizing_the_photo() {
    for width in [960., 1280., 1920.] {
        let mut app = viewer();
        let output = reveal(&mut app, width);
        let more =
            find_text(&output, "More").expect("More remains reachable at every supported width");
        let island = app
            .chrome_rect
            .expect("the visible island records its bounds");
        assert!(
            island.width() <= width - 16. + 0.1,
            "island retains outer gutters at {width} points: {island:?}"
        );
        assert!(
            island.height() <= 50.,
            "island remains a single compact row: {island:?}"
        );
        assert!(
            (island.center().x - width / 2.).abs() <= 1.,
            "island is centered at {width} points: {island:?}"
        );
        assert!(
            more.left() >= 0. && more.right() <= width,
            "More is fully inside a {width}-point viewport: {more:?}"
        );
        assert!(
            more.top() > 0.,
            "controls leave a visible gap above the island"
        );
        assert!(
            (app.canvas_rect.width() - width).abs() <= 0.1
                && (app.canvas_rect.height() - 800.).abs() <= 0.1,
            "the island never reserves layout space above the photo"
        );
        // The focused canvas occupies the window while the island is an overlay.
        // A full-width layout panel would reduce the automatic Fill dimensions.
        let image_rect = app
            .view
            .image_rect(Rect::from_min_size(Pos2::ZERO, egui::vec2(width, 800.)));
        assert!(
            image_rect.top() <= 0.01 && image_rect.bottom() >= 799.99,
            "floating controls cannot reserve a strip of canvas height"
        );
        assert!(
            find_text(&output, "Fit").is_none() && find_text(&output, "Fill").is_none(),
            "Fit and Fill are no longer words on the toolbar"
        );
        // They are one click away, under the zoom number.
        let zoom = find_text_ending(&output, "%").expect("the zoom number is on the toolbar");
        assert!(island.contains(zoom.center()), "{zoom:?} in {island:?}");
        let menu = click(&mut app, width, zoom.center(), 0.2);
        assert!(find_text(&menu, "Fit entire photo").is_some(), "{width}");
        let fill = find_text(&menu, "Fill viewing area").expect("fill in the zoom menu");
        assert!(fill.left() >= 0. && fill.right() <= width, "the menu is inside the window: {fill:?}");
    }
}

#[test]
fn the_zoom_number_opens_fit_fill_and_actual_pixels() {
    // On the photo view's toolbar …
    let mut app = viewer();
    let output = reveal(&mut app, 1280.);
    assert_eq!(app.view.sizing, Sizing::Fill);
    let zoom = find_text_ending(&output, "%").expect("zoom number");
    let menu = click(&mut app, 1280., zoom.center(), 0.2);
    let fit = find_text(&menu, "Fit entire photo").expect("the zoom menu is open");
    let idle = frame(&mut app, 1280., 20., vec![Event::PointerMoved(fit.center())]);
    assert!(
        find_text(&idle, "Fit entire photo").is_some(),
        "the open zoom menu keeps its toolbar after the hide delay"
    );
    click(&mut app, 1280., fit.center(), 20.1);
    assert_eq!(app.view.sizing, Sizing::Fit);
    let closed = frame(&mut app, 1280., 20.3, vec![]);
    assert!(find_text(&closed, "Fit entire photo").is_none(), "choosing closes the menu");
    assert!(app.focused, "the photo view stays");
    // … and in the folder view's bar.
    let mut app = folder_view();
    frame(&mut app, 1280., 0., vec![]);
    let output = frame(&mut app, 1280., 0.1, vec![]);
    let zoom = find_text_ending(&output, "%").expect("zoom number in the bar");
    assert!(zoom.bottom() <= 44., "{zoom:?}");
    let menu = click(&mut app, 1280., zoom.center(), 0.2);
    let actual = find_text(&menu, "Actual pixels (100%)").expect("100% in the zoom menu");
    click(&mut app, 1280., actual.center(), 0.4);
    assert_eq!(app.view.sizing, Sizing::Manual);
    let output = frame(&mut app, 1280., 0.6, vec![]);
    assert!(find_text(&output, "100%").is_some(), "the number shows the new zoom");
}

#[test]
fn island_stays_centered_inside_the_photo_when_information_panel_is_open() {
    for width in [960., 1280., 1920.] {
        let mut app = viewer();
        app.viewer_info = true;
        let output = reveal(&mut app, width);
        let island = app
            .chrome_rect
            .expect("sidebar leaves the viewer controls reachable");
        let canvas = app.canvas_rect;
        assert!(
            canvas.width() < width,
            "the fixture must actually show the information panel"
        );
        assert!(
            (island.center().x - canvas.center().x).abs() <= 1.,
            "island centers on the photo rather than the whole window: {island:?}, {canvas:?}"
        );
        assert!(
            island.left() >= canvas.left() + 7. && island.right() <= canvas.right() - 7.,
            "island keeps its gutters inside the reduced photo canvas: {island:?}, {canvas:?}"
        );
        assert!(
            find_text(&output, "More").is_some(),
            "overflow actions remain available beside photo information"
        );
    }
}

#[test]
fn information_search_reveals_source_fields_and_never_shows_another_photos_details() {
    let mut app = viewer();
    app.viewer_info = true;
    let current = app.current.clone().unwrap();
    app.information_cache.insert(
        PathBuf::from("a different photo.jpg"),
        Ok(Metadata::from([(
            "EXIF/Photo/BodySerialNumber".into(),
            "Previous camera 112233".into(),
        )])),
    );
    app.information_cache.insert(
        current,
        Ok(Metadata::from([(
            "EXIF/Photo/BodySerialNumber".into(),
            "Current camera 998877".into(),
        )])),
    );
    app.metadata_search = "BodySerialNumber".into();
    frame(&mut app, 1280., 0., vec![]);
    let output = frame(&mut app, 1280., 0.5, vec![]);
    assert!(find_text(&output, "Current camera 998877").is_some());
    assert!(find_text(&output, "Previous camera 112233").is_none());
    assert!(find_text(&output, "RATING AND FLAG").is_some());
    let value = find_text(&output, "Current camera 998877").unwrap();
    assert!(value.left() >= app.canvas_rect.right() && value.right() <= 1280.);
}

#[test]
fn information_empty_field_switch_updates_the_panel_and_survives_reopening() {
    let mut app = viewer();
    app.viewer_info = true;
    app.information_cache
        .insert(app.current.clone().unwrap(), Ok(Metadata::new()));
    app.metadata_search = "exposure_compensation".into();
    frame(&mut app, 1280., 0., vec![]);
    let output = frame(&mut app, 1280., 0.5, vec![]);
    assert!(find_text(&output, "No matching metadata").is_some());
    let switch = find_text(&output, "Show empty fields").unwrap();
    let output = click(&mut app, 1280., switch.center(), 0.6);
    assert!(app.settings.preferences.show_empty_metadata);
    assert!(find_text(&output, "Exposure compensation").is_some());
    assert!(find_text(&output, "No matching metadata").is_none());
    let reopened = SettingsStore::load(&app.settings.path);
    assert!(reopened.preferences.show_empty_metadata);
}

fn folder_view() -> PhotoApp {
    let mut app = viewer();
    app.focused = false;
    app.view.sizing = Sizing::Fit;
    app.settings.last_folder = r"D:\Photos\2026 Iceland".into();
    app
}

fn key(key: egui::Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

/// Releasing a key, so the next press of it is not treated as key repeat.
fn release(key: egui::Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: false,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

#[test]
fn folder_view_has_one_compact_top_bar_and_a_filter_bar_below_it() {
    let mut app = folder_view();
    frame(&mut app, 1280., 0., vec![]);
    let output = frame(&mut app, 1280., 0.1, vec![]);
    for retired in [
        "Photo Desk",
        "Open images",
        "Open folder",
        "Filters…",
        "Save favorite",
        "All images",
        "Rotate",
        "Play",
    ] {
        assert!(
            find_text(&output, retired).is_none(),
            "{retired} is no longer a separate bar control"
        );
    }
    assert!(
        find_text(&output, "Fit").is_none() && find_text(&output, "Fill").is_none(),
        "Fit and Fill are in the zoom menu, not words in the bar"
    );
    let menus = ["File", "Edit", "View", "Photos", "Help"].map(|name| find_text(&output, name).unwrap_or_else(|| panic!("{name} menu")));
    let filter = find_texts(&output, "Filter").into_iter().find(|rect| rect.bottom() <= 44.).expect("filter button");
    let zoom = find_text_ending(&output, "%").expect("zoom number");
    for rect in menus.iter().chain([&filter, &zoom]) {
        assert!(rect.bottom() <= 44., "{rect:?} is in the single bar");
    }
    assert!(menus.windows(2).all(|pair| pair[0].right() < pair[1].left()), "in order: {menus:?}");
    assert!(menus[4].right() < filter.left());
    assert!(find_text(&output, "Tools").is_none(), "Tools is gone");
    assert!(find_texts(&output, "Filter").into_iter().any(|rect| rect.top() > 44.), "the bar's switch is named Filter");
    // The filter bar is one slim row between the toolbar and the photo.
    let presets = find_text(&output, "Presets").expect("presets in the filter bar");
    let add = find_text(&output, "Add filter").expect("add a rule");
    for rect in [presets, add] {
        assert!(rect.top() >= 44. && rect.bottom() <= app.canvas_rect.top(), "{rect:?}");
    }
    assert!(
        app.canvas_rect.top() <= 90.,
        "the photo starts right below the filter bar: {:?}",
        app.canvas_rect
    );
    // Ctrl+Shift+F hides it; the photo then starts right below the toolbar.
    press(&mut app, egui::Key::F, CTRL | Modifiers::SHIFT, 0.2);
    let output = frame(&mut app, 1280., 0.3, vec![]);
    assert!(!app.settings.preferences.show_filter_bar);
    assert!(find_text(&output, "Presets").is_none());
    assert!(app.canvas_rect.top() <= 46., "{:?}", app.canvas_rect);
    assert!(!SettingsStore::load(&app.settings.path).preferences.show_filter_bar, "remembered");
}

/// The rects filled with `fill` that hold `inside`.
fn filled_around(output: &FullOutput, fill: egui::Color32, inside: Rect) -> Vec<Rect> {
    fn visit(shape: &egui::Shape, fill: egui::Color32, inside: Rect, found: &mut Vec<Rect>) {
        match shape {
            egui::Shape::Rect(rect) if rect.fill == fill && rect.rect.contains_rect(inside) => found.push(rect.rect),
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| visit(shape, fill, inside, found)),
            _ => {}
        }
    }
    let mut found = Vec::new();
    output.shapes.iter().for_each(|shape| visit(&shape.shape, fill, inside, &mut found));
    found
}

/// The entry under the pointer in the top row's menus is lit, as in a
/// right-click menu, and only that one.
#[test]
fn the_menu_entry_under_the_pointer_is_lit() {
    WINDOW_HEIGHT.set(900.);
    let mut app = folder_view();
    frame(&mut app, 1280., 0., vec![]);
    let bar = frame(&mut app, 1280., 0.1, vec![]);
    let view = find_text(&bar, "View").unwrap();
    let open = click(&mut app, 1280., view.center(), 0.2);
    let in_menu = |output: &FullOutput, name: &str| {
        find_texts(output, name).into_iter().find(|rect| rect.top() >= 44.).unwrap_or_else(|| panic!("{name} in the View menu"))
    };
    let light = crate::theme::pal().button_hover;
    assert!(filled_around(&open, light, in_menu(&open, "Hide panels")).is_empty(), "nothing lit yet");

    frame(&mut app, 1280., 0.3, vec![Event::PointerMoved(in_menu(&open, "Hide panels").center())]);
    let lit = frame(&mut app, 1280., 0.4, vec![]);
    let around = filled_around(&lit, light, in_menu(&lit, "Hide panels"));
    assert_eq!(around.len(), 1, "one light behind the entry: {around:?}");
    assert!(around[0].width() > 230., "across the menu: {:?}", around[0]);
    for neighbour in ["Photo only", "Fullscreen with panels"] {
        assert!(!around[0].intersects(in_menu(&lit, neighbour)), "{neighbour} is not lit");
    }
    // Its shortcut stays readable on the light.
    fn colour_of(shape: &egui::Shape, text: &str, within: Rect) -> Option<egui::Color32> {
        match shape {
            egui::Shape::Text(shape) if shape.galley.text() == text && within.contains(shape.visual_bounding_rect().center()) => {
                shape.galley.job.sections.first().map(|section| section.format.color)
            }
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| colour_of(shape, text, within)),
            _ => None,
        }
    }
    let shortcut = lit.shapes.iter().find_map(|shape| colour_of(&shape.shape, "Tab", around[0]));
    assert_eq!(shortcut, Some(crate::theme::pal().text_soft));

    frame(&mut app, 1280., 0.5, vec![Event::PointerMoved(egui::pos2(1200., 850.))]);
    let away = frame(&mut app, 1280., 0.6, vec![]);
    assert!(filled_around(&away, light, in_menu(&away, "Hide panels")).is_empty(), "the light goes with the pointer");
}

/// The menus are sorted by what they act on, and hold only what has no
/// button that is always on screen: the views, the panels and the zoom are
/// switched in the top row, not in View.
#[test]
fn the_menus_hold_the_commands_and_the_pointer_moves_between_them() {
    // Tall enough for every menu to show whole (a lower window scrolls it).
    WINDOW_HEIGHT.set(900.);
    let mut app = folder_view();
    frame(&mut app, 1280., 0., vec![]);
    let bar = frame(&mut app, 1280., 0.1, vec![]);
    let [file, edit, view, photos, help] =
        ["File", "Edit", "View", "Photos", "Help"].map(|name| find_text(&bar, name).unwrap_or_else(|| panic!("{name} menu")));
    let in_menu = |output: &FullOutput, entry: &str, menu: &str| {
        let rect = find_texts(output, entry).into_iter().find(|rect| rect.top() >= 40.);
        rect.unwrap_or_else(|| panic!("{entry} is in the {menu} menu"))
    };
    // File: the app and what is open.
    let open = click(&mut app, 1280., file.center(), 0.2);
    for entry in [r"D:\Photos\2026 Iceland", "Open folder…", "Open photos…", "Export ratings and flags…", "Preferences…"] {
        in_menu(&open, entry, "File");
    }
    for elsewhere in ["Copy to folder…", SHOW_IN_FOLDER] {
        assert!(find_text(&open, elsewhere).is_none(), "{elsewhere} is in Photos, not File");
    }
    // With a menu open, moving onto the next one opens it instead.
    frame(&mut app, 1280., 0.3, vec![Event::PointerMoved(edit.center())]);
    let open = frame(&mut app, 1280., 0.35, vec![]);
    assert!(find_text(&open, "Open folder…").is_none(), "File closed");
    for entry in ["Undo the last keyword change", "Select all", "Select none"] {
        in_menu(&open, entry, "Edit");
    }
    // View: the window. Nothing in it repeats a button of the top row.
    frame(&mut app, 1280., 0.4, vec![Event::PointerMoved(view.center())]);
    let open = frame(&mut app, 1280., 0.45, vec![]);
    for entry in ["Photo only", "Hide panels", "Fullscreen with panels", "Start slideshow", "Info overlay", "Thumbnails"] {
        in_menu(&open, entry, "View");
    }
    for name in ["Compare", "Statistics", "Map"] {
        assert_eq!(find_texts(&open, name).len(), 1, "{name}: only in the switch");
    }
    for repeated in ["Folder tree", "Photo information", "Filter bar", "Zoom in", "Fit entire photo", "Rotate clockwise", "Sort by"] {
        assert!(find_text(&open, repeated).is_none(), "{repeated} has its place in the top row or a header");
    }
    // A submenu opens with the pointer on it; a tick shows what is on.
    let thumbnails = in_menu(&open, "Thumbnails", "View").center();
    frame(&mut app, 1280., 0.5, vec![Event::PointerMoved(thumbnails)]);
    frame(&mut app, 1280., 0.52, vec![]);
    let open = frame(&mut app, 1280., 0.54, vec![]);
    let badges = in_menu(&open, "GPS badges on thumbnails", "Thumbnails");
    in_menu(&open, "Keywords under thumbnails", "Thumbnails");
    assert!(!app.settings.preferences.gps_markers);
    click(&mut app, 1280., badges.center(), 0.6);
    assert!(app.settings.preferences.gps_markers, "chosen in the submenu");
    let closed = frame(&mut app, 1280., 0.7, vec![]);
    assert!(find_text(&closed, "Hide panels").is_none(), "choosing closes the menu");
    // Photos: what can be done with the photos, the same list as their
    // right-click menus.
    let open = click(&mut app, 1280., photos.center(), 0.8);
    for entry in ["Rating", "Flag", "Keywords…", "Edit location on the map…", "Position", "Copy to folder…", "Move to folder…", SHOW_IN_FOLDER] {
        in_menu(&open, entry, "Photos");
    }
    let rating = in_menu(&open, "Rating", "Photos").center();
    frame(&mut app, 1280., 0.9, vec![Event::PointerMoved(rating)]);
    frame(&mut app, 1280., 0.92, vec![]);
    let open = frame(&mut app, 1280., 0.94, vec![]);
    let three = in_menu(&open, "3 stars", "Rating");
    let photo = app.current.clone().unwrap();
    click(&mut app, 1280., three.center(), 1.0);
    assert_eq!(app.reviews.rating(&photo), 3, "rated from the menu");
    // Help: the shortcuts, and About with the licences; Esc closes it.
    let open = click(&mut app, 1280., help.center(), 1.1);
    click(&mut app, 1280., in_menu(&open, "Keyboard shortcuts", "Help").center(), 1.12);
    assert!(app.help, "the shortcut window opened");
    app.help = false;
    let open = click(&mut app, 1280., help.center(), 1.14);
    let entry = in_menu(&open, "About Photo Desk", "Help");
    click(&mut app, 1280., entry.center(), 1.18);
    let about = frame(&mut app, 1280., 1.22, vec![]);
    assert!(app.about);
    let version = format!("Version {}", env!("CARGO_PKG_VERSION"));
    for text in [version.as_str(), "Third-party licenses", "Open this folder", "Close"] {
        assert!(find_text(&about, text).is_some(), "{text} in About");
    }
    press(&mut app, egui::Key::Escape, Modifiers::NONE, 1.24);
    assert!(!app.about, "Esc closes About");
    // Preferences are in File.
    let open = click(&mut app, 1280., file.center(), 1.3);
    click(&mut app, 1280., in_menu(&open, "Preferences…", "File").center(), 1.4);
    assert!(app.dialogs.busy(), "Preferences opened");
}

#[test]
fn one_switch_chooses_what_the_folder_view_shows() {
    let mut app = folder_view();
    frame(&mut app, 1280., 0., vec![]);
    let bar = frame(&mut app, 1280., 0.1, vec![]);
    let rects: Vec<Rect> = ["Photo", "Compare", "Statistics", "Map"]
        .into_iter()
        .map(|name| find_text(&bar, name).unwrap_or_else(|| panic!("{name} is named in a wide window")))
        .collect();
    for pair in rects.windows(2) {
        assert!(pair[0].right() < pair[1].left(), "in one row: {pair:?}");
        assert!(pair[1].left() - pair[0].right() < 60., "side by side: {pair:?}");
    }
    click(&mut app, 1280., rects[2].center(), 0.2);
    assert_eq!(app.folder_view, FolderView::Statistics);
    click(&mut app, 1280., rects[3].center(), 0.4);
    assert_eq!(app.folder_view, FolderView::Map, "from one view straight to another");
    click(&mut app, 1280., rects[3].center(), 0.6);
    assert_eq!(app.folder_view, FolderView::Photo, "a second click goes back to the photo");
    click(&mut app, 1280., rects[2].center(), 0.8);
    click(&mut app, 1280., rects[0].center(), 1.0);
    assert_eq!(app.folder_view, FolderView::Photo, "Photo leaves the statistics");
    // A click on the view that is showing leaves the zoom alone.
    app.view.sizing = Sizing::Manual;
    click(&mut app, 1280., rects[0].center(), 1.2);
    assert_eq!(app.view.sizing, Sizing::Manual);
    // In the narrowest window the switch is icons, and everything still fits.
    let narrow = frame(&mut app, 960., 1.4, vec![]);
    let narrow = if find_text(&narrow, "Statistics").is_some() { frame(&mut app, 960., 1.5, vec![]) } else { narrow };
    assert!(find_text(&narrow, "Statistics").is_none(), "icons only at 960 points");
    let zoom = find_text_ending(&narrow, "%").expect("zoom number at 960 points");
    let filter = find_text(&narrow, "Filter").expect("filter button at 960 points");
    assert!(filter.right() < zoom.left() && zoom.right() <= 960., "{filter:?} {zoom:?}");
}

/// Three photos with indexed metadata, as the background index records them.
fn indexed_folder() -> PhotoApp {
    let mut app = folder_view();
    let photos = [
        ("a.jpg", "SONY ILCE-7M3", "800", "2026:11:10 09:00:00"),
        ("b.jpg", "SONY ILCE-7RM5", "3200", "2026:06:01 12:00:00"),
        ("c.jpg", "NIKON D850", "100", "2025:01:02 18:30:00"),
    ];
    app.paths = photos.iter().map(|p| PathBuf::from(p.0)).collect();
    app.visible = app.paths.clone();
    app.current = Some(app.paths[0].clone());
    for (name, camera, iso, date) in photos {
        app.metadata.insert(
            PathBuf::from(name),
            Metadata::from([
                ("camera".to_string(), camera.to_string()),
                ("iso".to_string(), iso.to_string()),
                ("captured_at".to_string(), date.to_string()),
            ]),
        );
    }
    app
}

fn rule(field: &str, op: &str, values: &[&str]) -> Rule {
    Rule::new(field, op, values.iter().map(|v| (*v).into()).collect())
}
fn names(paths: &[PathBuf]) -> Vec<String> {
    paths.iter().map(|p| p.to_string_lossy().into_owned()).collect()
}

fn type_text(app: &mut PhotoApp, text: &str, time: f64) -> FullOutput {
    frame(app, 1280., time, vec![Event::Text(text.into())])
}

/// A key press and its release, with modifiers.
fn press(app: &mut PhotoApp, key: egui::Key, modifiers: Modifiers, time: f64) -> FullOutput {
    let event = |pressed| Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers,
    };
    frame(app, 1280., time, vec![event(true), event(false)])
}

fn right_click(app: &mut PhotoApp, position: Pos2, time: f64) -> FullOutput {
    frame(app, 1280., time, vec![Event::PointerMoved(position)]);
    for (step, pressed) in [(0.01, true), (0.02, false)] {
        frame(
            app,
            1280.,
            time + step,
            vec![Event::PointerButton {
                pos: position,
                button: PointerButton::Secondary,
                pressed,
                modifiers: Modifiers::NONE,
            }],
        );
    }
    frame(app, 1280., time + 0.03, vec![])
}

/// All the shown photos selected, as Ctrl+A does.
fn select_all(app: &mut PhotoApp) {
    let shown = app.visible.clone();
    app.selection.select_all(&shown);
}

/// The next frame that shows `text`, if any appears within a few frames.
fn frame_showing(app: &mut PhotoApp, text: &str, time: f64) -> FullOutput {
    let mut output = frame(app, 1280., time, vec![]);
    for step in 1..4 {
        if find_text(&output, text).is_some() {
            break;
        }
        output = frame(app, 1280., time + step as f64 * 0.01, vec![]);
    }
    output
}

#[test]
fn the_filter_bar_filters_with_one_click_and_leaves_the_keyboard_alone() {
    let mut app = indexed_folder();
    frame(&mut app, 1280., 0., vec![]);
    let output = frame(&mut app, 1280., 0.05, vec![]);
    assert!(find_text(&output, "1 / 3").is_some(), "the toolbar counts the photos");
    assert!(find_text(&output, "3 photos").is_none(), "and nothing else does");
    app.reviews.set_rating(Path::new("a.jpg"), 4).unwrap();
    // Three stars: at least three.
    let star = app.fui.star_centers[2];
    assert!(star.y > 44. && star.y < app.canvas_rect.top(), "stars are in the filter bar");
    click(&mut app, 1280., star, 0.1);
    assert_eq!(app.filter.rules, vec![rule("rating", "ge", &["3"])]);
    assert_eq!(names(&app.visible), ["a.jpg"]);
    let output = frame(&mut app, 1280., 0.2, vec![]);
    assert!(find_text(&output, "1 / 1").is_some(), "live count in the toolbar");
    assert!(find_text(&output, "1 of 3").is_none(), "not again in the filter bar or filmstrip");
    // The bar never takes the keyboard: rating and flag keys still work.
    frame(&mut app, 1280., 0.25, vec![key(egui::Key::Num5), release(egui::Key::Num5)]);
    assert_eq!(app.reviews.rating(Path::new("a.jpg")), 5);
    frame(&mut app, 1280., 0.3, vec![key(egui::Key::P), release(egui::Key::P)]);
    assert_eq!(app.reviews.flag(Path::new("a.jpg")), "pick");
    // The comparison is a small menu beside the stars.
    let output = frame(&mut app, 1280., 0.35, vec![]);
    let comparison = find_text(&output, "≥").expect("comparison beside the stars");
    click(&mut app, 1280., comparison.center(), 0.4);
    let menu = frame_showing(&mut app, "≤   at most", 0.5);
    let at_most = find_text(&menu, "≤   at most").expect("rating comparisons");
    assert!(find_text(&menu, "Unrated").is_some());
    click(&mut app, 1280., at_most.center(), 0.6);
    assert_eq!(app.filter.rules, vec![rule("rating", "le", &["3"])]);
    assert_eq!(names(&app.visible), ["b.jpg", "c.jpg"]);
    // Clicking the star that is set removes the rule again.
    let star = app.fui.star_centers[2];
    click(&mut app, 1280., star, 0.7);
    assert!(app.filter.rules.is_empty());
    // Flags: picked, unflagged, rejected.
    let picked = app.fui.flag_centers[0];
    click(&mut app, 1280., picked, 0.8);
    assert_eq!(app.filter.rules, vec![rule("flag", "is", &["pick"])]);
    assert_eq!(names(&app.visible), ["a.jpg"]);
    let unflagged = app.fui.flag_centers[1];
    click(&mut app, 1280., unflagged, 0.9);
    assert_eq!(app.filter.rules, vec![rule("flag", "is", &["pick", "none"])]);
    assert_eq!(app.visible.len(), 3);
    click(&mut app, 1280., unflagged, 1.0);
    assert_eq!(app.filter.rules, vec![rule("flag", "is", &["pick"])]);
    // Ctrl+L switches the filter off and on; the rules stay.
    press(&mut app, egui::Key::L, CTRL, 1.1);
    assert!(!app.filter.enabled && app.filter.has_rules());
    assert_eq!(app.visible.len(), 3);
    press(&mut app, egui::Key::L, CTRL, 1.2);
    assert!(app.filter.enabled);
    assert_eq!(names(&app.visible), ["a.jpg"]);
    let output = frame(&mut app, 1280., 1.3, vec![]);
    let clear = find_text(&output, "Clear").expect("clear the filter");
    click(&mut app, 1280., clear.center(), 1.4);
    assert!(app.filter.rules.is_empty());
    assert_eq!(app.visible.len(), 3);
}

#[test]
fn rule_chips_show_field_comparison_and_value_and_change_in_place() {
    let mut app = indexed_folder();
    app.set_filter(PhotoFilter::with(vec![rule("camera", "contains", &["son"])]));
    assert_eq!(app.visible.len(), 2);
    frame(&mut app, 1280., 0., vec![]);
    let output = frame(&mut app, 1280., 0.05, vec![]);
    for part in ["Camera", "contains", "“son”", "1 / 2"] {
        assert!(find_text(&output, part).is_some(), "{part}");
    }
    // The comparison opens the list of comparisons for that field.
    let comparison = find_text(&output, "contains").unwrap();
    click(&mut app, 1280., comparison.center(), 0.1);
    let menu = frame_showing(&mut app, "doesn't contain", 0.2);
    let choice = find_text(&menu, "doesn't contain").expect("text comparisons");
    assert!(find_text(&menu, "is not").is_some() && find_text(&menu, "is empty").is_some());
    click(&mut app, 1280., choice.center(), 0.3);
    assert_eq!(app.filter.rules, vec![rule("camera", "not_contains", &["son"])]);
    assert_eq!(names(&app.visible), ["c.jpg"]);
    // Field or value opens the editor below the chip; Esc closes it.
    let output = frame(&mut app, 1280., 0.4, vec![]);
    let value = find_text(&output, "“son”").unwrap();
    click(&mut app, 1280., value.center(), 0.5);
    assert_eq!(app.fui.editing, Some(0));
    frame(&mut app, 1280., 0.6, vec![]);
    let editor = app.fui.editor_rect.expect("the editor is open");
    assert!(editor.top() >= value.bottom() && editor.left() < value.right(), "{editor:?} below {value:?}");
    press(&mut app, egui::Key::Escape, Modifiers::NONE, 0.7);
    assert_eq!(app.fui.editing, None);
    assert_eq!(app.filter.rules.len(), 1, "Esc only closes the editor");
    // Right-click pauses a rule without removing it.
    let menu = right_click(&mut app, value.center(), 0.8);
    let menu = if find_text(&menu, "Pause this rule").is_some() { menu } else { frame(&mut app, 1280., 0.9, vec![]) };
    let pause = find_text(&menu, "Pause this rule").expect("chip menu");
    click(&mut app, 1280., pause.center(), 1.0);
    assert!(app.filter.rules[0].paused);
    assert_eq!(app.visible.len(), 3, "a paused rule is not applied");
    // The × inside the chip removes the rule.
    let output = frame(&mut app, 1280., 1.1, vec![]);
    let value = find_text(&output, "“son”").unwrap();
    click(&mut app, 1280., egui::pos2(value.right() + 13., value.center().y), 1.2);
    assert!(app.filter.rules.is_empty());
}

#[test]
fn number_rules_are_edited_with_boxes_and_a_slider_over_the_folders_values() {
    let mut app = indexed_folder();
    app.set_filter_live(PhotoFilter::with(vec![rule("iso", "ge", &[""])]));
    app.start_editing(0);
    frame(&mut app, 1280., 0., vec![]);
    let output = frame(&mut app, 1280., 0.05, vec![]);
    let hint = find_text(&output, "800").expect("number box with an example");
    click(&mut app, 1280., hint.center(), 0.1);
    type_text(&mut app, "800", 0.2);
    assert_eq!(app.filter.rules[0].values, ["800"]);
    assert_eq!(names(&app.visible), ["a.jpg", "b.jpg"], "ISO ≥ 800");
    // The slider's ends are the lowest and highest ISO in the folder.
    let output = frame(&mut app, 1280., 0.3, vec![]);
    assert!(find_text(&output, "100").is_some() && find_text(&output, "3200").is_some());
    let slider = app.fui.slider_rect.expect("range slider");
    click(&mut app, 1280., egui::pos2(slider.right(), slider.top() + 20.), 0.4);
    assert_eq!(app.filter.rules[0].values, ["3200"], "the handle snaps to a value that exists");
    assert_eq!(names(&app.visible), ["b.jpg"]);
    // "between" has two handles; one at the end of the scale leaves that side open.
    app.set_rule_op(0, "between");
    frame(&mut app, 1280., 0.5, vec![]);
    frame(&mut app, 1280., 0.55, vec![]);
    let slider = app.fui.slider_rect.unwrap();
    click(&mut app, 1280., egui::pos2(slider.left(), slider.top() + 20.), 0.6);
    assert_eq!(app.filter.rules[0].values, ["100", "3200"]);
    assert_eq!(app.visible.len(), 3);
    click(&mut app, 1280., egui::pos2(slider.center().x, slider.top() + 20.), 0.7);
    assert_eq!(app.filter.rules[0].values, ["800", ""]);
    assert_eq!(app.filter.summary(), "ISO from 800");
    assert_eq!(names(&app.visible), ["a.jpg", "b.jpg"]);
    assert_eq!(app.fui.editing, Some(0), "clicks inside the editor keep it open");
}

#[test]
fn the_calendar_offers_the_years_months_and_days_the_folder_has() {
    let mut app = indexed_folder();
    app.set_filter_live(PhotoFilter::with(vec![rule("captured_at", "between", &["", ""])]));
    app.start_editing(0);
    frame(&mut app, 1280., 0., vec![]);
    let output = frame(&mut app, 1280., 0.05, vec![]);
    assert!(find_text(&output, "2025 · 1").is_some());
    assert!(find_text(&output, "Nov").is_none(), "months appear once a year is chosen");
    let year = find_text(&output, "2026 · 2").expect("years with their photo counts");
    click(&mut app, 1280., year.center(), 0.1);
    assert_eq!(app.filter.rules[0], rule("captured_at", "between", &["2026-01-01", "2026-12-31"]));
    assert_eq!(names(&app.visible), ["a.jpg", "b.jpg"]);
    let output = frame(&mut app, 1280., 0.2, vec![]);
    let month = find_text(&output, "Nov").expect("months of the chosen year");
    click(&mut app, 1280., month.center(), 0.3);
    assert_eq!(app.filter.rules[0].values, ["2026-11-01", "2026-11-30"]);
    assert_eq!(names(&app.visible), ["a.jpg"]);
    let output = frame(&mut app, 1280., 0.4, vec![]);
    assert!(find_text(&output, "Mo").is_some() && find_text(&output, "Su").is_some(), "weekdays");
    let day = find_text(&output, "10").expect("days of the chosen month");
    click(&mut app, 1280., day.center(), 0.5);
    assert_eq!(app.filter.rules[0], rule("captured_at", "on", &["2026-11-10"]));
    assert_eq!(app.filter.summary(), "Capture date on 2026-11-10");
    // Quick choices stay available beside the calendar.
    let output = frame(&mut app, 1280., 0.6, vec![]);
    let last_year = find_text(&output, "Last year").expect("date presets");
    click(&mut app, 1280., last_year.center(), 0.7);
    assert_eq!(app.filter.rules[0].op, "between");
}

#[test]
fn the_search_opens_in_the_photo_view_adds_rules_and_walks_over_them() {
    let mut app = indexed_folder();
    app.focused = true;
    frame(&mut app, 1280., 0., vec![]);
    press(&mut app, egui::Key::F, CTRL, 0.05);
    assert!(app.fui.palette_open, "Ctrl+F opens the search");
    assert!(app.focused, "without leaving the photo");
    frame(&mut app, 1280., 0.1, vec![]);
    type_text(&mut app, "son", 0.15);
    let output = frame_showing(&mut app, "Camera contains “son”", 0.2);
    assert!(find_text(&output, "Camera contains “son”").is_some(), "what Enter adds");
    assert!(find_text(&output, "Camera is “SONY ILCE-7M3”").is_some(), "counted values");
    assert!(find_text(&output, "Camera is “NIKON D850”").is_none());
    press(&mut app, egui::Key::Enter, Modifiers::NONE, 0.3);
    assert_eq!(app.filter.rules, vec![rule("camera", "contains", &["son"])]);
    assert_eq!(app.visible.len(), 2);
    assert!(app.fui.palette_open && app.fui.query.is_empty(), "ready for the next rule");
    // A comparison can be typed.
    frame(&mut app, 1280., 0.35, vec![]);
    type_text(&mut app, "iso<=800", 0.4);
    let output = frame_showing(&mut app, "ISO ≤ 800", 0.45);
    assert!(find_text(&output, "ISO ≤ 800").is_some());
    press(&mut app, egui::Key::Enter, Modifiers::NONE, 0.5);
    assert_eq!(app.filter.rules.len(), 2);
    assert_eq!(names(&app.visible), ["a.jpg"]);
    // Left walks over the rules, so the first can go without the second.
    frame(&mut app, 1280., 0.55, vec![]);
    press(&mut app, egui::Key::ArrowLeft, Modifiers::NONE, 0.6);
    assert_eq!(app.fui.token, Some(1));
    press(&mut app, egui::Key::ArrowLeft, Modifiers::NONE, 0.65);
    assert_eq!(app.fui.token, Some(0));
    press(&mut app, egui::Key::Delete, Modifiers::NONE, 0.7);
    assert_eq!(app.filter.rules, vec![rule("iso", "le", &["800"])]);
    assert_eq!(app.fui.token, Some(0));
    // Space pauses the selected rule; Right returns to the text.
    press(&mut app, egui::Key::Space, Modifiers::NONE, 0.75);
    assert!(app.filter.rules[0].paused);
    assert_eq!(app.visible.len(), 3);
    press(&mut app, egui::Key::Space, Modifiers::NONE, 0.8);
    assert!(!app.filter.rules[0].paused);
    press(&mut app, egui::Key::ArrowRight, Modifiers::NONE, 0.85);
    assert_eq!(app.fui.token, None);
    // Alt+Enter adds the opposite.
    frame(&mut app, 1280., 0.9, vec![]);
    type_text(&mut app, "nikon", 0.95);
    frame_showing(&mut app, "Camera contains “nikon”", 1.0);
    press(&mut app, egui::Key::Enter, Modifiers::ALT, 1.1);
    assert_eq!(app.filter.rules[1], rule("camera", "not_contains", &["nikon"]));
    // Backspace in the empty box removes the last rule.
    frame(&mut app, 1280., 1.15, vec![]);
    press(&mut app, egui::Key::Backspace, Modifiers::NONE, 1.2);
    assert_eq!(app.filter.rules.len(), 1);
    press(&mut app, egui::Key::Escape, Modifiers::NONE, 1.3);
    assert!(!app.fui.palette_open && app.focused);
    assert_eq!(app.filter.summary(), "ISO ≤ 800");
    // Its shortcut also closes it.
    press(&mut app, egui::Key::F, CTRL, 1.4);
    assert!(app.fui.palette_open);
    frame(&mut app, 1280., 1.45, vec![]);
    press(&mut app, egui::Key::F, CTRL, 1.5);
    assert!(!app.fui.palette_open);
    // The position counter says that a filter is on.
    app.settings.preferences.show_ribbon = true;
    frame(&mut app, 1280., 1.6, vec![]);
    let output = frame(&mut app, 1280., 1.7, vec![]);
    assert!(find_text(&output, "1 / 2").is_some(), "a.jpg and c.jpg have ISO ≤ 800");
}

#[test]
fn the_search_lists_a_fields_values_and_finds_presets_by_name() {
    let mut app = indexed_folder();
    frame(&mut app, 1280., 0., vec![]);
    let output = frame(&mut app, 1280., 0.05, vec![]);
    let add = find_text(&output, "Add filter").expect("add in the filter bar");
    click(&mut app, 1280., add.center(), 0.1);
    assert!(app.fui.palette_open, "the bar's Add opens the search");
    // With nothing typed: presets, then the common fields.
    let output = frame_showing(&mut app, "Camera …", 0.2);
    for offered in ["Picks", "3 stars and up", "Rating …", "Flag …", "Camera …", "Capture date …"] {
        assert!(find_text(&output, offered).is_some(), "{offered}");
    }
    type_text(&mut app, "cam", 0.3);
    let output = frame_showing(&mut app, "Camera …", 0.35);
    let camera = find_text(&output, "Camera …").expect("field suggestion");
    click(&mut app, 1280., camera.center(), 0.4);
    assert_eq!(app.fui.scope.as_deref(), Some("camera"));
    assert!(app.filter.rules.is_empty(), "no empty rule is added");
    let output = frame_showing(&mut app, "NIKON D850", 0.5);
    let nikon = find_text(&output, "NIKON D850").expect("the camera's values, ready to click");
    click(&mut app, 1280., nikon.center(), 0.6);
    assert_eq!(app.filter.summary(), "Camera is “NIKON D850”");
    assert_eq!(names(&app.visible), ["c.jpg"]);
    assert!(app.fui.scope.is_none() && app.fui.palette_open);
    // A number field opens its rule right in the search.
    frame(&mut app, 1280., 0.7, vec![]);
    type_text(&mut app, "iso", 0.75);
    let output = frame_showing(&mut app, "ISO …", 0.8);
    let iso = find_text(&output, "ISO …").expect("number field");
    click(&mut app, 1280., iso.center(), 0.85);
    assert_eq!(app.fui.editing, Some(1));
    assert_eq!(app.filter.rules[1].field, "iso");
    press(&mut app, egui::Key::Escape, Modifiers::NONE, 0.9);
    assert_eq!(app.fui.editing, None);
    assert!(app.fui.palette_open, "Esc leaves the rule first");
    press(&mut app, egui::Key::Escape, Modifiers::NONE, 0.95);
    press(&mut app, egui::Key::Escape, Modifiers::NONE, 1.0);
    assert!(!app.fui.palette_open);
    assert_eq!(app.filter.rules.len(), 1, "the unfinished ISO rule is dropped");
    // A preset is found by its name and replaces the filter.
    app.open_palette();
    frame(&mut app, 1280., 1.1, vec![]);
    frame(&mut app, 1280., 1.15, vec![]);
    type_text(&mut app, "3 stars", 1.2);
    let output = frame_showing(&mut app, "3 stars and up", 1.25);
    assert!(find_text(&output, "3 stars and up").is_some());
    press(&mut app, egui::Key::Enter, Modifiers::NONE, 1.3);
    assert!(!app.fui.palette_open);
    assert_eq!(app.filter.rules, vec![rule("rating", "ge", &["3"])]);
    assert_eq!(app.fui.active_preset.as_deref(), Some("builtin:three_stars"));
}

#[test]
fn presets_are_applied_saved_updated_renamed_and_removed_in_their_menu() {
    let mut app = indexed_folder();
    frame(&mut app, 1280., 0., vec![]);
    let output = frame(&mut app, 1280., 0.05, vec![]);
    let presets = find_text(&output, "Presets").expect("presets button");
    click(&mut app, 1280., presets.center(), 0.1);
    assert!(app.fui.presets_open);
    let menu = frame_showing(&mut app, "Picks", 0.2);
    for name in ["Picks", "Unrated", "Rejected", "3 stars and up", "Import presets…", "Export presets…"] {
        assert!(find_text(&menu, name).is_some(), "{name}");
    }
    assert!(find_text(&menu, "Restore default presets").is_none(), "nothing to restore yet");
    let picks = find_text(&menu, "Picks").unwrap();
    click(&mut app, 1280., picks.center(), 0.3);
    assert_eq!(app.filter.rules, vec![rule("flag", "is", &["pick"])]);
    assert!(!app.fui.presets_open, "applying closes the menu");
    // Changing the filter marks the preset; the menu offers to update it.
    app.add_rule(rule("rating", "ge", &["3"]));
    let output = frame(&mut app, 1280., 0.4, vec![]);
    let changed = find_text(&output, "Picks •").expect("the button names the changed preset");
    click(&mut app, 1280., changed.center(), 0.5);
    let menu = frame_showing(&mut app, "Update “Picks”", 0.6);
    assert!(find_text(&menu, "Revert to “Picks”").is_some());
    let update = find_text(&menu, "Update “Picks”").expect("update in place");
    click(&mut app, 1280., update.center(), 0.7);
    let stored = app.settings.presets.entries();
    assert_eq!(stored[0].name, "Picks");
    assert_eq!(stored[0].criteria.summary(), "Picked · ★ ≥ 3");
    assert!(!app.current_preset().unwrap().1, "no longer modified");
    // Save under a new name, right in the menu.
    let menu = frame(&mut app, 1280., 0.8, vec![]);
    let save = find_text(&menu, "Save current filter as preset…").expect("save in the menu");
    click(&mut app, 1280., save.center(), 0.9);
    frame(&mut app, 1280., 1.0, vec![]);
    type_text(&mut app, "Keepers", 1.1);
    press(&mut app, egui::Key::Enter, Modifiers::NONE, 1.2);
    assert_eq!(app.fui.active_preset.as_deref(), Some("user:Keepers"));
    assert!(app.fui.presets_open && app.fui.naming.is_none());
    // Rename: the pencil turns the row into a name box.
    let menu = frame(&mut app, 1280., 1.3, vec![]);
    let panel = app.fui.presets_rect.unwrap();
    // The bar's button now carries the name too; the row is the one in the menu.
    let row = find_texts(&menu, "Keepers")
        .into_iter()
        .find(|rect| panel.contains(rect.center()))
        .expect("the new preset is listed");
    let edge = panel.right();
    click(&mut app, 1280., egui::pos2(edge - 51., row.center().y), 1.4);
    assert_eq!(app.fui.renaming, Some(("user:Keepers".into(), "Keepers".into())));
    app.fui.renaming.as_mut().unwrap().1 = "Best of".into();
    let menu = frame(&mut app, 1280., 1.5, vec![]);
    let confirm = find_text(&menu, "Rename").expect("confirm the new name");
    click(&mut app, 1280., confirm.center(), 1.6);
    assert!(app.settings.presets.entry("user:Best of").is_some());
    assert_eq!(app.fui.active_preset.as_deref(), Some("user:Best of"));
    // Removing a built-in preset hides it; the defaults can be restored.
    let menu = frame(&mut app, 1280., 1.7, vec![]);
    let rejected = find_text(&menu, "Rejected").unwrap();
    click(&mut app, 1280., egui::pos2(edge - 21., rejected.center().y), 1.8);
    assert_eq!(app.settings.presets.hidden, ["rejected"]);
    let menu = frame(&mut app, 1280., 1.9, vec![]);
    assert!(find_text(&menu, "Rejected").is_none());
    assert_eq!(SettingsStore::load(&app.settings.path).presets, app.settings.presets, "saved at once");
    let restore = find_text(&menu, "Restore default presets").expect("restore");
    click(&mut app, 1280., restore.center(), 2.0);
    let names: Vec<String> = app.settings.presets.entries().into_iter().map(|e| e.name).collect();
    assert_eq!(names, ["Picks", "Unrated", "Rejected", "3 stars and up", "Best of"]);
    assert_eq!(app.settings.presets.entries()[0].criteria.summary(), "Picked", "the original Picks is back");
    press(&mut app, egui::Key::Escape, Modifiers::NONE, 2.1);
    assert!(!app.fui.presets_open);
}

#[test]
fn a_photo_rated_out_of_the_filter_stays_until_the_selection_moves_on() {
    let mut app = indexed_folder();
    app.set_filter(PhotoFilter::with(vec![rule("flag", "is", &["none"])]));
    assert_eq!(app.visible.len(), 3);
    frame(&mut app, 1280., 0., vec![]);
    // Rejecting the current photo does not make it vanish under the cursor.
    frame(&mut app, 1280., 0.1, vec![key(egui::Key::X), release(egui::Key::X)]);
    assert_eq!(app.reviews.flag(Path::new("a.jpg")), "reject");
    assert_eq!(app.current, Some(PathBuf::from("a.jpg")));
    assert_eq!(app.visible.len(), 3, "it stays in view");
    assert_eq!(app.fui.held, Some(PathBuf::from("a.jpg")));
    // A slip of the finger can be undone: it then simply matches again.
    frame(&mut app, 1280., 0.2, vec![key(egui::Key::U), release(egui::Key::U)]);
    assert_eq!(app.fui.held, None);
    frame(&mut app, 1280., 0.3, vec![key(egui::Key::X), release(egui::Key::X)]);
    // Moving on goes to its neighbour, and only then does it leave the list.
    frame(&mut app, 1280., 0.4, vec![key(egui::Key::ArrowRight), release(egui::Key::ArrowRight)]);
    assert_eq!(app.current, Some(PathBuf::from("b.jpg")));
    assert_eq!(names(&app.visible), ["b.jpg", "c.jpg"]);
    assert_eq!(app.fui.held, None);
    // "Reject and next" does both at once.
    frame(
        &mut app,
        1280.,
        0.5,
        vec![Event::Key {
            key: egui::Key::X,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::SHIFT,
        }],
    );
    assert_eq!(app.current, Some(PathBuf::from("c.jpg")));
    assert_eq!(names(&app.visible), ["c.jpg"]);
}

#[test]
fn a_filter_that_hides_the_current_photo_selects_its_neighbour_not_the_first() {
    let mut app = indexed_folder();
    app.select(PathBuf::from("b.jpg"));
    app.set_filter(PhotoFilter::with(vec![rule("iso", "le", &["800"])]));
    assert_eq!(names(&app.visible), ["a.jpg", "c.jpg"]);
    assert_eq!(app.current, Some(PathBuf::from("c.jpg")), "the photo after b.jpg");
    app.set_filter(PhotoFilter::with(vec![rule("camera", "contains", &["sony"])]));
    assert_eq!(app.current, Some(PathBuf::from("b.jpg")), "at the end of the folder: the one before");
}

#[test]
fn an_empty_result_offers_the_ways_out() {
    let mut app = indexed_folder();
    app.set_filter(PhotoFilter::with(vec![
        rule("camera", "contains", &["son"]),
        rule("iso", "le", &["100"]),
    ]));
    assert!(app.visible.is_empty());
    assert_eq!(app.fui.hints, vec![(0, 1), (1, 2)], "what each rule alone holds back");
    frame(&mut app, 1280., 0., vec![]);
    let output = frame(&mut app, 1280., 0.05, vec![]);
    assert!(find_text(&output, "No photos match this filter").is_some());
    assert!(find_text(&output, "0 of 3").is_some());
    assert!(find_text(&output, TURN_FILTER_OFF).is_some());
    assert!(find_text(&output, "Pause “Camera contains “son”” · 1 photo").is_some());
    let pause = find_text(&output, "Pause “ISO ≤ 100” · 2 photos").expect("the rule that holds most back");
    click(&mut app, 1280., pause.center(), 0.1);
    assert!(app.filter.rules[1].paused);
    assert_eq!(names(&app.visible), ["a.jpg", "b.jpg"]);
    assert!(app.fui.hints.is_empty());
    // The same screen, switched off as a whole.
    app.edit_filter(|filter| filter.rules[1].paused = false);
    frame(&mut app, 1280., 0.2, vec![]);
    let output = frame(&mut app, 1280., 0.25, vec![]);
    let off = find_text(&output, TURN_FILTER_OFF).unwrap();
    click(&mut app, 1280., off.center(), 0.3);
    assert!(!app.filter.enabled && app.filter.has_rules());
    assert_eq!(app.visible.len(), 3);
}

#[test]
fn photo_information_values_become_filters_without_leaving_the_photo() {
    let mut app = indexed_folder();
    app.focused = true;
    app.filter_by_metadata("camera", "SONY ILCE-7M3", "is");
    assert!(app.focused, "the photo view stays");
    assert_eq!(names(&app.visible), ["a.jpg"]);
    assert_eq!(app.message, "Camera is “SONY ILCE-7M3” · 1 of 3");
    app.filter_by_metadata("camera", "NIKON D850", "is");
    assert_eq!(app.filter.rules.len(), 1, "values join the same rule");
    assert_eq!(app.visible.len(), 2);
    app.clear_filter();
    app.filter_by_metadata("captured_at", "2026:11:10 09:00:00", "before");
    assert_eq!(app.filter.summary(), "Capture date before 2026-11-10");
    assert_eq!(app.visible.len(), 2);
}

#[test]
fn settings_and_presets_travel_to_another_computer_as_a_file() {
    let mut home = indexed_folder();
    home.settings.preferences.slideshow_seconds = 11;
    home.settings.preferences.shortcuts.insert("pick".into(), vec!["K".into()]);
    home.settings
        .change_presets(|p| p.save_new("Sony", &PhotoFilter::with(vec![rule("camera", "contains", &["sony"])])))
        .unwrap();
    home.settings.change_presets(|p| Ok(p.remove("builtin:unrated"))).unwrap();
    let file = serde_json::to_vec(&home.settings.export_value()).unwrap();

    let mut laptop = indexed_folder();
    laptop
        .settings
        .change_presets(|p| p.save_new("sony", &PhotoFilter::with(vec![rule("camera", "is", &["SONY ILCE-7M3"])])))
        .unwrap();
    laptop.import_bytes(&file, true);
    assert_eq!(laptop.settings.preferences.slideshow_seconds, 11);
    assert_eq!(laptop.keymap.find(egui::Key::K, None, Modifiers::NONE), Some(Command::Pick), "shortcuts apply at once");
    assert_eq!(laptop.settings.presets.hidden, ["unrated"]);
    // A preset with the same name but other rules: the user decides.
    let plan = laptop.fui.import.clone().expect("a name clash is asked about");
    assert_eq!(plan.conflicts.len(), 1);
    frame(&mut laptop, 1280., 0., vec![]);
    let output = frame(&mut laptop, 1280., 0.05, vec![]);
    assert!(find_text(&output, "1 preset has a name that already exists:").is_some());
    let keep = find_text(&output, "Keep both").expect("keep both");
    assert!(find_text(&output, "Replace").is_some());
    click(&mut laptop, 1280., keep.center(), 0.1);
    assert!(laptop.fui.import.is_none());
    let names: Vec<String> = laptop.settings.presets.entries().into_iter().map(|e| e.name).collect();
    assert_eq!(names, ["Picks", "Rejected", "3 stars and up", "sony", "Sony (2)"]);
    // A presets file alone leaves the preferences as they are.
    let mut other = indexed_folder();
    other.import_bytes(&serde_json::to_vec(&home.settings.presets.export_value()).unwrap(), false);
    assert_eq!(other.settings.preferences.slideshow_seconds, 4);
    assert!(other.settings.presets.entry("user:Sony").is_some());
    assert_eq!(other.message, "1 preset imported");
    other.import_bytes(b"not json", false);
    assert_eq!(other.message, "That file has no Photo Desk presets");
}

#[test]
fn f_shows_the_photo_and_f11_keeps_the_layout() {
    let mut app = folder_view();
    frame(&mut app, 1280., 0., vec![]);
    // A Mac keeps F11 for itself.
    let (whole_window, held) = if cfg!(target_os = "macos") { (egui::Key::F, CTRL | Modifiers::CTRL) } else { (egui::Key::F11, Modifiers::NONE) };
    press(&mut app, whole_window, held, 0.05);
    assert!(app.window_fullscreen && !app.fullscreen);
    let output = frame(&mut app, 1280., 0.1, vec![]);
    assert!(find_text(&output, "Filter").is_some(), "F11 keeps the folder layout");
    frame(&mut app, 1280., 0.15, vec![key(egui::Key::F)]);
    assert!(app.fullscreen && app.window_fullscreen);
    let output = frame(&mut app, 1280., 0.2, vec![]);
    assert!(find_text(&output, "Filter").is_none(), "F shows only the photo");
    frame(&mut app, 1280., 0.25, vec![key(egui::Key::Escape), release(egui::Key::Escape)]);
    assert!(!app.fullscreen && app.window_fullscreen, "Esc leaves the photo first");
    frame(&mut app, 1280., 0.3, vec![key(egui::Key::Escape)]);
    assert!(!app.window_fullscreen, "then the fullscreen window");
}

#[test]
fn recent_folders_are_newest_first_without_duplicates() {
    let mut settings = viewer().settings;
    for folder in [r"D:\A", r"D:\B", r"d:\a", r"D:\C"] {
        settings.remember_folder(folder);
    }
    if cfg!(windows) {
        assert_eq!(settings.recent_folders, vec![r"D:\C", r"d:\a", r"D:\B"]);
    } else {
        // Here other letters are another folder; the same one comes once.
        assert_eq!(settings.recent_folders, vec![r"D:\C", r"d:\a", r"D:\B", r"D:\A"]);
        settings.remember_folder(r"d:\a");
        settings.remember_folder(r"D:\C");
        assert_eq!(settings.recent_folders, vec![r"D:\C", r"d:\a", r"D:\B", r"D:\A"]);
    }
    assert_eq!(settings.last_folder, r"D:\C");
    for index in 0..20 {
        settings.remember_folder(&format!(r"D:\{index}"));
    }
    assert_eq!(settings.recent_folders.len(), 5, "File keeps the five newest");
    settings.save().unwrap();
    assert_eq!(
        SettingsStore::load(&settings.path).recent_folders,
        settings.recent_folders
    );
}

#[test]
fn rating_row_sits_at_the_bottom_of_the_information_panel() {
    let mut app = viewer();
    app.viewer_info = true;
    for step in 0..4 {
        frame(&mut app, 1280., step as f64 * 0.05, vec![]);
    }
    let output = frame(&mut app, 1280., 0.3, vec![]);
    let label = find_text(&output, "RATING AND FLAG").expect("rating section");
    // 800-point window, 16-point panel margin, then a 30-point star row below the label.
    let gap = 800. - 16. - (label.bottom() + 4. + 30.);
    assert!(gap.abs() < 10., "rating row should end at the panel bottom, {gap} points off");
    assert!(app.rating_block_height < 80., "{}", app.rating_block_height);
}

/// Square hover backgrounds (Done, Pause, Remove, toolbar icons) must not
/// tessellate into sliver triangles: one shows as a bright 1-pixel line from
/// the circle's top to its right edge at some positions and display scales.
#[test]
fn round_hover_background_has_no_sliver_triangles() {
    use eframe::epaint::{Mesh, TessellationOptions, Tessellator};
    let has_sliver = |mesh: &Mesh| {
        mesh.indices.chunks(3).any(|t| {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| mesh.vertices[i as usize].pos);
            let area = ((b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)).abs() / 2.;
            let longest = (b - a).length().max((c - b).length()).max((a - c).length());
            longest > 3. && area < 0.02 * longest
        })
    };
    for ppp in [1.0_f32, 1.25, 1.5, 1.75] {
        let mut tessellator = Tessellator::new(ppp, TessellationOptions::default(), [1, 1], vec![]);
        for step in 0..4000 {
            // Positions as egui lays them out: snapped to physical pixels.
            let x = 900. + step as f32 * 0.53;
            let y = 280. + (step % 40) as f32 * 0.37;
            let min = egui::pos2((x * ppp).round() / ppp, (y * ppp).round() / ppp);
            for size in [egui::vec2(28., 28.), egui::vec2(60., 28.)] {
                let mut mesh = Mesh::default();
                tessellator.tessellate_shape(round_shape(Rect::from_min_size(min, size), Color32::WHITE), &mut mesh);
                assert!(!has_sliver(&mesh), "sliver for {size:?} at {min:?}, scale {ppp}");
            }
        }
    }
}

fn compared(app: &PhotoApp) -> Option<(String, String)> {
    let compare = app.compare.as_ref()?;
    Some((
        app.current.as_ref()?.to_string_lossy().into_owned(),
        compare.candidate.to_string_lossy().into_owned(),
    ))
}

/// Lightroom's Compare: C opens it with the photo after the selection as the
/// candidate; ←/→ step the candidate past the select, ↓ swaps, ↑ makes the
/// candidate the select, and Esc leaves.
#[test]
fn compare_steps_swaps_and_promotes_like_lightroom() {
    let mut app = indexed_folder();
    frame(&mut app, 1280., 0., vec![]);
    press(&mut app, egui::Key::C, Modifiers::NONE, 0.1);
    let shown = frame(&mut app, 1280., 0.15, vec![]);
    assert_eq!(compared(&app), Some(("a.jpg".into(), "b.jpg".into())));
    assert!(find_text(&shown, "Select").is_some() && find_text(&shown, "Candidate").is_some());
    let pane = app.compare.as_ref().unwrap().photo_rects;
    assert!(pane[0].right() < pane[1].left(), "select on the left, candidate on the right");

    press(&mut app, egui::Key::ArrowRight, Modifiers::NONE, 0.2);
    assert_eq!(compared(&app), Some(("a.jpg".into(), "c.jpg".into())));
    press(&mut app, egui::Key::ArrowRight, Modifiers::NONE, 0.3);
    assert_eq!(compared(&app), Some(("a.jpg".into(), "c.jpg".into())), "stays at the end");
    press(&mut app, egui::Key::ArrowLeft, Modifiers::NONE, 0.4);
    press(&mut app, egui::Key::ArrowLeft, Modifiers::NONE, 0.5);
    assert_eq!(compared(&app), Some(("a.jpg".into(), "b.jpg".into())), "never lands on the select");

    press(&mut app, egui::Key::ArrowDown, Modifiers::NONE, 0.6);
    assert_eq!(compared(&app), Some(("b.jpg".into(), "a.jpg".into())));
    // Make select passes over the old select: the candidate after a.jpg is
    // c.jpg, not b.jpg again (which would only undo the swap).
    press(&mut app, egui::Key::ArrowUp, Modifiers::NONE, 0.7);
    assert_eq!(compared(&app), Some(("a.jpg".into(), "c.jpg".into())));
    // At the end of the folder the candidate is the photo before it.
    press(&mut app, egui::Key::ArrowUp, Modifiers::NONE, 0.75);
    assert_eq!(compared(&app), Some(("c.jpg".into(), "b.jpg".into())));

    press(&mut app, egui::Key::Escape, Modifiers::NONE, 0.8);
    assert!(!app.comparing());
    assert_eq!(app.current, Some(PathBuf::from("c.jpg")));
}

/// Ratings and flags go to the active side; clicking a side makes it active,
/// and E opens the active side's photo in the photo view.
#[test]
fn compare_rates_the_active_side_and_opens_it_in_the_photo_view() {
    let mut app = indexed_folder();
    frame(&mut app, 1280., 0., vec![]);
    press(&mut app, egui::Key::C, Modifiers::NONE, 0.1);
    frame(&mut app, 1280., 0.15, vec![]);
    press(&mut app, egui::Key::Num2, Modifiers::NONE, 0.2);
    assert_eq!(app.reviews.rating(Path::new("a.jpg")), 2);

    let candidate = app.compare.as_ref().unwrap().photo_rects[1].center();
    click(&mut app, 1280., candidate, 0.3);
    assert_eq!(app.compare_active(), compare::Side::Candidate);
    press(&mut app, egui::Key::Num4, Modifiers::NONE, 0.4);
    press(&mut app, egui::Key::P, Modifiers::NONE, 0.5);
    assert_eq!(app.reviews.rating(Path::new("b.jpg")), 4);
    assert_eq!(app.reviews.flag(Path::new("b.jpg")), "pick");
    assert_eq!(app.reviews.rating(Path::new("a.jpg")), 2, "the select keeps its rating");

    press(&mut app, egui::Key::E, Modifiers::NONE, 0.6);
    assert!(!app.comparing() && app.focused);
    assert_eq!(app.current, Some(PathBuf::from("b.jpg")));
}

/// Zoom is linked by default: zooming one side zooms the other to the same
/// scale; with the link off, each side keeps its own.
#[test]
fn compare_links_zoom_unless_the_link_is_off() {
    let mut app = indexed_folder();
    frame(&mut app, 1280., 0., vec![]);
    press(&mut app, egui::Key::C, Modifiers::NONE, 0.1);
    // Both sides need a photo before the link applies.
    let photo = app.image.clone().unwrap();
    app.display_candidate_for_test(photo);
    frame(&mut app, 1280., 0.15, vec![]);
    press(&mut app, egui::Key::Num1, CTRL, 0.2);
    frame(&mut app, 1280., 0.25, vec![]);
    let zoom = |app: &PhotoApp| (app.view.zoom, app.compare.as_ref().unwrap().view.zoom);
    let (select, candidate) = zoom(&app);
    assert_eq!(select, candidate);
    assert_eq!(app.compare.as_ref().unwrap().view.sizing, Sizing::Manual);

    app.toggle_compare_link();
    press(&mut app, egui::Key::Num0, CTRL, 0.3);
    frame(&mut app, 1280., 0.35, vec![]);
    let (select, candidate) = zoom(&app);
    assert_ne!(select, candidate, "unlinked, Fit changes only the active side");
}

#[test]
fn compare_needs_two_photos() {
    let mut app = folder_view();
    frame(&mut app, 1280., 0., vec![]);
    press(&mut app, egui::Key::C, Modifiers::NONE, 0.1);
    assert!(!app.comparing());
}

fn located_folder() -> PhotoApp {
    let mut app = indexed_folder();
    for (name, lat, lon) in [("a.jpg", "64.146600° N", "21.942600° W"), ("b.jpg", "64.150000° N", "21.940000° W")] {
        let data = app.metadata.get_mut(Path::new(name)).unwrap();
        data.insert("latitude".into(), lat.into());
        data.insert("longitude".into(), lon.into());
    }
    app
}

/// Statistics shows charts of the folder; clicking a bar filters to its photos.
#[test]
fn statistics_charts_filter_with_a_click() {
    let mut app = indexed_folder();
    app.settings.preferences.charts = Some(vec![crate::charts::ChartSpec::new(crate::charts::ChartKind::Bars, "camera")]);
    frame(&mut app, 1280., 0., vec![]);
    press(&mut app, egui::Key::S, CTRL | Modifiers::SHIFT, 0.1);
    let shown = frame(&mut app, 1280., 0.2, vec![]);
    assert_eq!(app.folder_view, FolderView::Statistics);
    let nikon = find_text(&shown, "NIKON D850").expect("a bar per camera");
    // The bar's row spans the card; click beside its label.
    click(&mut app, 1280., nikon.center() + egui::vec2(120., 0.), 0.3);
    assert_eq!(names(&app.visible), ["c.jpg"]);
    assert!(app.filter.rules.iter().any(|r| r.field == "camera" && r.values == ["NIKON D850"]));
    press(&mut app, egui::Key::Escape, Modifiers::NONE, 0.5);
    assert_eq!(app.folder_view, FolderView::Photo);
}

fn chart_editor_width(app: &PhotoApp) -> f32 {
    app.chart_editor_state().and_then(|(_, rect)| rect).expect("the editor's panel").width()
}

/// The chart editor is a panel beside its card. A choice applies as it is
/// made, with nothing to save; the pencil of another card moves the editor
/// there; a pick in a dropdown is not a click elsewhere; Esc closes the
/// editor and leaves the page.
#[test]
fn the_chart_editor_changes_its_card_as_choices_are_made() {
    use crate::charts::{ChartKind, ChartSpec, Groups};
    let mut app = indexed_folder();
    let chart = |field: &str| ChartSpec::new(ChartKind::Bars, field);
    app.settings.preferences.charts = Some(vec![chart("iso"), chart("camera"), chart("rating")]);
    frame(&mut app, 1440., 0., vec![]);
    press(&mut app, egui::Key::S, CTRL | Modifiers::SHIFT, 0.1);
    let shown = frame(&mut app, 1440., 0.2, vec![]);
    assert!(find_text(&shown, "100–200").is_some(), "ISO in full stops");
    // The pencil stands left of the bin, at the right of a card's header.
    let pencil = |app: &PhotoApp, index: usize| {
        let card = app.chart_cards()[index];
        egui::pos2(card.right() - 14. - 28. - 2. - 14., card.top() + 12. + 14.)
    };
    let at = pencil(&app, 0);
    click(&mut app, 1440., at, 0.3);
    let shown = frame(&mut app, 1440., 0.5, vec![]);
    assert_eq!(app.chart_editor_state().map(|(index, _)| index), Some(0));
    assert!(find_text(&shown, "Groups").is_some() && find_text(&shown, "Bar height").is_some());
    assert!(find_text(&shown, "Save").is_none(), "nothing to save");
    let with_groups = chart_editor_width(&app);

    // Each value: the card behind the panel is the preview.
    click(&mut app, 1440., find_text(&shown, "Each value").expect("the groups").center(), 0.6);
    assert_eq!(app.charts()[0].groups, Groups::Each);
    let shown = frame(&mut app, 1440., 1.2, vec![]);
    assert!(find_text(&shown, "ISO 3200").is_some() && find_text(&shown, "100–200").is_none());

    // Own edges start from the field's scale.
    click(&mut app, 1440., find_text(&shown, "Own").unwrap().center(), 1.3);
    assert_eq!(app.charts()[0].edges, crate::charts::scale_edges("iso"));
    let shown = frame(&mut app, 1440., 1.9, vec![]);
    assert!(find_text(&shown, "100, 200, 400, 800, 1600, 3200, 6400, 12800, 25600, 51200").is_some());

    // Even steps ask for their width; until then the card says what it shows.
    click(&mut app, 1440., find_text(&shown, "Even steps").unwrap().center(), 2.);
    let shown = frame(&mut app, 1440., 2.6, vec![]);
    assert!(find_text(&shown, "Enter the width of a step: automatic groups shown").is_some());
    click(&mut app, 1440., find_text(&shown, "Width of a step, such as 10").expect("the step field").center(), 2.7);
    type_text(&mut app, "1000", 2.9);
    assert_eq!((app.charts()[0].groups, app.charts()[0].step), (Groups::Steps, 1000.));
    let shown = frame(&mut app, 1440., 3.5, vec![]);
    assert!(find_text(&shown, "0–1000").is_some() && find_text(&shown, "3000–4000").is_some());

    // The pencil of another card moves the editor there, in one click. (The
    // card beside the first lies under the panel; the third is below it.)
    let at = pencil(&app, 2);
    click(&mut app, 1440., at, 3.6);
    let shown = frame(&mut app, 1440., 4.2, vec![]);
    assert_eq!(app.chart_editor_state().map(|(index, _)| index), Some(2));
    assert!(find_text(&shown, "Show").is_some());
    assert!(find_text(&shown, "Groups").is_none(), "a rating is not grouped");
    // On Windows the row is as wide as its letters make it.
    assert!(cfg!(windows) || chart_editor_width(&app) == with_groups, "the choices for groups fit into the panel");

    // A pick in the field's dropdown is not a click elsewhere.
    let panel = app.chart_editor_state().and_then(|(_, rect)| rect).expect("the panel");
    // "Rating" stands three times in the panel: its title, the field, and the name it suggests.
    let mut named: Vec<Rect> = find_texts(&shown, "Rating").into_iter().filter(|found| panel.contains(found.center())).collect();
    named.sort_by(|a, b| a.top().total_cmp(&b.top()));
    assert_eq!(named.len(), 3);
    click(&mut app, 1440., named[1].center(), 4.3);
    let shown = frame(&mut app, 1440., 4.9, vec![]);
    click(&mut app, 1440., find_text(&shown, "Lens").expect("the list of fields").center(), 5.);
    let shown = frame(&mut app, 1440., 5.6, vec![]);
    assert_eq!(app.charts()[2].field, "lens");
    assert_eq!(app.chart_editor_state().map(|(index, _)| index), Some(2), "still open");
    assert!(find_text(&shown, "Show").is_some());

    // Leaving the page, as the toolbar does, closes the editor and keeps
    // what it changed. (Shortcuts wait while the editor is open, as they
    // do for the filter's rule editor.)
    app.toggle_folder_view(FolderView::Statistics);
    frame(&mut app, 1440., 5.64, vec![]);
    assert_ne!(app.folder_view, FolderView::Statistics);
    assert_eq!(app.chart_editor_state(), None, "the editor does not wait behind another view");
    assert_eq!(app.charts()[2].field, "lens");
    app.toggle_folder_view(FolderView::Statistics);
    frame(&mut app, 1440., 5.68, vec![]);
    assert_eq!(app.chart_editor_state(), None);
    let at = pencil(&app, 2);
    click(&mut app, 1440., at, 5.7);
    frame(&mut app, 1440., 5.75, vec![]);
    assert_eq!(app.chart_editor_state().map(|(index, _)| index), Some(2));

    // Esc closes the editor, not the page.
    press(&mut app, egui::Key::Escape, Modifiers::NONE, 5.8);
    frame(&mut app, 1440., 6., vec![]);
    assert_eq!(app.chart_editor_state(), None);
    assert_eq!(app.folder_view, FolderView::Statistics);

    // Add chart: a new card at the end, with its editor open; the bin in
    // the editor removes it again.
    let shown = frame(&mut app, 1440., 6.2, vec![]);
    click(&mut app, 1440., find_text(&shown, "Add chart").unwrap().center(), 6.3);
    assert_eq!(app.charts().len(), 4);
    // The page scrolls the new card into view, and the panel goes with it.
    for step in 0..6 {
        frame(&mut app, 1440., 6.9 + 0.5 * f64::from(step), vec![]);
    }
    let (index, panel) = app.chart_editor_state().expect("the new chart's editor");
    assert_eq!(index, 3);
    let panel = panel.expect("the panel");
    // The bin is the editor's rightmost control.
    click(&mut app, 1440., egui::pos2(panel.right() - 8. - 14., panel.top() + 8. + 14.), 10.);
    assert_eq!(app.charts().len(), 3);
    assert_eq!(app.chart_editor_state(), None);
}

/// The panel on the right of the folder views is, after a restart, as it
/// was left: closed stays closed. Asking for one of its tabs opens it
/// again, and that is kept too. The photo view's own panel is separate.
#[test]
fn the_information_pane_is_as_it_was_left() {
    let mut app = folder_view();
    assert!(app.info && app.settings.browsing.info, "shown until it is closed");
    app.toggle_info();
    assert!(!app.info);
    let saved = SettingsStore::load(app.settings.path.clone());
    assert!(!saved.browsing.info, "written when it changes, not only on leaving");

    // The next start.
    let root = app.settings.path.parent().unwrap().to_path_buf();
    let (_tx, rx) = mpsc::channel();
    let mut again = PhotoApp::new(Context::default(), saved, ReviewStore::load(root.join("reviews.json")), rx, vec![], None);
    assert!(!again.info);
    // Its closed state holds in every folder view, the map among them.
    again.folder_view = FolderView::Map;
    assert!(!again.info);

    again.show_location();
    assert!(again.info && SettingsStore::load(again.settings.path.clone()).browsing.info);
    // The photo view's panel does not change the folder views' one.
    again.toggle_info();
    assert!(!again.info);
    again.focused = true;
    again.toggle_info();
    assert!(again.viewer_info && !again.info && !again.settings.browsing.info);
}

/// A timeline's step is chosen in its card's header; a cell of a grid of
/// years filters to its month, and the next cell replaces it; the editor
/// offers the step, the typical charts and the layouts.
#[test]
fn time_charts_take_a_step_and_grid_cells_filter() {
    use crate::charts::{ChartKind, ChartSpec, Cycle, HeatLayout, TimeStep};
    let mut app = indexed_folder();
    // Three years: a photo each in 2024, 2025 and 2026.
    app.metadata.get_mut(Path::new("b.jpg")).unwrap().insert("captured_at".into(), "2024:06:01 12:00:00".into());
    let months = ChartSpec { layout: HeatLayout::YearMonth, ..ChartSpec::new(ChartKind::Heatmap, "captured_at") };
    app.settings.preferences.charts = Some(vec![ChartSpec::new(ChartKind::Timeline, "captured_at"), months]);
    frame(&mut app, 1280., 0., vec![]);
    press(&mut app, egui::Key::S, CTRL | Modifiers::SHIFT, 0.1);
    let shown = frame(&mut app, 1280., 0.2, vec![]);
    // June 2024 to November 2026: Automatic draws months, and says so.
    let step = find_text(&shown, "Auto · Month").expect("the step in the card's header");
    assert!(app.chart_cards()[0].contains(step.center()));
    click(&mut app, 1280., step.center(), 0.3);
    let shown = frame(&mut app, 1280., 0.9, vec![]);
    click(&mut app, 1280., find_text(&shown, "Year").expect("the list of steps").center(), 1.);
    assert_eq!(app.charts()[0].every, TimeStep::Year);
    let shown = frame(&mut app, 1280., 1.6, vec![]);
    assert!(find_text(&shown, "Auto · Month").is_none());
    let timeline = app.chart_cards()[0];
    assert!(find_texts(&shown, "2025").into_iter().any(|found| timeline.contains(found.center())), "a bar per year");

    // The grid: a row per year, the latest first. A cell is found under
    // its month and beside its year.
    let grid = app.chart_cards()[1];
    let cell = |shown: &FullOutput, year: &str, month: &str| {
        let within = |text: &str| find_texts(shown, text).into_iter().find(|found| grid.contains(found.center())).unwrap_or_else(|| panic!("{text} in the grid"));
        egui::pos2(within(month).center().x, within(year).center().y)
    };
    let (later, earlier) = (cell(&shown, "2026", "Jan").y, cell(&shown, "2025", "Jan").y);
    assert!(later < earlier, "the latest year on top");
    let at = cell(&shown, "2025", "Jan");
    click(&mut app, 1280., at, 1.7);
    assert_eq!(app.filter.rules, [rule("captured_at", "between", &["2025-01-01", "2025-01-31"])]);
    assert_eq!(names(&app.visible), ["c.jpg"]);
    // An empty cell is not clicked: December 2025 has no photo.
    let shown = frame(&mut app, 1280., 2.3, vec![]);
    click(&mut app, 1280., find_text(&shown, "Whole folder · 3").expect("the scope").center(), 2.4);
    let shown = frame(&mut app, 1280., 3., vec![]);
    let at = cell(&shown, "2025", "Dec");
    click(&mut app, 1280., at, 3.1);
    assert_eq!(app.filter.rules, [rule("captured_at", "between", &["2025-01-01", "2025-01-31"])]);
    // Another month replaces the first.
    let shown = frame(&mut app, 1280., 3.7, vec![]);
    let at = cell(&shown, "2026", "Nov");
    click(&mut app, 1280., at, 3.8);
    assert_eq!(app.filter.rules, [rule("captured_at", "between", &["2026-11-01", "2026-11-30"])]);
    assert_eq!(names(&app.visible), ["a.jpg"]);

    // The editor of the grid: its layouts, and the other ways to draw dates.
    let shown = frame(&mut app, 1280., 4.4, vec![]);
    click(&mut app, 1280., find_text(&shown, "Whole folder · 3").unwrap().center(), 4.5);
    frame(&mut app, 1280., 5.1, vec![]);
    let card = app.chart_cards()[1];
    click(&mut app, 1280., egui::pos2(card.right() - 14. - 28. - 2. - 14., card.top() + 12. + 14.), 5.2);
    let shown = frame(&mut app, 1280., 5.8, vec![]);
    assert!(find_text(&shown, "Layout").is_some() && find_text(&shown, "Bar height").is_none());
    // No row is wider than the panel.
    let narrow = chart_editor_width(&app);
    click(&mut app, 1280., find_text(&shown, "Calendar").expect("the layouts").center(), 5.9);
    assert_eq!(app.charts()[1].layout, HeatLayout::Calendar);
    let shown = frame(&mut app, 1280., 6.5, vec![]);
    assert!(find_text(&shown, "Calendar of photos").is_some());
    click(&mut app, 1280., find_text(&shown, "Typical").expect("the ways to draw dates").center(), 6.6);
    assert_eq!((app.charts()[1].kind, app.charts()[1].layout), (ChartKind::Typical, HeatLayout::WeekdayHour));
    let shown = frame(&mut app, 1280., 7.2, vec![]);
    assert!(find_text(&shown, "Typical year").is_some() && find_text(&shown, "Bar height").is_some());
    assert_eq!(chart_editor_width(&app), narrow);
    click(&mut app, 1280., find_text(&shown, "Week").expect("year, week or day").center(), 7.3);
    assert_eq!(app.charts()[1].cycle, Cycle::Week);
    let shown = frame(&mut app, 1280., 7.9, vec![]);
    assert!(find_text(&shown, "Typical week").is_some());
    click(&mut app, 1280., find_text(&shown, "Over time").unwrap().center(), 8.);
    assert_eq!((app.charts()[1].kind, app.charts()[1].cycle), (ChartKind::Timeline, Cycle::Year));
    let shown = frame(&mut app, 1280., 8.6, vec![]);
    assert!(find_text(&shown, "Step").is_some());
    assert_eq!(chart_editor_width(&app), narrow);
    // The step in the editor and the one in the card's header are one
    // setting, shown by the same list: both name what Automatic picked.
    let panel = app.chart_editor_state().and_then(|(_, rect)| rect).unwrap();
    let steps = find_texts(&shown, "Auto · Month");
    assert_eq!(steps.len(), 2, "in the card's header and in the editor");
    let field = steps.into_iter().find(|found| panel.contains(found.center())).expect("the step in the editor");
    click(&mut app, 1280., field.center(), 8.7);
    let shown = frame(&mut app, 1280., 9.3, vec![]);
    click(&mut app, 1280., find_text(&shown, "Hour").expect("the list of steps").center(), 9.4);
    assert_eq!(app.charts()[1].every, TimeStep::Hour);
    let shown = frame(&mut app, 1280., 10., vec![]);
    assert_eq!(app.chart_editor_state().map(|(index, _)| index), Some(1), "a pick in the list is not a click elsewhere");
    // Hours over two years are too many bars: the card says what it shows.
    assert!(find_text(&shown, "Too many bars by hour: shown by week").is_some());
    assert!(find_text(&shown, "Period").is_none());
    press(&mut app, egui::Key::Escape, Modifiers::NONE, 10.2);
    frame(&mut app, 1280., 10.4, vec![]);
    assert_eq!(app.chart_editor_state(), None);

    // A calendar shows two years at once, the latest first; the arrows in
    // the card's header reach the earlier ones and come back.
    let calendar = ChartSpec { layout: HeatLayout::Calendar, ..ChartSpec::new(ChartKind::Heatmap, "captured_at") };
    app.settings.preferences.charts = Some(vec![ChartSpec::new(ChartKind::Timeline, "captured_at"), calendar]);
    frame(&mut app, 1280., 11., vec![]);
    let shown = frame(&mut app, 1280., 11.6, vec![]);
    let card = app.chart_cards()[1];
    let years = |shown: &FullOutput| ["2026", "2025", "2024"].map(|year| find_texts(shown, year).into_iter().any(|found| card.contains(found.center())));
    assert_eq!(years(&shown), [true, true, false]);
    // From the right: the bin, the pencil, the later years, the earlier years.
    let arrow = |back: f32| egui::pos2(card.right() - 14. - 14. - 30. - 4. - back, card.top() + 12. + 14.);
    let (later, earlier) = (arrow(30.), arrow(60.));
    click(&mut app, 1280., later, 11.7);
    let shown = frame(&mut app, 1280., 12.3, vec![]);
    assert_eq!(years(&shown), [true, true, false], "nothing later than the latest");
    click(&mut app, 1280., earlier, 12.4);
    let shown = frame(&mut app, 1280., 13., vec![]);
    assert_eq!(years(&shown), [false, true, true]);
    click(&mut app, 1280., earlier, 13.1);
    let shown = frame(&mut app, 1280., 13.7, vec![]);
    assert_eq!(years(&shown), [false, true, true], "nothing earlier than the first");
    click(&mut app, 1280., later, 13.8);
    let shown = frame(&mut app, 1280., 14.4, vec![]);
    assert_eq!(years(&shown), [true, true, false]);
}

/// A timeline that measures the focal length has the unit switch and the
/// step in its header: in a narrow card the step is left to the editor, so
/// that nothing is pushed out of the card.
#[test]
fn a_narrow_cards_header_keeps_its_controls_inside() {
    use crate::charts::{ChartKind, ChartSpec, Measure};
    let mut app = indexed_folder();
    let chart = ChartSpec { measure: Measure::Average, value_field: "focal_length".into(), ..ChartSpec::new(ChartKind::Timeline, "captured_at") };
    app.settings.preferences.charts = Some(vec![chart, ChartSpec::new(ChartKind::Timeline, "captured_at")]);
    frame(&mut app, 1280., 0., vec![]);
    press(&mut app, egui::Key::S, CTRL | Modifiers::SHIFT, 0.1);
    for (width, time) in [(700., 0.3), (900., 1.), (1100., 1.7), (1280., 2.4), (1900., 3.1)] {
        frame(&mut app, width, time, vec![]);
        let shown = frame(&mut app, width, time + 0.3, vec![]);
        let card = app.chart_cards()[0];
        let unit = find_text(&shown, "35 mm equivalent").expect("the unit switch");
        assert!(card.shrink(10.).contains_rect(unit), "{width}: {unit:?} in {card:?}");
        let steps: Vec<Rect> = find_texts(&shown, "Auto · Month").into_iter().filter(|found| card.contains(found.center())).collect();
        for step in &steps {
            assert!(card.shrink(10.).contains_rect(*step), "{width}: {step:?} in {card:?}");
        }
        // Where the step is shown too, the title still has room beside the two.
        if !steps.is_empty() {
            assert!(unit.left() - card.left() > 90., "{width}: the title's room, {unit:?} in {card:?}");
        }
    }
}

/// A field with many values is grouped by its own scale (ISO in full
/// stops). A click on a group filters from its lower edge up to, but not
/// including, the next: two rules, and the next click replaces both.
#[test]
fn a_group_of_numbers_filters_with_two_rules() {
    use crate::charts::{ChartKind, ChartSpec};
    let mut app = indexed_folder();
    let values = [50, 64, 100, 125, 160, 200, 250, 320, 400, 400, 500, 640, 800, 1000, 1250, 1600, 3200, 6400, 12800, 25600, 51200];
    app.paths = (0..values.len()).map(|i| PathBuf::from(format!("{i:02}.jpg"))).collect();
    app.visible = app.paths.clone();
    app.current = Some(app.paths[0].clone());
    app.metadata = app.paths.iter().zip(values).map(|(path, iso)| (path.clone(), Metadata::from([("iso".to_string(), iso.to_string())]))).collect();
    app.settings.preferences.charts = Some(vec![ChartSpec::new(ChartKind::Bars, "iso"), ChartSpec::new(ChartKind::Bars, "camera")]);
    frame(&mut app, 1440., 0., vec![]);
    press(&mut app, egui::Key::S, CTRL | Modifiers::SHIFT, 0.1);
    let shown = frame(&mut app, 1440., 0.2, vec![]);
    // Eleven groups do not fit their labels ("12800–25600") in half the
    // window: the axis shows the edges between the bars.
    assert!(find_text(&shown, "12800–25600").is_none());
    let edge = |text: &str| find_text(&shown, text).unwrap_or_else(|| panic!("the edge {text}")).center();
    let (from, to, next) = (edge("400"), edge("800"), edge("1600"));
    assert!(find_text(&shown, "100").is_some() && find_text(&shown, "51200").is_some(), "every edge is named");

    // The bar between two edges: 400, 400, 500 and 640, but not 800.
    click(&mut app, 1440., egui::pos2((from.x + to.x) / 2., from.y - 40.), 0.3);
    assert_eq!(app.filter.rules, [rule("iso", "ge", &["400"]), rule("iso", "lt", &["800"])]);
    assert_eq!(names(&app.visible), ["08.jpg", "09.jpg", "10.jpg", "11.jpg"]);

    // The whole folder again, and the next group: its range replaces the first.
    app.stats.whole_folder = true;
    let shown = frame(&mut app, 1440., 1., vec![]);
    // The filter's chip says "800" too: the one on the chart's axis is meant.
    let on_axis = find_texts(&shown, "800").into_iter().any(|found| found.center() == to);
    assert!(on_axis, "the same chart as before");
    click(&mut app, 1440., egui::pos2((to.x + next.x) / 2., to.y - 40.), 1.2);
    assert_eq!(app.filter.rules, [rule("iso", "ge", &["800"]), rule("iso", "lt", &["1600"])]);
    assert_eq!(names(&app.visible), ["12.jpg", "13.jpg", "14.jpg"]);
}

/// A focal length chart counts the 35 mm equivalent. Photos that state none
/// are named under the chart, and a crop factor for their camera brings
/// them in; the switch in the card's header goes back to the recorded value.
#[test]
fn a_focal_length_chart_counts_the_35_mm_equivalent_and_takes_crop_factors() {
    use crate::charts::{ChartKind, ChartSpec};
    let mut app = indexed_folder();
    // a.jpg states its equivalent; the cameras of b.jpg and c.jpg write none.
    let lengths: [(&str, &[(&str, &str)]); 3] = [
        ("a.jpg", &[("focal_length", "50.0 mm"), ("focal_length_35mm", "50 mm")]),
        ("b.jpg", &[("focal_length", "6.0 mm")]),
        ("c.jpg", &[("focal_length", "4.0 mm"), ("focal_length_35mm", "0 mm")]),
    ];
    for (name, pairs) in lengths {
        let metadata = app.metadata.get_mut(Path::new(name)).unwrap();
        metadata.extend(pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())));
    }
    app.settings.preferences.charts = Some(vec![ChartSpec::new(ChartKind::Bars, "focal_length")]);
    frame(&mut app, 1280., 0., vec![]);
    press(&mut app, egui::Key::S, CTRL | Modifiers::SHIFT, 0.1);
    let shown = frame(&mut app, 1280., 0.2, vec![]);
    assert!(find_text(&shown, "50–85").is_some(), "the photo that states its equivalent");
    assert!(find_text(&shown, "< 16").is_none(), "recorded lengths are not on this scale");
    assert!(find_text(&shown, "2 photos without a 35 mm equivalent").is_some());

    // The line under the chart opens the list of those cameras.
    let link = find_text(&shown, "Set crop factor…").expect("the way to fix it");
    click(&mut app, 1280., link.center(), 0.3);
    let shown = frame(&mut app, 1280., 0.5, vec![]);
    assert!(find_text(&shown, "Crop factors").is_some());
    assert!(find_text(&shown, "NIKON D850").is_some() && find_text(&shown, "SONY ILCE-7RM5").is_some());
    assert!(find_text(&shown, "SONY ILCE-7M3").is_none(), "its photo states the equivalent");
    // Cameras with as many photos stand by name: the first field is the Nikon's.
    let fields = find_texts(&shown, "1.5 or 28 mm");
    assert_eq!(fields.len(), 2);
    click(&mut app, 1280., fields[0].center(), 0.6);
    type_text(&mut app, "7", 0.8);
    assert_eq!(app.settings.preferences.crop_factors.get("NIKON D850"), Some(&7.));
    let shown = frame(&mut app, 1280., 1.5, vec![]);
    assert!(find_text(&shown, "24–35").is_some(), "4 mm × 7 = 28 mm joins the chart");
    assert!(find_text(&shown, "1 photo without a 35 mm equivalent · 1 by crop factor").is_some());
    assert!(find_text(&shown, "4 mm → 28 mm").is_some());

    // The filter reads the worked-out value too.
    app.set_filter(PhotoFilter::with(vec![rule("focal_length_35mm", "lt", &["35"])]));
    assert_eq!(names(&app.visible), ["c.jpg"]);

    // Esc closes the list, not the page; then back to the recorded lengths.
    press(&mut app, egui::Key::Escape, Modifiers::NONE, 2.);
    let shown = frame(&mut app, 1280., 2.2, vec![]);
    assert_eq!(app.folder_view, FolderView::Statistics);
    assert!(find_text(&shown, "Crop factors").is_none());
    let recorded = find_text(&shown, "As recorded").expect("the unit switch");
    click(&mut app, 1280., recorded.center(), 2.4);
    assert!(app.charts()[0].recorded);
    app.stats.whole_folder = true;
    let shown = frame(&mut app, 1280., 3.2, vec![]);
    let short = find_text(&shown, "< 16").expect("4 mm and 6 mm, as recorded");
    assert!(find_text_starting(&shown, "1 photo without").is_none(), "nothing is left out of the recorded lengths");
    // A click on a recorded group takes the place of the range on the equivalent.
    click(&mut app, 1280., short.center() - egui::vec2(0., 40.), 3.4);
    assert_eq!(app.filter.rules, [rule("focal_length", "lt", &["16"])]);
    assert_eq!(names(&app.visible), ["b.jpg", "c.jpg"]);
    crate::filters::set_crop_factors(&Default::default());
}

/// The map groups photos taken close together; a box drawn with Shift held
/// filters to the photos inside it.
#[test]
fn the_map_groups_nearby_photos_and_filters_to_a_drawn_area() {
    let mut app = located_folder();
    frame(&mut app, 1280., 0., vec![]);
    press(&mut app, egui::Key::M, CTRL | Modifiers::SHIFT, 0.1);
    let shown = frame(&mut app, 1280., 0.2, vec![]);
    assert_eq!(app.folder_view, FolderView::Map);
    assert!(find_text(&shown, "2 of 3 photos on the map").is_some());
    // Fitted to both photos, they are far enough apart to show apart.
    assert!(find_text(&shown, "2").is_none(), "two markers, not one group of two");

    // Shift-drag a box around the whole view.
    let canvas = app.canvas_rect;
    let (from, to) = (canvas.min + egui::vec2(20., 20.), canvas.max - egui::vec2(20., 20.));
    let shifted = |app: &mut PhotoApp, time: f64, events: Vec<Event>| {
        let _ = frame_with(app, 1280., time, Modifiers::SHIFT, events);
    };
    shifted(&mut app, 0.3, vec![Event::PointerMoved(from)]);
    shifted(&mut app, 0.31, vec![Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::SHIFT }]);
    for step in 1..=5 {
        let at = from + (to - from) * (step as f32 / 5.);
        shifted(&mut app, 0.31 + step as f64 * 0.02, vec![Event::PointerMoved(at)]);
    }
    shifted(&mut app, 0.45, vec![Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::SHIFT }]);
    frame(&mut app, 1280., 0.5, vec![]);
    assert!(app.filter.rules.iter().any(|r| r.field == "location" && r.op == "within"));
    assert_eq!(names(&app.visible), ["a.jpg", "b.jpg"], "the photo without a position is left out");
}

/// "Copy" in the right-click menu of a value in the information panel hands
/// that value to the clipboard.
#[test]
fn copying_a_value_from_the_information_panel_reaches_the_clipboard() {
    let mut app = viewer();
    app.viewer_info = true;
    app.information_cache.insert(
        app.current.clone().unwrap(),
        Ok(Metadata::from([("EXIF/Photo/BodySerialNumber".into(), "SONY ILCE-7M3".into())])),
    );
    app.metadata_search = "BodySerialNumber".into();
    frame(&mut app, 1280., 0., vec![]);
    let shown = frame(&mut app, 1280., 0.1, vec![]);
    let value = find_text(&shown, "SONY ILCE-7M3").expect("the value in the information panel");
    let menu = right_click(&mut app, value.center(), 0.2);
    let copy = find_text(&menu, &t("info.copy")).expect("a Copy entry in the menu");

    let mut copied = Vec::new();
    let mut events = vec![vec![Event::PointerMoved(copy.center())]];
    for pressed in [true, false] {
        events.push(vec![Event::PointerButton {
            pos: copy.center(),
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }]);
    }
    events.push(vec![]);
    for (step, events) in events.into_iter().enumerate() {
        let output = frame(&mut app, 1280., 0.3 + step as f64 * 0.01, events);
        copied.extend(output.platform_output.commands.into_iter().filter_map(|command| match command {
            egui::OutputCommand::CopyText(text) => Some(text),
            _ => None,
        }));
    }
    assert_eq!(copied, ["SONY ILCE-7M3"]);
}

/// Pointing at a marker on the map shows the photo's name beside the pointer.
#[test]
fn a_map_marker_names_its_photo_under_the_pointer() {
    let mut app = located_folder();
    frame(&mut app, 1280., 0., vec![]);
    press(&mut app, egui::Key::M, CTRL | Modifiers::SHIFT, 0.1);
    let shown = frame(&mut app, 1280., 0.2, vec![]);
    let markers = [marker(&app, "a.jpg"), marker(&app, "b.jpg")];
    assert!(markers[0].distance(markers[1]) > 60., "one marker for each located photo");
    let on_map = |output: &FullOutput, canvas: Rect| {
        ["a.jpg", "b.jpg"]
            .into_iter()
            .flat_map(|name| find_texts(output, name))
            .find(|at| canvas.contains_rect(*at))
    };
    assert!(on_map(&shown, app.canvas_rect).is_none(), "no name on the map before pointing");

    frame(&mut app, 1280., 0.3, vec![Event::PointerMoved(markers[0])]);
    let pointed = frame(&mut app, 1280., 0.32, vec![]);
    let name = on_map(&pointed, app.canvas_rect).expect("the photo's name beside the marker");
    assert!(name.center().distance(markers[0]) < 220., "beside the pointer: {name:?}");
    assert_eq!(pointed.platform_output.cursor_icon, egui::CursorIcon::PointingHand);

    // Away from the markers it goes again.
    frame(&mut app, 1280., 0.4, vec![Event::PointerMoved(markers[0] + egui::vec2(0., 60.))]);
    let away = frame(&mut app, 1280., 0.42, vec![]);
    assert!(on_map(&away, app.canvas_rect).is_none());
}

/// Letters wider than those of the usual fonts: on Linux they depend on what
/// is installed.
fn wide_letters(ctx: &Context) {
    let mut fonts = fonts(platform::interface_font());
    fonts.families.entry(egui::FontFamily::Proportional).or_default().insert(0, "Hack".into());
    ctx.set_fonts(fonts);
}

/// Only the map, drawn into `area`: the Map view's or the location editor's.
fn map_in(app: &mut PhotoApp, area: Rect, editor: bool, time: f64) -> FullOutput {
    let ctx = app.ctx.clone();
    let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1600., 900.)));
    ctx.run_ui(RawInput { screen_rect, time: Some(time), ..Default::default() }, |ui| {
        if editor {
            app.as_editor(|app| app.map_canvas(ui, area));
        } else {
            app.map_canvas(ui, area);
        }
    })
}

/// Where a text is, if all of it is written inside `area`.
fn whole_text(output: &FullOutput, expected: &str, area: Rect) -> Option<Rect> {
    fn visit(shape: &egui::Shape, expected: &str, area: Rect) -> Option<Rect> {
        match shape {
            egui::Shape::Text(text) if text.galley.text() == expected && !text.galley.elided => {
                Some(text.galley.rect.translate(text.pos.to_vec2())).filter(|at| area.contains_rect(*at))
            }
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| visit(shape, expected, area)),
            _ => None,
        }
    }
    output.shapes.iter().find_map(|clipped| visit(&clipped.shape, expected, area.intersect(clipped.clip_rect)))
}

fn area_shown(app: &PhotoApp, id: &str) -> Rect {
    app.ctx.memory(|memory| memory.area_rect(Id::unique(id))).unwrap_or_else(|| panic!("{id} is not shown"))
}

const CREDITS: [(&str, &str); 3] = [
    ("builtin", "Natural Earth"),
    ("streets", "© OpenStreetMap contributors"),
    ("satellite", "Sentinel-2 cloudless – s2maps.eu by EOX IT Services GmbH (contains modified Copernicus Sentinel data 2024)"),
];

/// Whose map it is stands on it in full, as the maps' licenses ask, however
/// narrow the map is: beside the count of photos where both fit, else below
/// it. Neither leaves the map or lies under its buttons. Only a map too
/// narrow for the count's button goes without the count.
#[test]
fn the_maps_credit_and_the_count_of_photos_are_whole_on_every_map() {
    for language in ["de", "en"] {
        crate::lang::set_language(language, Some(&Path::new(env!("CARGO_MANIFEST_DIR")).join("lang")));
        for (wide, (layer, credit)) in [false, true].into_iter().flat_map(|wide| CREDITS.map(|credit| (wide, credit))) {
            let mut app = located_folder();
            if wide {
                wide_letters(&app.ctx);
            }
            app.settings.preferences.map_layer = layer.into();
            app.map.stay_offline();
            let map_of = |width: f32| Rect::from_min_size(egui::pos2(230., 84.), egui::vec2(width, 556.));
            // Its parts have their sizes from the second frame on.
            map_in(&mut app, map_of(600.), false, 0.);
            // Between open panels hardly anything may be left of the map.
            for (step, width) in [0., 1., 10., 30.].into_iter().enumerate() {
                map_in(&mut app, map_of(width), false, 1. + step as f64);
            }
            for (step, width) in (60..=1300).step_by(11).enumerate() {
                let (width, area) = (width as f32, map_of(width as f32));
                let shown = map_in(&mut app, area, false, 10. + step as f64);
                let case = format!("{language}, {layer}, wide letters: {wide}, a map {width} wide");
                let credit = whole_text(&shown, credit, area).unwrap_or_else(|| panic!("the credit is cut off: {case}")).expand2(egui::vec2(5., 2.));
                let buttons = area_shown(&app, "map-corner");
                assert!(!buttons.intersects(credit), "the credit is under the buttons: {case}");
                let texts = [lang::tnf("map.on_map", 3, &[("located", "2")]), tn("position.unplaced", 1), t("map.place").to_owned()];
                if texts.iter().all(|text| find_text(&shown, text).is_none()) {
                    assert!(width < 125., "the count is not shown: {case}");
                    continue;
                }
                let count = area_shown(&app, "map-status");
                assert!(area.contains_rect(count), "the count is {count:?} in {area:?}: {case}");
                assert!(texts.iter().all(|text| whole_text(&shown, text, count).is_some()), "the count is cut off: {case}");
                assert!(!count.intersects(credit), "the count {count:?} covers the credit {credit:?}: {case}");
                assert!(!buttons.intersects(count), "the count is under the buttons: {case}");
                // Where both fit beside each other, each in its corner.
                if 12. + count.width() + 8. + credit.width() + 4. <= width {
                    let corners = (count.left_bottom() - area.left_bottom(), credit.max - area.max);
                    assert!((corners.0 - egui::vec2(12., -12.)).length() < 0.6 && (corners.1 + egui::vec2(4., 4.)).length() < 0.6, "{corners:?}: {case}");
                }
            }
        }
    }
}

/// The location editor's map has only the credit at its lower edge. However
/// far the list is pulled up, the map stays high enough for its buttons with
/// the credit under them.
#[test]
fn the_maps_credit_is_whole_in_the_smallest_location_editor() {
    let lowest = place_list::MAP_LOWEST;
    WINDOW_HEIGHT.set(640.);
    let mut app = located_folder();
    frame(&mut app, 1280., 0., vec![]);
    app.open_location_editor(vec![PathBuf::from("a.jpg"), PathBuf::from("b.jpg")]);
    frame(&mut app, 1280., 0.1, vec![]);
    frame(&mut app, 1280., 0.2, vec![]);
    let map = app.canvas_rect;
    // Grabbed just under the line where the map meets the list.
    drag(&mut app, map.center_bottom() + egui::vec2(0., 3.), map.center_top(), 0.3);
    assert!(map.height() > lowest + 20. && (app.canvas_rect.height() - lowest).abs() < 1., "from {map:?} to {:?}", app.canvas_rect);

    for (wide, (layer, credit)) in [false, true].into_iter().flat_map(|wide| CREDITS.map(|credit| (wide, credit))) {
        let mut app = located_folder();
        if wide {
            wide_letters(&app.ctx);
        }
        app.settings.preferences.map_layer = layer.into();
        app.place.map.stay_offline();
        app.open_location_editor(vec![PathBuf::from("a.jpg"), PathBuf::from("b.jpg")]);
        for (step, size) in [(544., lowest), (544., 400.), (700., lowest), (1180., lowest)].into_iter().enumerate() {
            let area = Rect::from_min_size(egui::pos2(0., 48.), size.into());
            map_in(&mut app, area, true, step as f64);
            let shown = map_in(&mut app, area, true, step as f64 + 0.5);
            let case = format!("{layer}, wide letters: {wide}, {size:?}");
            let credit = whole_text(&shown, credit, area).unwrap_or_else(|| panic!("the credit is cut off: {case}")).expand2(egui::vec2(5., 2.));
            assert!(!area_shown(&app, "map-corner").intersects(credit), "under the buttons: {case}");
        }
    }
}

/// The satellite map with the marker of a.jpg under its credit.
fn marker_under_the_credit() -> (PhotoApp, Rect) {
    let mut app = on_the_map();
    app.settings.preferences.map_layer = "satellite".into();
    app.map.stay_offline();
    let shown = frame(&mut app, 1280., 0.3, vec![]);
    let credit = find_text(&shown, CREDITS[2].1).expect("the credit");
    let (from, area) = (marker(&app, "a.jpg"), app.canvas_rect);
    app.map.view.pan(credit.center() - from, area);
    frame(&mut app, 1280., 0.4, vec![]);
    assert!(marker(&app, "a.jpg").distance(credit.center()) < 1.);
    (app, credit)
}

/// The right mouse button opens the map's menu over its credit too: that of
/// the photo whose marker is there, else that of the place.
#[test]
fn the_maps_menu_opens_over_its_credit() {
    for (beside, photo, place) in [(0., true, false), (-150., false, true)] {
        let (mut app, credit) = marker_under_the_credit();
        let menu = right_click(&mut app, credit.center() + egui::vec2(beside, 0.), 0.5);
        let shows = |text: &str| find_text(&menu, text).is_some();
        assert_eq!((shows(&tn("map.open_photos", 1)), shows(t("map.copy_place"))), (photo, place), "{beside} from the marker");
        assert!(shows(t("map.show_all")));
    }
}

/// The credit leads to the page of whose map it is, but not where the marker
/// of a photo is under it: that opens its place, as elsewhere on the map.
#[test]
fn a_marker_under_the_maps_credit_stays_within_reach() {
    let (mut app, credit) = marker_under_the_credit();
    frame(&mut app, 1280., 0.5, vec![Event::PointerMoved(credit.center())]);
    frame(&mut app, 1280., 0.51, vec![]);
    let pointed = frame(&mut app, 1280., 0.52, vec![]);
    assert!(find_texts(&pointed, "a.jpg").into_iter().any(|name| app.canvas_rect.contains_rect(name)), "its name beside the pointer");
    click(&mut app, 1280., credit.center(), 0.6);
    assert_eq!(map::PAGE_OPENED.take(), None);
    assert_eq!(opened(&app), ["a.jpg"]);

    click(&mut app, 1280., credit.left_center() + egui::vec2(20., 0.), 2.);
    assert_eq!(map::PAGE_OPENED.take(), Some("https://s2maps.eu"));
}

/// The mouse wheel zooms the map over its credit too, which on a narrow map
/// takes its whole width.
#[test]
fn the_wheel_zooms_the_map_over_its_credit() {
    let (mut app, credit) = marker_under_the_credit();
    let at = credit.left_center() + egui::vec2(20., 0.);
    frame(&mut app, 1280., 0.5, vec![Event::PointerMoved(at)]);
    frame(&mut app, 1280., 0.52, vec![]);
    let (level, area) = (app.map.view.level(), app.canvas_rect);
    let under = app.map.view.to_world(at, area);
    let wheel = Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: egui::vec2(0., 1.),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: Modifiers::NONE,
    };
    frame(&mut app, 1280., 0.54, vec![wheel]);
    for step in 0..10 {
        frame(&mut app, 1280., 0.56 + f64::from(step) * 0.02, vec![]);
    }
    assert!(app.map.view.level() > level + 0.05, "{} after {level}", app.map.view.level());
    assert!(app.map.view.to_screen(under, area).distance(at) < 1., "around the pointer");
}

/// The map shows its photos clear of what stands at its lower edge, also
/// where that is higher than usual: on a narrow map.
#[test]
fn the_map_fits_its_photos_above_the_count_and_the_credit() {
    for (width, wide) in [(140., false), (330., false), (540., false), (540., true)] {
        let mut app = located_folder();
        if wide {
            wide_letters(&app.ctx);
        }
        // One above the other, so that the map's height decides.
        for (name, latitude) in [("a.jpg", "64.140000° N"), ("b.jpg", "64.160000° N")] {
            let data = app.metadata.get_mut(Path::new(name)).unwrap();
            data.insert("latitude".into(), latitude.into());
            data.insert("longitude".into(), "21.940000° W".into());
        }
        app.settings.preferences.map_layer = "satellite".into();
        app.map.stay_offline();
        let area = Rect::from_min_size(egui::pos2(230., 84.), egui::vec2(width, 556.));
        map_in(&mut app, area, false, 0.);
        let shown = map_in(&mut app, area, false, 1.);
        let credit = whole_text(&shown, CREDITS[2].1, area).expect("the credit");
        let top = area_shown(&app, "map-status").top().min(credit.top());
        let places = ["a.jpg", "b.jpg"].map(|name| {
            let position = app.position_of(Path::new(name)).unwrap();
            app.map.view.to_screen(crate::world::project(position.latitude(), position.longitude()), area)
        });
        assert!(places.iter().all(|at| at.y + map::PHOTO_MARKER / 2. < top && at.y > area.top() + 20.), "{places:?} above {top}, {width} wide");
        assert!(places[0].y - places[1].y > (top - area.top()) * 0.7, "and as large as before: {places:?}");
    }
}

/// The filmstrip scrolls with the plain mouse wheel, not only Shift+wheel.
#[test]
fn the_mouse_wheel_scrolls_the_filmstrip() {
    let mut app = folder_view();
    app.paths = (0..60).map(|i| PathBuf::from(format!("p{i:02}.jpg"))).collect();
    app.visible = app.paths.clone();
    app.current = Some(app.paths[0].clone());
    frame(&mut app, 1280., 0., vec![]);
    frame(&mut app, 1280., 0.02, vec![]);
    // p01 is not selected, so its name is only in the strip (p00's is also above it).
    let before = find_text(&frame(&mut app, 1280., 0.05, vec![]), "p01.jpg").expect("the second photo in the strip");
    let over_strip = before.center() + egui::vec2(200., -30.);
    frame(&mut app, 1280., 0.1, vec![Event::PointerMoved(over_strip)]);
    // One notch of a mouse wheel moves one thumbnail (126 points).
    let wheel = Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: egui::vec2(0., -1.),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: Modifiers::NONE,
    };
    frame(&mut app, 1280., 0.12, vec![wheel]);
    let mut output = frame(&mut app, 1280., 0.14, vec![]);
    for step in 1..40 {
        output = frame(&mut app, 1280., 0.14 + step as f64 * 0.02, vec![]);
    }
    let after = find_text(&output, "p01.jpg").map_or(f32::NEG_INFINITY, |r| r.left());
    let moved = before.left() - after;
    assert!((moved - 126.).abs() < 3., "one thumbnail per notch, moved {moved}");
    assert_eq!(app.current.as_deref(), Some(Path::new("p00.jpg")), "scrolling selects nothing");
}

/// The filmstrip's top edge is dragged to make the thumbnails larger; the
/// height is kept in the preferences.
#[test]
fn the_filmstrip_grows_when_its_edge_is_dragged() {
    let mut app = folder_view();
    app.paths = (0..20).map(|i| PathBuf::from(format!("p{i:02}.jpg"))).collect();
    app.visible = app.paths.clone();
    app.current = Some(app.paths[0].clone());
    frame(&mut app, 1280., 0., vec![]);
    frame(&mut app, 1280., 0.02, vec![]);
    let output = frame(&mut app, 1280., 0.05, vec![]);
    let (first, second) = (find_text(&output, "p01.jpg").unwrap(), find_text(&output, "p02.jpg").unwrap());
    assert_eq!(second.left() - first.left(), 126., "the usual thumbnail width");
    // Grabbed on the line itself, where the photo area meets the strip.
    let edge = egui::pos2(640., 800. - 150.);
    let to = edge - egui::vec2(0., 100.);
    frame(&mut app, 1280., 0.1, vec![Event::PointerMoved(edge)]);
    frame(&mut app, 1280., 0.12, vec![Event::PointerButton { pos: edge, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }]);
    for step in 1..=5 {
        frame(&mut app, 1280., 0.12 + step as f64 * 0.02, vec![Event::PointerMoved(edge + (to - edge) * (step as f32 / 5.))]);
    }
    frame(&mut app, 1280., 0.3, vec![Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }]);
    let output = frame(&mut app, 1280., 0.35, vec![]);
    assert!((app.settings.preferences.filmstrip_height - 250.).abs() < 2., "saved: {}", app.settings.preferences.filmstrip_height);
    let (first, second) = (find_text(&output, "p01.jpg").unwrap(), find_text(&output, "p02.jpg").unwrap());
    let width = second.left() - first.left();
    assert!((width - (126. + 100. * 1.625)).abs() < 3., "thumbnails grow with the strip: {width}");
    assert_eq!(app.current.as_deref(), Some(Path::new("p00.jpg")), "the drag selects nothing");
}

/// In Compare, clicking the other side's photo in the filmstrip moves the
/// outline to that side and leaves both photos in place; any other photo
/// replaces the active side's.
#[test]
fn compare_filmstrip_click_on_the_other_photo_only_moves_the_outline() {
    let mut app = indexed_folder();
    frame(&mut app, 1280., 0., vec![]);
    press(&mut app, egui::Key::C, Modifiers::NONE, 0.1);
    frame(&mut app, 1280., 0.15, vec![]);
    assert_eq!(compared(&app), Some(("a.jpg".into(), "b.jpg".into())));
    assert_eq!(app.compare_active(), compare::Side::Select);

    app.compare_pick(PathBuf::from("b.jpg"));
    assert_eq!(compared(&app), Some(("a.jpg".into(), "b.jpg".into())), "no swap");
    assert_eq!(app.compare_active(), compare::Side::Candidate);
    app.compare_pick(PathBuf::from("a.jpg"));
    assert_eq!(compared(&app), Some(("a.jpg".into(), "b.jpg".into())));
    assert_eq!(app.compare_active(), compare::Side::Select);

    app.compare_pick(PathBuf::from("b.jpg"));
    app.compare_pick(PathBuf::from("c.jpg"));
    assert_eq!(compared(&app), Some(("a.jpg".into(), "c.jpg".into())), "the active candidate is replaced");
    assert_eq!(app.compare_active(), compare::Side::Candidate);
}

/// A click with modifier keys held, as egui reports them for the frame.
fn click_with(app: &mut PhotoApp, position: Pos2, modifiers: Modifiers, time: f64) -> FullOutput {
    let run = |app: &mut PhotoApp, time: f64, events: Vec<Event>| {
        frame_with(app, 1280., time, modifiers, events)
    };
    run(app, time, vec![Event::PointerMoved(position)]);
    for (step, pressed) in [(0.01, true), (0.02, false)] {
        run(app, time + step, vec![Event::PointerButton { pos: position, button: PointerButton::Primary, pressed, modifiers }]);
    }
    run(app, time + 0.03, vec![])
}

fn strip_folder() -> PhotoApp {
    let mut app = folder_view();
    app.paths = (0..6).map(|i| PathBuf::from(format!("p{i:02}.jpg"))).collect();
    app.visible = app.paths.clone();
    app.current = Some(app.paths[0].clone());
    app
}

/// Where a photo's tile is in the filmstrip: its name sits near the bottom.
fn tile(app: &mut PhotoApp, name: &str, time: f64) -> Pos2 {
    let output = frame(app, 1280., time, vec![]);
    // The name also shows above the strip and, in Compare, under the photos.
    let strip = app.filmstrip_rect.expect("the filmstrip is shown");
    let rect = find_texts(&output, name)
        .into_iter()
        .find(|r| r.top() > strip.top() + 20.)
        .unwrap_or_else(|| panic!("{name} in the strip"));
    rect.center() - egui::vec2(0., 40.)
}

fn selected(app: &PhotoApp) -> Vec<String> {
    names(&app.selection.selected(&app.visible, app.current.as_ref()))
}

/// A rating or flag chosen in a thumbnail's menu goes to every selected
/// photo, and the menu says how many; the keys still rate the photo in view.
#[test]
fn a_rating_from_the_menu_goes_to_the_whole_selection() {
    let mut app = strip_folder();
    frame(&mut app, 1280., 0., vec![]);
    frame(&mut app, 1280., 0.02, vec![]);
    let p02 = tile(&mut app, "p02.jpg", 0.05);
    click(&mut app, 1280., p02, 0.1);
    let p04 = tile(&mut app, "p04.jpg", 0.2);
    click_with(&mut app, p04, Modifiers::SHIFT, 0.3);
    assert_eq!(selected(&app), ["p02.jpg", "p03.jpg", "p04.jpg"]);
    let p03 = tile(&mut app, "p03.jpg", 0.4);
    let menu = right_click(&mut app, p03, 0.5);
    let rating = find_text(&menu, "Rating · 3 photos").expect("the entry names the count");
    frame(&mut app, 1280., 0.6, vec![Event::PointerMoved(rating.center())]);
    frame(&mut app, 1280., 0.62, vec![]);
    let open = frame(&mut app, 1280., 0.64, vec![]);
    let two = find_text(&open, "2 stars").expect("the rating submenu");
    assert!(
        find_texts(&open, "2").into_iter().all(|key| (key.center().y - two.center().y).abs() > 4.),
        "no key beside an entry that rates three photos (the key rates one)"
    );
    click(&mut app, 1280., two.center(), 0.7);
    for photo in ["p02.jpg", "p03.jpg", "p04.jpg"] {
        assert_eq!(app.reviews.rating(Path::new(photo)), 2, "{photo} rated");
    }
    assert_eq!(app.reviews.rating(Path::new("p01.jpg")), 0, "outside the selection");
    // The flag the same way; the tick shows what all of them have.
    let menu = right_click(&mut app, p03, 0.8);
    let flag = find_text(&menu, "Flag · 3 photos").unwrap();
    frame(&mut app, 1280., 0.9, vec![Event::PointerMoved(flag.center())]);
    frame(&mut app, 1280., 0.92, vec![]);
    let open = frame(&mut app, 1280., 0.94, vec![]);
    click(&mut app, 1280., find_text(&open, "Pick").expect("the flag submenu").center(), 1.0);
    for photo in ["p02.jpg", "p03.jpg", "p04.jpg"] {
        assert_eq!(app.reviews.flag(Path::new(photo)), "pick", "{photo} picked");
    }
    // A key rates only the photo in view.
    press(&mut app, egui::Key::Num5, Modifiers::NONE, 1.1);
    let shown = app.current.clone().unwrap();
    assert_eq!(app.reviews.rating(&shown), 5);
    let others = ["p02.jpg", "p03.jpg", "p04.jpg"].iter().filter(|photo| Path::new(photo) != shown).count();
    assert_eq!(["p02.jpg", "p03.jpg", "p04.jpg"].iter().filter(|photo| app.reviews.rating(Path::new(photo)) == 2).count(), others);
}

/// Ctrl+click adds a photo, Shift+click the run from the last clicked one,
/// Ctrl+A and Ctrl+D select all and none, and the arrow keys go back to one
/// photo, as in Lightroom. C compares the active photo with the next selected.
#[test]
fn the_filmstrip_selects_several_photos_with_ctrl_and_shift() {
    let mut app = strip_folder();
    // The strip is laid out over the first frames, as at startup.
    frame(&mut app, 1280., 0., vec![]);
    frame(&mut app, 1280., 0.02, vec![]);
    let p02 = tile(&mut app, "p02.jpg", 0.05);
    click_with(&mut app, p02, CTRL, 0.1);
    assert_eq!(selected(&app), ["p00.jpg", "p02.jpg"]);
    assert_eq!(app.current.as_deref(), Some(Path::new("p02.jpg")), "the added photo is shown");
    let p04 = tile(&mut app, "p04.jpg", 0.2);
    click_with(&mut app, p04, Modifiers::SHIFT, 0.3);
    assert_eq!(selected(&app), ["p02.jpg", "p03.jpg", "p04.jpg"]);
    assert!(!app.focused, "two quick clicks on different photos are no double-click");
    // A right-click inside the selection keeps it for the menu.
    let p03 = tile(&mut app, "p03.jpg", 0.4);
    let menu = right_click(&mut app, p03, 0.5);
    assert!(find_text(&menu, "Move to folder…").is_some() && find_text(&menu, "Copy to folder…").is_some());
    assert_eq!(names(&app.menu_targets), ["p02.jpg", "p03.jpg", "p04.jpg"]);
    // A click elsewhere closes the menu and changes nothing.
    let canvas = app.canvas_rect.center();
    click(&mut app, 1280., canvas, 0.6);
    let closed = frame(&mut app, 1280., 0.65, vec![]);
    assert!(find_text(&closed, "Move to folder…").is_none());
    assert_eq!(selected(&app), ["p02.jpg", "p03.jpg", "p04.jpg"]);

    press(&mut app, egui::Key::A, CTRL, 0.7);
    assert_eq!(selected(&app).len(), 6);
    press(&mut app, egui::Key::D, CTRL, 0.8);
    assert_eq!(selected(&app), ["p04.jpg"]);

    click_with(&mut app, p02, CTRL, 0.9);
    press(&mut app, egui::Key::ArrowRight, Modifiers::NONE, 1.0);
    assert_eq!(selected(&app), ["p03.jpg"], "stepping leaves the multiple selection");

    // Two selected photos open in Compare side by side.
    let p05 = tile(&mut app, "p05.jpg", 1.1);
    click_with(&mut app, p05, CTRL, 1.2);
    let p01 = tile(&mut app, "p01.jpg", 1.3);
    click_with(&mut app, p01, CTRL, 1.4);
    press(&mut app, egui::Key::C, Modifiers::NONE, 1.5);
    assert_eq!(compared(&app), Some(("p01.jpg".into(), "p03.jpg".into())));
}

/// The GPS badge shows on photos with a position once switched on in the
/// ⋯ menu, and the choice is remembered.
#[test]
fn gps_badges_mark_the_photos_with_a_position() {
    fn badges(output: &FullOutput) -> usize {
        fn visit(shape: &egui::Shape) -> usize {
            match shape {
                egui::Shape::Rect(square) if square.rect.size() == Vec2::splat(GPS_BADGE_SIZE) => 1,
                egui::Shape::Vec(shapes) => shapes.iter().map(visit).sum(),
                _ => 0,
            }
        }
        output.shapes.iter().map(|shape| visit(&shape.shape)).sum()
    }
    let mut app = located_folder();
    frame(&mut app, 1280., 0., vec![]);
    assert_eq!(badges(&frame(&mut app, 1280., 0.05, vec![])), 0, "off until switched on");
    app.run_command(Command::GpsMarkers);
    assert!(app.settings.preferences.gps_markers);
    assert!(SettingsStore::load(&app.settings.path).preferences.gps_markers, "remembered");
    assert_eq!(badges(&frame(&mut app, 1280., 0.1, vec![])), 2, "a.jpg and b.jpg have a position, c.jpg none");
    app.run_command(Command::GpsMarkers);
    assert_eq!(badges(&frame(&mut app, 1280., 0.2, vec![])), 0);
}


/// The squares of the thumbnails' position symbols, filled or hollow, in
/// the order they are drawn.
fn badge_squares(output: &FullOutput) -> Vec<Rect> {
    fn visit(shape: &egui::Shape, found: &mut Vec<Rect>) {
        match shape {
            egui::Shape::Rect(square) if square.rect.size() == Vec2::splat(GPS_BADGE_SIZE) => found.push(square.rect),
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| visit(shape, found)),
            _ => {}
        }
    }
    let mut found = Vec::new();
    output.shapes.iter().for_each(|shape| visit(&shape.shape, &mut found));
    found
}

/// With the GPS badges on, a photo without a position that could get one
/// proposed has a hollow pin in the same corner; a click on it opens the
/// location editor with that photo alone and its proposal.
#[test]
fn a_hollow_pin_marks_the_photos_a_position_can_be_proposed_for() {
    let mut app = morning_folder();
    let from = |app: &PhotoApp, photo: &str| app.could_propose(Path::new(photo)).map(|from| names(&from.iter().map(|origin| origin.photo.clone()).collect::<Vec<_>>()));
    frame(&mut app, 1280., 0., vec![]);
    assert!(badge_squares(&frame(&mut app, 1280., 0.05, vec![])).is_empty(), "off until the badges are switched on");
    assert_eq!(from(&app, "a.jpg"), None, "and nothing is worked out");
    app.run_command(Command::GpsMarkers);
    frame(&mut app, 1280., 0.1, vec![]);
    let shown = frame(&mut app, 1280., 0.15, vec![]);
    // c, e and g have a position; a, b and d could get one; f is too far.
    assert_eq!(from(&app, "a.jpg"), Some(vec!["c.jpg".to_owned()]));
    assert_eq!(from(&app, "b.jpg"), Some(vec!["c.jpg".to_owned()]));
    assert_eq!(from(&app, "d.jpg"), Some(vec!["c.jpg".to_owned(), "e.jpg".to_owned()]));
    for photo in ["c.jpg", "e.jpg", "f.jpg", "g.jpg"] {
        assert_eq!(from(&app, photo), None, "{photo}");
    }
    let squares = badge_squares(&shown);
    assert_eq!(squares.len(), 6, "three filled and three hollow pins");
    assert!(waiting(&app).is_empty(), "nothing is proposed by showing them");

    // The time limit decides: with three minutes only b is near enough.
    app.settings.preferences.nearby_minutes = 3;
    assert_eq!(badge_squares(&{
        frame(&mut app, 1280., 0.2, vec![]);
        frame(&mut app, 1280., 0.25, vec![])
    })
    .len(), 4);
    assert_eq!(from(&app, "a.jpg"), None);
    app.settings.preferences.nearby_minutes = 10;
    frame(&mut app, 1280., 0.3, vec![]);

    // With Ctrl held, a click on a hollow pin selects like anywhere else.
    click_with(&mut app, squares[1].center(), CTRL, 0.32);
    assert!(!app.location_editing());
    assert!(waiting(&app).is_empty());
    assert!(selected(&app).contains(&"b.jpg".to_owned()));
    app.selection.clear();

    // A click on a's hollow pin (the first symbol) shows its proposal.
    click(&mut app, 1280., squares[0].center(), 0.4);
    assert!(app.location_editing());
    assert_eq!(app.location_rows_listed(), ["a.jpg"]);
    assert_eq!(waiting(&app), ["a.jpg"]);
    let proposed = frame_showing(&mut app, "From c, 5 min later", 0.6);
    assert!(find_text(&proposed, "taken 5 min later").is_some());
}

/// The filter's "GPS position can be proposed" shows the photos without a
/// position that could get one, also with the thumbnails' symbols off, and
/// follows the time limit and what is applied.
#[test]
fn the_filter_shows_the_photos_a_position_can_be_proposed_for() {
    let mut app = morning_folder();
    frame(&mut app, 1280., 0., vec![]);
    assert!(!app.settings.preferences.gps_markers);
    let current = app.current.clone();
    app.edit_filter(|filter| filter.rules.push(Rule::new("location", crate::filters::PROPOSABLE, vec![])));
    assert_eq!(names(&app.visible), ["a.jpg", "b.jpg", "d.jpg"], "at once, not a frame later");
    assert_eq!(app.current, current, "a.jpg stays the photo shown");
    frame(&mut app, 1280., 0.1, vec![]);
    assert_eq!(names(&app.visible), ["a.jpg", "b.jpg", "d.jpg"]);

    // A shorter time limit leaves fewer: only b is within three minutes.
    app.settings.preferences.nearby_minutes = 3;
    frame(&mut app, 1280., 0.2, vec![]);
    assert_eq!(names(&app.visible), ["b.jpg"]);
    app.settings.preferences.nearby_minutes = 10;
    frame(&mut app, 1280., 0.3, vec![]);
    assert_eq!(names(&app.visible), ["a.jpg", "b.jpg", "d.jpg"]);

    // A proposal that waits keeps its photo in the filter; applied, the
    // photo has a position and leaves.
    let b = app.visible[1].clone();
    app.ask_nearby(vec![b]);
    frame(&mut app, 1280., 0.32, vec![]);
    assert_eq!(waiting(&app), ["b.jpg"]);
    assert_eq!(names(&app.visible), ["a.jpg", "b.jpg", "d.jpg"]);
    assert!(app.apply_positions());
    frame(&mut app, 1280., 0.36, vec![]);
    assert_eq!(names(&app.visible), ["a.jpg", "d.jpg"]);

    // Without the rule nothing is worked out any more.
    app.edit_filter(|filter| filter.rules.clear());
    frame(&mut app, 1280., 0.4, vec![]);
    assert_eq!(app.visible.len(), 7);
    assert_eq!(app.could_count(), 0);
}

/// More photos join the open editor, and proposals are judged from the
/// keyboard and on their rows.
#[test]
fn the_open_editor_takes_more_photos_and_proposals_are_judged_from_the_keyboard() {
    let mut app = morning_folder();
    frame(&mut app, 1280., 0., vec![]);
    let all = app.visible.clone();
    let view = app.folder_view;
    app.open_location_editor(vec![all[0].clone()]);
    frame(&mut app, 1280., 0.1, vec![]);
    assert_eq!(app.location_rows_listed(), ["a.jpg"]);
    assert_eq!(app.folder_view, view, "the main window stays in its view");

    // Asked for again, other photos join the list, which keeps the
    // folder's order; nothing is listed twice.
    app.open_location_editor(vec![all[3].clone(), all[1].clone(), all[0].clone()]);
    assert_eq!(app.location_rows_listed(), ["a.jpg", "b.jpg", "d.jpg"]);

    // All three get a proposal.
    let shown = frame_showing(&mut app, "Propose for all 3", 0.2);
    click(&mut app, 1280., find_text(&shown, "Propose for all 3").unwrap().center(), 0.3);
    assert_eq!(waiting(&app), ["a.jpg", "b.jpg", "d.jpg"]);

    // Backspace leaves the picked row's proposal out and goes on to the
    // next row that has one; Enter takes it after all.
    app.location_pick(all[0].clone());
    press(&mut app, egui::Key::Backspace, Modifiers::NONE, 0.5);
    assert_eq!(waiting(&app), ["b.jpg", "d.jpg"]);
    assert_eq!(app.location_active(), Some(&all[1]));
    press(&mut app, egui::Key::Backspace, Modifiers::NONE, 0.6);
    assert_eq!(waiting(&app), ["d.jpg"]);
    assert_eq!(app.location_active(), Some(&all[3]));
    app.location_pick(all[0].clone());
    press(&mut app, egui::Key::Enter, Modifiers::NONE, 0.7);
    assert_eq!(waiting(&app), ["a.jpg", "d.jpg"]);
    assert_eq!(app.location_active(), Some(&all[1]));

    // The button at the end of a row does the same for that row: b's
    // proposal, left out, shows the check mark that takes it.
    let shown = frame(&mut app, 1280., 0.8, vec![]);
    let check = crate::icons::CHECK.to_string();
    let takes = find_texts(&shown, &check);
    assert_eq!(takes.len(), 1, "one proposal is left out");
    click(&mut app, 1280., takes[0].center(), 0.9);
    assert_eq!(waiting(&app), ["a.jpg", "b.jpg", "d.jpg"]);
}

/// The date a photo was taken is shown with the time of day.
#[test]
fn the_editor_shows_when_a_photo_was_taken_with_the_time() {
    use super::place_list::taken_label;
    let date = crate::lang::date("2026-11-06");
    assert_eq!(taken_label("2026:11:06 13:23:05"), format!("{date}  13:23"));
    assert_eq!(taken_label("2026-11-06T07:05:59"), format!("{date}  07:05"));
    // A date alone stays a date.
    assert_eq!(taken_label("2026:11:06"), date);
    assert_eq!(taken_label("2026:11:06 ab:cd:ef"), date);
}

/// A double-click on a thumbnail still opens the photo view.
#[test]
fn a_double_click_on_a_thumbnail_opens_the_photo_view() {
    let mut app = strip_folder();
    frame(&mut app, 1280., 0., vec![]);
    frame(&mut app, 1280., 0.02, vec![]);
    let p03 = tile(&mut app, "p03.jpg", 0.05);
    click(&mut app, 1280., p03, 0.1);
    assert!(!app.focused);
    click(&mut app, 1280., p03, 0.14);
    assert!(app.focused, "the second quick click on the same photo");
    assert_eq!(app.current.as_deref(), Some(Path::new("p03.jpg")));
}

/// In Compare, a double-click on a thumbnail still opens that photo in the
/// photo view, also when it is the candidate.
#[test]
fn a_double_click_in_compare_opens_that_photo() {
    let mut app = indexed_folder();
    frame(&mut app, 1280., 0., vec![]);
    frame(&mut app, 1280., 0.02, vec![]);
    press(&mut app, egui::Key::C, Modifiers::NONE, 0.05);
    frame(&mut app, 1280., 0.1, vec![]);
    assert_eq!(compared(&app), Some(("a.jpg".into(), "b.jpg".into())));
    let candidate = tile(&mut app, "b.jpg", 0.12);
    click(&mut app, 1280., candidate, 0.2);
    click(&mut app, 1280., candidate, 0.24);
    assert!(!app.comparing() && app.focused);
    assert_eq!(app.current.as_deref(), Some(Path::new("b.jpg")));
}

fn keyword(text: &str) -> Vec<String> {
    text.split('/').map(str::to_owned).collect()
}

/// The folder view with the right panel on its Keywords tab and a small list.
fn keyword_panel() -> PhotoApp {
    let mut app = folder_view();
    app.info = true;
    app.settings.preferences.write_xmp = true;
    for path in ["Bauwerk/Turm", "Bauwerk/Halle", "Wald"] {
        app.kw.list.add(&keyword(path));
    }
    for step in 0..3 {
        frame(&mut app, 1280., step as f64 * 0.05, vec![]);
    }
    let output = frame(&mut app, 1280., 0.2, vec![]);
    let tab = find_text(&output, "Keywords").expect("the Keywords tab");
    click(&mut app, 1280., tab.center(), 0.3);
    assert_eq!(app.side_tab, place::SideTab::Keywords);
    app
}

/// Ctrl+K puts the keyboard into the keyword box, also while the pointer
/// rests on the photo.
#[test]
fn the_keyword_box_takes_the_keyboard_with_the_pointer_on_the_photo() {
    let mut app = keyword_panel();
    let photo = app.canvas_rect.center();
    frame(&mut app, 1280., 0.4, vec![Event::PointerMoved(photo)]);
    frame(&mut app, 1280., 0.45, vec![]);
    app.run_command(Command::Keywords);
    frame(&mut app, 1280., 0.5, vec![]);
    frame(&mut app, 1280., 0.55, vec![]);
    frame(&mut app, 1280., 0.6, vec![Event::Text("Wq".into())]);
    let typed = frame(&mut app, 1280., 0.65, vec![]);
    assert!(find_text(&typed, "Create “Wq”").is_some(), "the box has the text and offers it");
}

fn keywords_of_current(app: &PhotoApp) -> Vec<String> {
    let current = app.current.clone().unwrap();
    app.kw.photos.get(&current).map(|set| set.paths().iter().map(|p| p.join("/")).collect()).unwrap_or_default()
}

#[test]
fn the_keywords_tab_tags_by_ticking_and_by_typing() {
    let mut app = keyword_panel();
    let output = frame(&mut app, 1280., 0.5, vec![]);
    assert!(find_text(&output, "No keywords yet").is_some());
    assert!(find_text(&output, "RATING AND FLAG").is_some(), "the rating row stays under both tabs");
    for name in ["Bauwerk", "Halle", "Turm", "Wald"] {
        assert!(find_text(&output, name).is_some(), "{name} in the tree");
    }

    // A tick gives the keyword; it then shows as a chip above the tree too.
    click(&mut app, 1280., find_text(&output, "Wald").unwrap().center(), 0.6);
    assert_eq!(keywords_of_current(&app), ["Wald"]);
    let output = frame(&mut app, 1280., 0.8, vec![]);
    assert_eq!(find_texts(&output, "Wald").len(), 2);
    assert!(find_text(&output, "No keywords yet").is_none());

    // Typing offers the keywords that fit; Enter takes the first, with its parent.
    let hint = find_text(&output, "Add a keyword…").expect("the entry box");
    click(&mut app, 1280., hint.center(), 0.9);
    let output = type_text(&mut app, "tu", 1.1);
    let output = if find_text(&output, "Bauwerk / Turm").is_some() { output } else { frame(&mut app, 1280., 1.15, vec![]) };
    assert!(find_text(&output, "Bauwerk / Turm").is_some(), "the suggestion");
    press(&mut app, egui::Key::Enter, Modifiers::NONE, 1.2);
    assert_eq!(keywords_of_current(&app), ["Wald", "Bauwerk", "Bauwerk/Turm"]);
    assert!(app.kw_entry_is_empty());

    // A name that is not in the list is offered to be made, below a parent if typed so.
    frame(&mut app, 1280., 1.3, vec![]);
    type_text(&mut app, "Ort / Hafen", 1.4);
    let output = frame(&mut app, 1280., 1.5, vec![]);
    assert!(find_text(&output, "Create “Ort / Hafen”").is_some());
    press(&mut app, egui::Key::Enter, Modifiers::NONE, 1.6);
    assert_eq!(keywords_of_current(&app), ["Wald", "Bauwerk", "Bauwerk/Turm", "Ort", "Ort/Hafen"]);
    assert!(app.kw.list.contains(&keyword("Ort/Hafen")));

    // Ctrl+Z in the (empty) box takes the last keyword back.
    frame(&mut app, 1280., 1.7, vec![]);
    press(&mut app, egui::Key::Z, CTRL, 1.8);
    assert_eq!(keywords_of_current(&app), ["Wald", "Bauwerk", "Bauwerk/Turm"]);

    // The cross on a chip takes the keyword away; a parent takes its children along.
    let output = frame(&mut app, 1280., 2.0, vec![]);
    let chip = find_texts(&output, "Bauwerk").into_iter().min_by(|a, b| a.top().total_cmp(&b.top())).unwrap();
    click(&mut app, 1280., egui::pos2(chip.right() + 8., chip.center().y), 2.1);
    assert_eq!(keywords_of_current(&app), ["Wald"]);
}

#[test]
fn the_keywords_tab_explains_why_it_cannot_change_a_photo() {
    // Saving in the photo files is switched off.
    let mut app = keyword_panel();
    app.settings.preferences.write_xmp = false;
    let output = frame(&mut app, 1280., 0.5, vec![]);
    assert!(find_text_ending(&output, "in the preferences.").is_some(), "the reason is given");
    click(&mut app, 1280., find_text(&output, "Wald").unwrap().center(), 0.6);
    assert!(keywords_of_current(&app).is_empty());
    // A format without a place for keywords.
    let mut app = keyword_panel();
    app.current = Some(PathBuf::from("animation.gif"));
    app.paths = vec![app.current.clone().unwrap()];
    app.visible = app.paths.clone();
    let output = frame(&mut app, 1280., 0.5, vec![]);
    assert!(find_text(&output, "This file format cannot hold keywords").is_some());
    click(&mut app, 1280., find_text(&output, "Wald").unwrap().center(), 0.6);
    assert!(keywords_of_current(&app).is_empty());
}

#[test]
fn a_keyword_on_part_of_the_selection_goes_to_all_of_it_with_one_tick() {
    use crate::keywords::{KeywordSet, Step};
    let mut app = keyword_panel();
    let (first, second) = (app.current.clone().unwrap(), PathBuf::from("second.jpg"));
    app.paths.push(second.clone());
    app.visible = app.paths.clone();
    let mut tagged = KeywordSet::default();
    tagged.add(&keyword("Bauwerk/Turm"));
    app.kw.photos.insert(second.clone(), tagged);
    let active = app.selection.click(&app.visible.clone(), app.current.as_ref(), &second, Click { ctrl: true, shift: false });
    app.current = Some(active);
    assert_eq!(app.keyword_targets().len(), 2);
    let output = frame(&mut app, 1280., 0.5, vec![]);
    assert!(find_text(&output, "For the 2 selected photos").is_some());
    // The tree's row is the lower "Turm"; the upper one is the chip.
    let row = find_texts(&output, "Turm").into_iter().max_by(|a, b| a.top().total_cmp(&b.top())).unwrap();
    click(&mut app, 1280., row.center(), 0.6);
    for photo in [&first, &second] {
        assert!(app.kw.photos[photo].contains(&keyword("Bauwerk/Turm")), "{photo:?}");
    }
    // A second tick takes it from both; the parent stays.
    let output = frame(&mut app, 1280., 0.8, vec![]);
    let row = find_texts(&output, "Turm").into_iter().max_by(|a, b| a.top().total_cmp(&b.top())).unwrap();
    click(&mut app, 1280., row.center(), 0.9);
    for photo in [&first, &second] {
        assert!(!app.kw.photos[photo].contains(&keyword("Bauwerk/Turm")));
        assert!(app.kw.photos[photo].contains(&keyword("Bauwerk")));
    }
    app.change_keywords(vec![Step::Remove(keyword("Bauwerk"))]);
    assert!(app.kw.photos[&first].is_empty() && app.kw.photos[&second].is_empty());
}

/// A selection with a GIF in it: the note says the GIF is left out, and
/// a keyword goes to the other photos only.
#[test]
fn a_keyword_leaves_out_a_selected_photo_whose_format_cannot_hold_it() {
    let mut app = keyword_panel();
    let first = app.current.clone().unwrap();
    let (second, gif) = (PathBuf::from("second.jpg"), PathBuf::from("animation.gif"));
    app.paths.extend([second.clone(), gif.clone()]);
    app.visible = app.paths.clone();
    let shown = app.visible.clone();
    let active = app.selection.click(&shown, app.current.as_ref(), &gif, Click { ctrl: false, shift: true });
    app.current = Some(active);
    assert_eq!(app.keyword_targets().len(), 3);
    let output = frame(&mut app, 1280., 0.5, vec![]);
    assert!(
        find_text(&output, "For 2 of the 3 selected photos\n1 has a file format that cannot hold keywords and is left out").is_some(),
        "the note names what is left out"
    );
    click(&mut app, 1280., find_text(&output, "Wald").unwrap().center(), 0.6);
    for photo in [&first, &second] {
        assert!(app.kw.photos[photo].contains(&keyword("Wald")), "{photo:?}");
    }
    assert!(app.kw.photos.get(&gif).is_none_or(|set| !set.contains(&keyword("Wald"))), "the GIF is left as it is");
}

/// Where a photo's marker is on the map.
/// The map on screen: the location editor's own while it is open (it
/// takes the main window's place in these tests), else the Map view's.
fn shown_map(app: &PhotoApp) -> &map::MapUi {
    if app.place.editor.is_some() { &app.place.map } else { &app.map }
}
fn marker(app: &PhotoApp, name: &str) -> Pos2 {
    let position = app.position_of(Path::new(name)).expect("the photo has a position");
    shown_map(app).view.to_screen(crate::world::project(position.latitude(), position.longitude()), app.canvas_rect)
}

/// The same folder in the photo view, with its filmstrip.
fn in_the_strip() -> PhotoApp {
    let mut app = located_folder();
    app.settings.preferences.write_xmp = true;
    frame(&mut app, 1280., 0., vec![]);
    frame(&mut app, 1280., 0.2, vec![]);
    assert_eq!(app.folder_view, FolderView::Photo);
    app
}

/// The folder with two located photos and one without, on the map, with
/// writing to the photo files allowed.
fn on_the_map() -> PhotoApp {
    let mut app = located_folder();
    app.settings.preferences.write_xmp = true;
    frame(&mut app, 1280., 0., vec![]);
    press(&mut app, egui::Key::M, CTRL | Modifiers::SHIFT, 0.1);
    frame(&mut app, 1280., 0.2, vec![]);
    assert_eq!(app.folder_view, FolderView::Map);
    app
}

/// Press at `from`, move to `to` in steps, let go.
fn drag(app: &mut PhotoApp, from: Pos2, to: Pos2, time: f64) -> FullOutput {
    let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    frame(app, 1280., time, vec![Event::PointerMoved(from)]);
    frame(app, 1280., time + 0.01, vec![button(from, true)]);
    for step in 1..=5 {
        let at = from + (to - from) * (step as f32 / 5.);
        frame(app, 1280., time + 0.01 + step as f64 * 0.02, vec![Event::PointerMoved(at)]);
    }
    frame(app, 1280., time + 0.15, vec![button(to, false)]);
    frame(app, 1280., time + 0.2, vec![])
}

fn waiting(app: &PhotoApp) -> Vec<String> {
    let mut names = names(&app.place.pending.keys().cloned().collect::<Vec<_>>());
    names.sort();
    names
}

/// The location editor's row of a photo: its name in the list, which is
/// the lowest place the name is written.
fn list_row(output: &FullOutput, name: &str) -> Pos2 {
    find_texts(output, name).into_iter().map(|rect| rect.center()).max_by(|a, b| a.y.total_cmp(&b.y)).expect("the photo's row")
}

/// As in digiKam: a photo is dragged from the location editor's list onto
/// the map; the new place waits, shown as such, until Apply writes it or
/// Discard drops it.
#[test]
fn a_photo_dragged_from_the_list_onto_the_map_waits_for_apply() {
    let mut app = on_the_map();
    let photo = PathBuf::from("c.jpg");
    assert_eq!(app.position_of(&photo), None);
    select_all(&mut app);
    press(&mut app, egui::Key::G, CTRL, 0.25);
    assert!(app.location_editing());
    let listed = frame(&mut app, 1280., 0.3, vec![]);
    let to = app.canvas_rect.center() + egui::vec2(120., 90.);
    let dropped = drag(&mut app, list_row(&listed, "c.jpg"), to, 0.4);
    assert_eq!(waiting(&app), ["c.jpg"]);
    let placed = app.position_of(&photo).expect("the dragged photo has a place");
    assert!(marker(&app, "c.jpg").distance(to) < 1.5, "where it was let go");
    assert_eq!(app.stored_position(&photo), None, "nothing is in the index, or the file, yet");
    assert_eq!(app.current.as_deref(), Some(Path::new("a.jpg")), "dragging does not select");
    assert!(find_text(&dropped, "1 position not applied yet").is_some());
    // The bar above the map counts the photos; the map does not say it again.
    assert!(find_text(&dropped, "3 photos").is_some());
    assert!(find_text(&dropped, "3 photos on the map").is_none());

    // Discard: as it was.
    click(&mut app, 1280., find_text(&dropped, "Discard").expect("Discard beside the count").center(), 0.8);
    assert!(waiting(&app).is_empty());
    assert_eq!(app.position_of(&photo), None);
    let after = frame(&mut app, 1280., 1., vec![]);
    assert!(find_text(&after, "1 position not applied yet").is_none(), "nothing waits");

    // Again, and Apply: the index has the position (the files are not
    // written in tests).
    let listed = frame(&mut app, 1280., 1.1, vec![]);
    let dropped = drag(&mut app, list_row(&listed, "c.jpg"), to, 1.2);
    let placed_again = app.position_of(&photo).unwrap();
    assert_eq!(placed_again, placed);
    click(&mut app, 1280., find_text(&dropped, "Apply").expect("Apply beside the count").center(), 1.6);
    assert!(waiting(&app).is_empty());
    assert_eq!(app.stored_position(&photo), Some(placed));
    assert_eq!(app.message, "1 position applied");
}

/// The names of the photos of the place opened on the map.
fn opened(app: &PhotoApp) -> Vec<String> {
    app.map.open.as_ref().map(|open| names(&open.photos)).unwrap_or_default()
}

/// A click on a group opens its photos in the panel beside the map, and the
/// map stays. PageUp and PageDown step from place to place in the order the
/// photos were taken. Enter shows the photo alone; Esc steps back: to the
/// map, then the place closes, then the map itself.
#[test]
fn a_click_on_the_map_opens_a_place_beside_it() {
    let mut app = on_the_map();
    let first = frame_showing(&mut app, "2 photos in 2 places", 0.3);
    for text in ["In view", "2 photos in 2 places", "Click a group or a place to open it"] {
        assert!(find_text(&first, text).is_some(), "{text} in the panel");
    }
    assert!(app.filmstrip_rect.is_none(), "the panel takes the filmstrip's place");
    let view = shown_map(&app).view;
    let a = marker(&app, "a.jpg");
    click(&mut app, 1280., a, 0.4);
    let open = frame(&mut app, 1280., 0.5, vec![]);
    assert_eq!(shown_map(&app).view, view, "the map stays");
    assert_eq!(opened(&app), ["a.jpg"]);
    assert_eq!(app.current.as_deref(), Some(Path::new("a.jpg")));
    // b.jpg was taken first: a.jpg's is the second of two places.
    assert!(find_text(&open, "2 of 2").is_some());

    press(&mut app, egui::Key::PageUp, Modifiers::NONE, 0.6);
    assert_eq!(opened(&app), ["b.jpg"]);
    assert_eq!(app.current.as_deref(), Some(Path::new("b.jpg")));
    assert!(find_text(&frame(&mut app, 1280., 0.7, vec![]), "1 of 2").is_some());
    press(&mut app, egui::Key::PageDown, Modifiers::NONE, 0.8);
    assert_eq!(app.current.as_deref(), Some(Path::new("a.jpg")));
    press(&mut app, egui::Key::PageDown, Modifiers::NONE, 0.85);
    assert_eq!(app.current.as_deref(), Some(Path::new("a.jpg")), "the last place stays");

    press(&mut app, egui::Key::Enter, Modifiers::NONE, 0.9);
    assert!(app.focused && app.folder_view == FolderView::Photo, "the photo alone");
    press(&mut app, egui::Key::Escape, Modifiers::NONE, 1.);
    assert_eq!(app.folder_view, FolderView::Map);
    assert!(!app.focused);
    assert_eq!(opened(&app), ["a.jpg"], "back on the map, the place still open");
    press(&mut app, egui::Key::Escape, Modifiers::NONE, 1.1);
    assert!(opened(&app).is_empty());
    assert_eq!(app.folder_view, FolderView::Map);
    press(&mut app, egui::Key::Escape, Modifiers::NONE, 1.2);
    assert_eq!(app.folder_view, app.home);
}

/// Further out the two photos are one group. A click opens both, in the
/// order taken, at the group's own photo; the arrows, Home and End step
/// through them only, and a thumbnail shows its photo large. A
/// double-click comes closer, until the two part. The photo alone, opened
/// from the panel, goes back to the map.
#[test]
fn a_group_opens_with_all_its_photos() {
    let mut app = on_the_map();
    let canvas = app.canvas_rect;
    app.map.view.zoom_at(1. / 256., canvas.center(), canvas);
    frame(&mut app, 1280., 0.3, vec![]);
    let group = marker(&app, "a.jpg");
    assert!(group.distance(marker(&app, "b.jpg")) < 2., "one marker for both");
    click(&mut app, 1280., group, 0.4);
    let open = frame(&mut app, 1280., 0.5, vec![]);
    assert_eq!(opened(&app), ["b.jpg", "a.jpg"], "in the order taken");
    // The shown photo is one of them: it stays.
    assert_eq!(app.current.as_deref(), Some(Path::new("a.jpg")));
    assert!(find_text(&open, "2 of 2").is_some(), "which photo of the place");

    press(&mut app, egui::Key::ArrowRight, Modifiers::NONE, 0.6);
    assert_eq!(app.current.as_deref(), Some(Path::new("a.jpg")), "the last of the place; b.jpg and c.jpg are not after it");
    press(&mut app, egui::Key::ArrowLeft, Modifiers::NONE, 0.65);
    assert_eq!(app.current.as_deref(), Some(Path::new("b.jpg")));
    press(&mut app, egui::Key::End, Modifiers::NONE, 0.7);
    assert_eq!(app.current.as_deref(), Some(Path::new("a.jpg")));
    press(&mut app, egui::Key::Home, Modifiers::NONE, 0.75);
    assert_eq!(app.current.as_deref(), Some(Path::new("b.jpg")));
    // The other thumbnail: its name is written once, under it. Pointed
    // at, its spot is marked on the map; then a click shows it large.
    let tiles = frame(&mut app, 1280., 0.8, vec![]);
    let thumb = find_text(&tiles, "a.jpg").expect("a.jpg's thumbnail").center();
    frame(&mut app, 1280., 0.82, vec![Event::PointerMoved(thumb)]);
    assert!(matches!(&app.map.pointed, Some(map::Pointed::Photo(photo)) if photo == Path::new("a.jpg")));
    click(&mut app, 1280., thumb, 0.85);
    assert_eq!(app.current.as_deref(), Some(Path::new("a.jpg")));
    // The pointer on the group's marker: the panel knows which.
    frame(&mut app, 1280., 0.9, vec![Event::PointerMoved(group)]);
    frame(&mut app, 1280., 0.92, vec![]);
    assert!(app.map.hovered_group.is_some());
    assert!(app.map.pointed.is_none(), "nothing in the panel is pointed at");

    // A double-click on the group comes closer, until they part.
    let level = shown_map(&app).view.level();
    click(&mut app, 1280., group, 1.);
    click(&mut app, 1280., group, 1.04);
    frame(&mut app, 1280., 1.3, vec![]);
    assert!(shown_map(&app).view.level() > level + 4., "closer: {} from {level}", shown_map(&app).view.level());
    assert!(marker(&app, "a.jpg").distance(marker(&app, "b.jpg")) > 40., "the two part");

    // A double-click on a thumbnail: the photo alone; Esc returns to the map.
    let tiles = frame(&mut app, 1280., 1.4, vec![]);
    let thumb = find_text(&tiles, "b.jpg").expect("b.jpg's thumbnail").center();
    click(&mut app, 1280., thumb, 1.5);
    click(&mut app, 1280., thumb, 1.54);
    assert!(app.focused);
    assert_eq!(app.current.as_deref(), Some(Path::new("b.jpg")));
    press(&mut app, egui::Key::Escape, Modifiers::NONE, 1.7);
    assert_eq!(app.folder_view, FolderView::Map);
    assert_eq!(opened(&app), ["b.jpg", "a.jpg"]);
}

/// The open place of both photos, the group further out.
fn both_opened() -> PhotoApp {
    let mut app = on_the_map();
    let canvas = app.canvas_rect;
    app.map.view.zoom_at(1. / 256., canvas.center(), canvas);
    frame(&mut app, 1280., 0.3, vec![]);
    let group = marker(&app, "a.jpg");
    click(&mut app, 1280., group, 0.4);
    assert_eq!(opened(&app), ["b.jpg", "a.jpg"]);
    app
}

/// A rating or flag that moves on goes to the next photo of the open
/// place, not of the folder, and at the place's end the photo stays. A
/// photo the filter then hides leaves the place too.
#[test]
fn a_rating_that_moves_on_stays_in_the_place() {
    let mut app = both_opened();
    app.set_filter(PhotoFilter::with(vec![rule("flag", "is", &["none"])]));
    press(&mut app, egui::Key::Home, Modifiers::NONE, 0.5);
    assert_eq!(app.current.as_deref(), Some(Path::new("b.jpg")));
    // In the folder c.jpg follows b.jpg; in the place, a.jpg.
    press(&mut app, egui::Key::X, Modifiers::SHIFT, 0.6);
    assert_eq!(app.reviews.flag(Path::new("b.jpg")), "reject");
    assert_eq!(app.current.as_deref(), Some(Path::new("a.jpg")));
    let shown = frame(&mut app, 1280., 0.7, vec![]);
    assert_eq!(opened(&app), ["a.jpg"], "hidden by the filter, b.jpg left the place");
    assert!(find_text(&shown, "1 of 1").is_some());
    press(&mut app, egui::Key::Num3, Modifiers::SHIFT, 0.8);
    assert_eq!(app.reviews.rating(Path::new("a.jpg")), 3);
    assert_eq!(app.current.as_deref(), Some(Path::new("a.jpg")), "the last of the place stays");
}

/// A photo picked elsewhere, here in the grid, closes the open place once
/// the map shows again, so that the map can show where that photo is.
#[test]
fn a_photo_picked_elsewhere_closes_the_open_place() {
    let mut app = both_opened();
    press(&mut app, egui::Key::G, Modifiers::NONE, 0.5);
    assert_eq!(app.folder_view, FolderView::Grid);
    app.select(PathBuf::from("c.jpg"));
    frame(&mut app, 1280., 0.6, vec![]);
    assert_eq!(opened(&app), ["b.jpg", "a.jpg"], "kept while the map is not shown");
    press(&mut app, egui::Key::M, CTRL | Modifiers::SHIFT, 0.7);
    let shown = frame_showing(&mut app, "In view", 0.8);
    assert!(app.map.open.is_none());
    assert_eq!(app.current.as_deref(), Some(Path::new("c.jpg")));
    assert!(find_text(&shown, "In view").is_some());
}

/// A photo whose position is taken away leaves the open place. When it was
/// the one shown large, the place shows its neighbour; with none left, the
/// place closes.
#[test]
fn photos_that_leave_the_map_leave_the_open_place() {
    let mut app = both_opened();
    assert_eq!(app.current.as_deref(), Some(Path::new("a.jpg")));
    app.place(&[PathBuf::from("a.jpg")], None);
    frame(&mut app, 1280., 0.5, vec![]);
    assert_eq!(opened(&app), ["b.jpg"]);
    assert_eq!(app.current.as_deref(), Some(Path::new("b.jpg")), "the one before it");
    app.place(&[PathBuf::from("b.jpg")], None);
    let shown = frame_showing(&mut app, "In view", 0.6);
    assert!(app.map.open.is_none(), "none left");
    assert!(find_text(&shown, "In view").is_some());
}

/// Outside the location editor a drag always moves the map, also one
/// that starts on a marker. In the editor a photo is dragged on the map to
/// correct its place. It loses its altitude, which belonged to the old
/// place; the map itself does not move.
#[test]
fn a_marker_dragged_in_the_editor_moves_its_photo() {
    let mut app = on_the_map();
    let photo = PathBuf::from("a.jpg");
    app.metadata.get_mut(&photo).unwrap().insert("altitude".into(), "35.0 m".into());
    let before = app.stored_position(&photo).unwrap();
    assert_eq!(before.altitude(), Some(35.));
    let view = shown_map(&app).view;
    let from = marker(&app, "a.jpg");
    drag(&mut app, from, from + egui::vec2(-140., 70.), 0.3);
    assert_ne!(shown_map(&app).view, view, "on the map, the map moves");
    assert!(waiting(&app).is_empty(), "and no photo");

    press(&mut app, egui::Key::G, CTRL, 0.6);
    assert!(app.location_editing());
    frame(&mut app, 1280., 0.7, vec![]);
    frame(&mut app, 1280., 0.8, vec![]);
    let other = app.position_of(Path::new("b.jpg"));
    let view = shown_map(&app).view;
    let from = marker(&app, "a.jpg");
    let to = from + egui::vec2(-140., 70.);
    let moved = drag(&mut app, from, to, 0.9);
    assert_eq!(shown_map(&app).view, view, "the map stays; the photo moves");
    assert_eq!(waiting(&app), ["a.jpg"]);
    let after = app.position_of(&photo).unwrap();
    assert!(marker(&app, "a.jpg").distance(to) < 1.5);
    assert!(after.latitude() < before.latitude() && after.longitude() < before.longitude(), "south-west of where it was");
    assert_eq!(after.altitude(), None);
    assert_eq!(app.position_of(Path::new("b.jpg")), other);
    assert!(find_text(&moved, "1 position not applied yet").is_some());

    // Dragging the map beside the markers still moves the map.
    let empty = app.canvas_rect.center() + egui::vec2(0., 150.);
    drag(&mut app, empty, empty + egui::vec2(60., 0.), 1.5);
    assert_ne!(shown_map(&app).view, view);
    assert_eq!(waiting(&app), ["a.jpg"]);
}

/// Place… with photos that have no position: the editor's map shows where
/// the other photos are, as dots that stay where they are.
#[test]
fn the_editor_shows_the_other_photos_to_find_ones_way() {
    let mut app = on_the_map();
    let status = frame_showing(&mut app, "Place…", 0.3);
    click(&mut app, 1280., find_text(&status, "Place…").expect("Place… in the status line").center(), 0.4);
    assert!(app.location_editing());
    assert_eq!(app.location_rows_listed(), ["c.jpg"]);
    frame(&mut app, 1280., 0.5, vec![]);
    frame(&mut app, 1280., 0.6, vec![]);
    // The view went to the two others, not to the whole world.
    assert!(shown_map(&app).view.level() > 10., "level {}", shown_map(&app).view.level());
    assert!(app.canvas_rect.contains(marker(&app, "a.jpg")) && app.canvas_rect.contains(marker(&app, "b.jpg")));
    // A drag on one of them moves the map, not the photo.
    let view = shown_map(&app).view;
    let from = marker(&app, "a.jpg");
    drag(&mut app, from, from + egui::vec2(-100., 40.), 0.7);
    assert_ne!(shown_map(&app).view, view);
    assert!(waiting(&app).is_empty());
}

/// As in Lightroom: I steps through two sets of lines over the photo and
/// none; the information panel is on Ctrl+I. A line the photo has nothing
/// for is left out.
#[test]
fn i_steps_through_the_info_overlay_and_ctrl_i_opens_the_panel() {
    let mut app = indexed_folder();
    {
        let data = app.metadata.get_mut(Path::new("a.jpg")).unwrap();
        for (key, value) in [("exposure", "1/640 s"), ("aperture", "f/6.3"), ("focal_length", "600.0 mm"), ("lens", "FE 200-600mm F5.6-6.3 G OSS"), ("dimensions", "8172 × 5448")] {
            data.insert(key.into(), value.into());
        }
    }
    app.current = Some(PathBuf::from("a.jpg"));
    app.show_home(FolderView::Photo);
    frame(&mut app, 1280., 0., vec![]);
    assert!(app.overlay_lines().is_empty(), "nothing is shown until I is pressed");
    let panel = app.info;
    press(&mut app, egui::Key::I, Modifiers::NONE, 0.1);
    assert_eq!(app.info, panel, "I no longer opens or closes the panel");
    assert_eq!(app.overlay_lines(), ["a.jpg", "2026-11-10  09:00", "8172 × 5448"]);
    let shown = frame(&mut app, 1280., 0.2, vec![]);
    let name = find_texts(&shown, "a.jpg").into_iter().map(|rect| rect.height()).fold(0., f32::max);
    assert!(name > 12., "the first line is drawn large over the photo");
    assert!(find_text(&shown, "8172 × 5448").unwrap().left() < 100., "in the top left corner");

    press(&mut app, egui::Key::I, Modifiers::NONE, 0.3);
    assert_eq!(app.overlay_lines(), ["1/640 s at f/6.3, ISO 800", "600 mm (FE 200-600mm F5.6-6.3 G OSS)", "SONY ILCE-7M3"]);
    // Another photo has less to say: its lines close up.
    app.current = Some(PathBuf::from("c.jpg"));
    assert_eq!(app.overlay_lines(), ["ISO 100", "NIKON D850"]);
    // The other corner, and other lines, from the preferences.
    app.settings.preferences.overlay.right = true;
    app.settings.preferences.overlay.sets[1] = ["camera", "none", "iso"].map(str::to_owned);
    let right = frame(&mut app, 1280., 0.4, vec![]);
    assert_eq!(app.overlay_lines(), ["NIKON D850", "ISO 100"]);
    assert!(find_text(&right, "ISO 100").unwrap().right() > app.canvas_rect.right() - 40.);

    press(&mut app, egui::Key::I, Modifiers::NONE, 0.5);
    assert!(app.overlay_lines().is_empty() && app.settings.preferences.overlay.shown == 0);
    press(&mut app, egui::Key::I, CTRL, 0.6);
    assert_ne!(app.info, panel, "Ctrl+I opens and closes the information panel");
}

/// Every line the preferences offer shows what the photo has for it, a long
/// one ends at the photo's edge, and in the focused view the lines keep
/// clear of the pinned toolbar.
#[test]
fn every_overlay_line_shows_and_keeps_clear_of_the_pinned_toolbar() {
    let mut app = viewer();
    let path = app.current.clone().unwrap();
    let long = "harbour, evening, ".repeat(40).trim().to_owned();
    app.information_cache.insert(
        path.clone(),
        Ok(Metadata::from(
            [
                ("captured_at", "2026:06:03 07:15:00"), ("dimensions", "6000 × 4000"), ("file_size", "9.3 MB"), ("exposure", "1/250 s"),
                ("aperture", "f/2.8"), ("iso", "800"), ("focal_length", "24.0 mm"), ("lens", "FE 24-70mm F2.8 GM"),
                ("camera", "SONY ILCE-7M4"), ("keywords", long.as_str()), ("title", "Afternoon"), ("description", "The quay at low tide"),
                ("latitude", "63.4186"), ("longitude", "-19.006"),
            ]
            .map(|(key, value)| (key.to_owned(), value.to_owned())),
        )),
    );
    app.settings.preferences.overlay.shown = 1;
    for item in crate::persistence::OVERLAY_ITEMS {
        app.settings.preferences.overlay.sets[0] = [item, "none", "none"].map(str::to_owned);
        let lines = app.overlay_lines();
        match item {
            "none" | "folder" => assert!(lines.is_empty(), "{item}: {lines:?}"),
            _ => assert!(lines.len() == 1 && !lines[0].trim().is_empty(), "{item}: {lines:?}"),
        }
        assert!(!crate::lang::t(&format!("overlay.item.{item}")).starts_with("overlay."), "{item} has a name");
    }
    app.settings.preferences.overlay.sets[0] = ["position", "none", "none"].map(str::to_owned);
    assert!(app.overlay_lines()[0].starts_with("63.4186"), "{:?}", app.overlay_lines());

    // The focused view, its toolbar pinned, in a narrow window: the toolbar
    // takes the top of the photo, the lines start below it.
    app.settings.preferences.show_ribbon = true;
    app.settings.preferences.overlay.sets[0] = ["file_name", "keywords", "camera"].map(str::to_owned);
    frame(&mut app, 700., 0., vec![]);
    frame(&mut app, 700., 0.1, vec![]);
    let shown = frame(&mut app, 700., 0.2, vec![]);
    let toolbar = app.chrome_rect.expect("the pinned toolbar shows");
    let camera = find_texts(&shown, "SONY ILCE-7M4").into_iter().fold(Rect::NOTHING, |all, rect| all.union(rect));
    assert!(camera.top() > toolbar.bottom(), "{camera:?} below {toolbar:?}");
    let keywords = find_texts(&shown, &long).into_iter().fold(Rect::NOTHING, |all, rect| all.union(rect));
    assert!(keywords.is_positive() && keywords.right() <= app.canvas_rect.right(), "a long line ends at the edge: {keywords:?}");
    // At the right, a long line still starts inside the photo.
    app.settings.preferences.overlay.right = true;
    let shown = frame(&mut app, 700., 0.3, vec![]);
    let keywords = find_texts(&shown, &long).into_iter().fold(Rect::NOTHING, |all, rect| all.union(rect));
    assert!(keywords.left() >= app.canvas_rect.left() && keywords.right() <= app.canvas_rect.right(), "{keywords:?}");
    // Another picture: the colour wheel is worked out again.
    assert!(app.scope.is_none());
}

/// The information panel draws the histogram or, switched over, the colour
/// wheel; the choice is kept.
#[test]
fn the_information_panel_switches_between_histogram_and_colour_wheel() {
    let mut app = folder_view();
    app.info = true;
    frame_showing(&mut app, "Color wheel", 0.);
    assert_eq!(app.settings.preferences.tones, "histogram");
    // The panel settles once the photo's details have come (or failed).
    frame(&mut app, 1280., 0.3, vec![]);
    let panel = frame(&mut app, 1280., 0.4, vec![]);
    click(&mut app, 1280., find_text(&panel, "Color wheel").unwrap().center(), 0.5);
    assert_eq!(app.settings.preferences.tones, "wheel");
    let wheel = frame(&mut app, 1280., 0.7, vec![]);
    assert!(app.scope.is_some(), "the wheel is worked out when it is on screen");
    click(&mut app, 1280., find_texts(&wheel, "Histogram").last().unwrap().center(), 0.8);
    assert_eq!(app.settings.preferences.tones, "histogram");
}

/// As in digiKam: Ctrl+G opens the map with a list of photos below it. The
/// list says which photos have a position; a click on a row takes the map
/// there; rows are dragged onto the map; nothing is written before Apply,
/// and closing asks about what waits.
#[test]
fn the_location_editor_lists_photos_goes_to_their_place_and_waits_for_apply() {
    let mut app = located_folder();
    app.settings.preferences.write_xmp = true;
    app.settings.preferences.map_layer = "builtin".into();
    let name = |name: &str| PathBuf::from(name);
    frame(&mut app, 1280., 0., vec![]);
    // One marked photo is listed alone.
    press(&mut app, egui::Key::G, CTRL, 0.05);
    assert!(app.location_editing());
    assert_eq!(app.location_rows_listed(), ["a.jpg"]);
    assert_eq!(app.location_active(), Some(&name("a.jpg")));
    app.close_location_editor();
    assert!(!app.location_editing());
    // All the photos selected: all of them are listed, the shown one picked.
    select_all(&mut app);
    press(&mut app, egui::Key::G, CTRL, 0.1);
    assert!(app.location_editing());
    assert_eq!(app.location_rows_listed(), ["a.jpg", "b.jpg", "c.jpg"]);
    assert_eq!(app.location_active(), Some(&name("a.jpg")));
    let shown = frame_showing(&mut app, "No position", 0.3);
    for text in ["File name", "Date taken", "Status", "64.146600", "64.150000", "3 photos", "1 without a position", "Apply", "Close", "Latitude"] {
        assert!(find_text(&shown, text).is_some(), "{text} in the editor");
    }
    assert!(app.filmstrip_rect.is_none(), "the list takes the filmstrip's place");

    // A click on a row: the map goes to its place. The shown photo stays.
    let row = |output: &FullOutput, name: &str| find_texts(output, name).into_iter().map(|rect| rect.center()).max_by(|a, b| a.y.total_cmp(&b.y)).unwrap();
    click(&mut app, 1280., row(&shown, "b.jpg"), 0.5);
    frame(&mut app, 1280., 0.7, vec![]);
    assert_eq!(app.location_active(), Some(&name("b.jpg")));
    assert_eq!(app.current, Some(name("a.jpg")));
    let there = crate::world::project(64.15, -21.94);
    assert!((shown_map(&app).view.center[0] - there[0]).abs() < 1e-6 && (shown_map(&app).view.center[1] - there[1]).abs() < 1e-6, "{:?}", shown_map(&app).view.center);

    // Up and Down walk the list; Ctrl+click picks rows together.
    press(&mut app, egui::Key::ArrowDown, Modifiers::NONE, 0.8);
    assert_eq!(app.location_active(), Some(&name("c.jpg")));
    let listed = frame(&mut app, 1280., 0.9, vec![]);
    click_with(&mut app, row(&listed, "b.jpg"), CTRL, 1.);
    assert_eq!(app.place_targets(), [name("b.jpg"), name("c.jpg")]);

    // A row dragged onto the map takes the picked rows along; they wait.
    let listed = frame_with(&mut app, 1280., 1.2, Modifiers::NONE, vec![]);
    let onto = app.canvas_rect.center() + egui::vec2(-120., 60.);
    drag(&mut app, row(&listed, "c.jpg"), onto, 1.3);
    assert_eq!(waiting(&app), ["b.jpg", "c.jpg"]);
    let changed = frame(&mut app, 1280., 1.8, vec![]);
    assert!(find_text(&changed, "Changed, not applied").is_some());
    assert!(find_text(&changed, "2 positions not applied yet").is_some());
    assert!(find_text(&changed, "No position").is_none());

    // Escape asks before leaving; Discard puts everything back.
    press(&mut app, egui::Key::Escape, Modifiers::NONE, 1.9);
    assert_eq!(app.place.ask, Some(place::After::Leave));
    assert!(app.location_editing());
    app.answer_positions(false, place::After::Leave);
    frame(&mut app, 1280., 2.1, vec![]);
    assert!(!app.location_editing() && app.folder_view == app.home && waiting(&app).is_empty());

    // Several selected photos are the list, and only they are on the map.
    let shown = app.visible.clone();
    // A plain click ends the selection of all the photos from before.
    app.selection.clear();
    app.select(shown[0].clone());
    app.selection.click(&shown, Some(&shown[0]), &shown[2], Click { ctrl: true, shift: false });
    press(&mut app, egui::Key::G, CTRL, 2.2);
    assert_eq!(app.location_rows_listed(), ["a.jpg", "c.jpg"]);
    let listed = frame_showing(&mut app, "1 without a position", 2.4);
    assert!(find_text(&listed, "2 photos").is_some());
    assert!(find_text(&listed, "1 of 2 photos on the map").is_none());
    // Close, with nothing waiting, leaves at once.
    click(&mut app, 1280., find_text(&listed, "Close").unwrap().center(), 2.6);
    frame(&mut app, 1280., 2.8, vec![]);
    assert!(!app.location_editing() && app.place.ask.is_none());
}

/// The Location tab shows the position, takes one that is typed (also as a
/// pair in the first field) and says when the text is none.
#[test]
fn the_location_tab_shows_and_takes_a_position() {
    let mut app = located_folder();
    app.info = true;
    app.settings.preferences.write_xmp = true;
    app.metadata.get_mut(Path::new("a.jpg")).unwrap().insert("altitude".into(), "35.0 m".into());
    frame(&mut app, 1280., 0., vec![]);
    app.side_tab = place::SideTab::Location;
    let shown = frame_showing(&mut app, "64.146600", 0.2);
    for text in ["Latitude", "Longitude", "Altitude", "64.146600", "-21.942600", "35.0", "RATING AND FLAG"] {
        assert!(find_text(&shown, text).is_some(), "{text} in the tab");
    }
    assert!(find_text(&shown, "Apply").is_none());

    let photo = PathBuf::from("a.jpg");
    let at = |latitude, longitude| crate::gps::Position::new(latitude, longitude).unwrap();
    app.type_position("52.5165", "13.3777", "63");
    assert_eq!(app.position_of(&photo), Some(at(52.5165, 13.3777).with_altitude(Some(63.))));
    let typed = frame_showing(&mut app, "52.516500", 0.4);
    assert!(find_text(&typed, "1 position not applied yet").is_some());
    assert!(find_text(&typed, "Apply").is_some() && find_text(&typed, "Discard").is_some());

    // Hemisphere letters, and no altitude.
    app.type_position("33.8568 S", "151.2153 E", "");
    assert_eq!(app.position_of(&photo), Some(at(-33.8568, 151.2153)));
    // A pair pasted into the first field.
    app.type_position("48.85837, 2.294481", "", "");
    assert_eq!(app.position_of(&photo), Some(at(48.85837, 2.294481)));
    // No position: said so, and nothing changes.
    for (latitude, longitude, altitude) in [("north", "8", ""), ("95", "8", ""), ("52", "", ""), ("52", "8", "high")] {
        app.type_position(latitude, longitude, altitude);
        assert!(app.position_typed_wrongly(), "{latitude} / {longitude} / {altitude}");
        assert_eq!(app.position_of(&photo), Some(at(48.85837, 2.294481)));
    }
    let wrong = frame(&mut app, 1280., 0.6, vec![]);
    assert!(find_text_ending(&wrong, "13° 22' 40\" E.").is_some(), "the examples are shown");
    // Emptied fields take nothing away.
    app.type_position("", "", "");
    assert!(!app.position_typed_wrongly());
    assert_eq!(app.position_of(&photo), Some(at(48.85837, 2.294481)));
    // Typing the file's own position again: nothing waits any more.
    app.type_position("64.1466", "-21.9426", "35");
    assert!(waiting(&app).is_empty());

    // Remove takes the position away, once applied.
    let tab = frame(&mut app, 1280., 0.8, vec![]);
    click(&mut app, 1280., find_text(&tab, "Remove").expect("Remove in the tab").center(), 0.9);
    assert_eq!(app.place.pending.get(&photo), Some(&None));
    let removed = frame(&mut app, 1280., 1.1, vec![]);
    assert!(find_text(&removed, "No position").is_some(), "the fields are empty");
    click(&mut app, 1280., find_text(&removed, "Apply").unwrap().center(), 1.2);
    assert!(waiting(&app).is_empty());
    assert_eq!(app.stored_position(&photo), None);
    assert!(!app.metadata[&photo].contains_key("altitude"));
}

/// The panel keeps its width, whichever tab it shows: buttons that do not fit
/// go to a second row. (On Windows they make it wider.)
#[cfg(not(windows))]
#[test]
fn the_location_tab_leaves_the_panel_as_wide_as_it_was() {
    let mut app = in_the_strip();
    app.info = true;
    for (step, tab) in [place::SideTab::Information, place::SideTab::Keywords, place::SideTab::Location, place::SideTab::Information].into_iter().enumerate() {
        app.side_tab = tab;
        for drawing in 0..4 {
            frame(&mut app, 1280., 0.3 + step as f64 * 0.1 + drawing as f64 * 0.01, vec![]);
        }
        let width = 1280. - app.canvas_rect.right();
        assert!((width - 340.).abs() < 1., "{tab:?}: {width}");
    }
    app.side_tab = place::SideTab::Location;
    let output = frame(&mut app, 1280., 1., vec![]);
    let [copy, propose, edit] = ["Copy", "Propose", "Edit on the map…"].map(|name| find_text(&output, name).expect(name));
    assert!((copy.center().y - propose.center().y).abs() < 1. && edit.top() > copy.bottom(), "{copy:?} {propose:?} {edit:?}");
    assert!(edit.left() < copy.right() && propose.right() < 1280. - 19., "from the left again: {edit:?}");
}

/// Several selected photos: their position if they share one, and a typed
/// position for all of them.
#[test]
fn the_location_tab_works_on_the_selection() {
    let mut app = located_folder();
    app.info = true;
    app.settings.preferences.write_xmp = true;
    app.side_tab = place::SideTab::Location;
    frame(&mut app, 1280., 0., vec![]);
    press(&mut app, egui::Key::A, CTRL, 0.1);
    let all = frame_showing(&mut app, "For the 3 selected photos", 0.2);
    assert!(find_text(&all, "Different positions").is_some());
    app.type_position("52.5165", "13.3777", "");
    assert_eq!(waiting(&app), ["a.jpg", "b.jpg", "c.jpg"]);
    let same = frame_showing(&mut app, "52.516500", 0.4);
    assert!(find_text(&same, "3 positions not applied yet").is_some());

    // With writing to the photo files switched off, nothing can be placed.
    app.discard_positions();
    app.settings.preferences.write_xmp = false;
    app.type_position("52.5165", "13.3777", "");
    assert!(waiting(&app).is_empty());
    let off = frame(&mut app, 1280., 0.6, vec![]);
    assert!(find_text_ending(&off, "in the preferences.").is_some(), "the tab says how to switch it on");
}

/// The map's status line counts the photos without a position, and Place…
/// opens the location editor with them. Placed and applied, they leave the
/// count, and closing the editor goes back to the map.
#[test]
fn placed_photos_leave_the_photos_without_a_position() {
    let mut app = on_the_map();
    let shown = frame(&mut app, 1280., 0.3, vec![]);
    assert!(find_text(&shown, "2 of 3 photos on the map").is_some());
    assert!(find_text(&shown, "1 without a position").is_some());
    click(&mut app, 1280., find_text(&shown, "Place…").expect("Place… in the status line").center(), 0.4);
    assert!(app.location_editing(), "Place… opens the location editor");
    assert_eq!(app.location_active().map(PathBuf::as_path), Some(Path::new("c.jpg")), "at the photo to place");
    let canvas = app.canvas_rect;
    assert_eq!(app.drop_on_map(&[PathBuf::from("c.jpg")], canvas.center(), canvas), 1);
    let waits = frame(&mut app, 1280., 0.6, vec![]);
    click(&mut app, 1280., find_text(&waits, "Apply").unwrap().center(), 0.7);
    for step in 0..3 {
        frame(&mut app, 1280., 0.9 + step as f64 * 0.05, vec![]);
    }
    assert!(app.stored_position(Path::new("c.jpg")).is_some());
    app.close_location_editor();
    let all = frame(&mut app, 1280., 1.5, vec![]);
    assert_eq!(app.folder_view, FolderView::Map, "back on the map it was opened from");
    assert!(find_text(&all, "3 photos on the map").is_some());
    assert!(find_text(&all, "Place…").is_none(), "no photo is left to place");
}

/// A morning with one camera, whose first photos after switching on have no
/// position: a and b before c, which has one; d between c and e; f hours
/// later, with nothing near. g is another camera's photo, nearest of all in
/// time to a and b, with a position far away.
fn morning_folder() -> PhotoApp {
    let mut app = folder_view();
    let sony = ("SONY ILCE-7M4", "4711");
    let photos = [
        ("a.jpg", sony, "09:00:00", None),
        ("b.jpg", sony, "09:03:00", None),
        ("c.jpg", sony, "09:05:00", Some(("64.146600° N", "21.942600° W"))),
        ("d.jpg", sony, "09:09:00", None),
        ("e.jpg", sony, "09:13:00", Some(("64.300000° N", "21.500000° W"))),
        ("f.jpg", sony, "11:00:00", None),
        ("g.jpg", ("NIKON D850", ""), "09:01:00", Some(("48.137000° N", "11.575000° E"))),
    ];
    app.paths = photos.iter().map(|photo| PathBuf::from(photo.0)).collect();
    app.visible = app.paths.clone();
    app.current = Some(app.paths[0].clone());
    for (name, (camera, serial), time, position) in photos {
        let mut data = Metadata::from([("camera".to_owned(), camera.to_owned()), ("captured_at".to_owned(), format!("2026:06:14 {time}"))]);
        if !serial.is_empty() {
            data.insert("camera_serial".into(), serial.into());
        }
        if let Some((latitude, longitude)) = position {
            data.insert("latitude".into(), latitude.into());
            data.insert("longitude".into(), longitude.into());
        }
        app.metadata.insert(PathBuf::from(name), data);
    }
    app.metadata.get_mut(Path::new("c.jpg")).unwrap().insert("city".into(), "Reykjavík".into());
    app.settings.preferences.write_xmp = true;
    app.settings.preferences.map_layer = "builtin".into();
    app
}

/// "Propose from nearby photos" in the location editor: a photo without a
/// position gets the one of a photo the same camera took within the time
/// limit, or the place between two such photos. Each proposal shows the
/// photo it comes from, can be left out and taken again, and nothing is
/// written before Apply.
#[test]
fn positions_are_proposed_from_nearby_photos_and_judged_one_by_one() {
    let mut app = morning_folder();
    let name = |name: &str| PathBuf::from(name);
    let at = |latitude: f64, longitude: f64| crate::gps::Position::new(latitude, longitude);
    frame(&mut app, 1280., 0., vec![]);
    select_all(&mut app);
    press(&mut app, egui::Key::G, CTRL, 0.1);
    assert!(app.location_editing());
    // The button under the list is for all its photos without a position,
    // and says so.
    let listed = frame_showing(&mut app, "Propose for all 4", 0.3);
    assert!(find_text(&listed, "4 without a position").is_some());
    click(&mut app, 1280., find_text(&listed, "Propose for all 4").expect("the button under the list").center(), 0.4);

    // Three of the four get a proposal; they wait like any changed position.
    assert_eq!(waiting(&app), ["a.jpg", "b.jpg", "d.jpg"]);
    let from = |photos: &[&str]| photos.iter().map(|photo| (*photo).to_owned()).collect::<Vec<_>>();
    assert_eq!(
        app.proposals_waiting(),
        [("a.jpg".to_owned(), from(&["c.jpg"]), false), ("b.jpg".to_owned(), from(&["c.jpg"]), false), ("d.jpg".to_owned(), from(&["c.jpg", "e.jpg"]), false)]
    );
    // From the same camera's photo, not from the other camera's nearer one.
    assert_eq!(app.position_of(&name("a.jpg")), at(64.1466, -21.9426));
    assert_eq!(app.position_of(&name("b.jpg")), at(64.1466, -21.9426));
    // Half way between c and e, in time and so in place.
    assert_eq!(app.position_of(&name("d.jpg")), at(64.2233, -21.7213));
    assert_eq!(app.position_of(&name("f.jpg")), None);
    assert!(app.stored_position(&name("a.jpg")).is_none(), "nothing is in the photos yet");

    // The list says where each comes from; beside the map, the picked
    // photo's proposal with the photo it comes from.
    let shown = frame_showing(&mut app, "Proposed position", 0.6);
    for text in ["From c, 5 min later", "From c, 2 min later", "Between c and e", "Nothing within 10 min", "3 positions not applied yet"] {
        assert!(find_text(&shown, text).is_some(), "{text} in the list");
    }
    assert_eq!(app.location_active(), Some(&name("a.jpg")));
    for text in ["Proposed position", "taken 5 min later", "Reykjavík", "Leave out"] {
        assert!(find_text(&shown, text).is_some(), "{text} beside the map");
    }
    assert!(find_texts(&shown, "c.jpg").len() >= 2, "the source is named beside the map and in the list");
    // The map is at the proposal.
    let there = crate::world::project(64.1466, -21.9426);
    assert!((shown_map(&app).view.center[0] - there[0]).abs() < 1e-6 && (shown_map(&app).view.center[1] - there[1]).abs() < 1e-6, "{:?}", shown_map(&app).view.center);

    // The smallest window has no room for all of the bar under the list:
    // the button stays with the count it is about, clear of Discard.
    frame(&mut app, 960., 0.65, vec![]);
    let narrow = frame(&mut app, 960., 0.7, vec![]);
    let offer = find_text(&narrow, "Propose for it").expect("the button stays, now for f alone");
    let discard = find_text(&narrow, "Discard").expect("Discard stays");
    assert!(offer.right() + 8. < discard.left(), "{offer:?} {discard:?}");
    assert!(find_text(&narrow, "1 without a position").is_some());
    frame(&mut app, 1280., 0.75, vec![]);

    // One is left out: nothing waits for it, and it can be taken again.
    click(&mut app, 1280., list_row(&shown, "b.jpg"), 0.8);
    let picked = frame_showing(&mut app, "taken 2 min later", 1.);
    click(&mut app, 1280., find_text(&picked, "Leave out").expect("Leave out beside the map").center(), 1.1);
    assert_eq!(waiting(&app), ["a.jpg", "d.jpg"]);
    assert_eq!(app.position_of(&name("b.jpg")), None);
    let left = frame_showing(&mut app, "Take", 1.3);
    assert_eq!(find_texts(&left, "Proposal left out").len(), 2, "in the list and beside the map");
    assert!(find_text(&left, "2 positions not applied yet").is_some());
    click(&mut app, 1280., find_text(&left, "Take").expect("Take beside the map").center(), 1.4);
    assert_eq!(waiting(&app), ["a.jpg", "b.jpg", "d.jpg"]);
    let taken = frame_showing(&mut app, "Leave out", 1.6);
    click(&mut app, 1280., find_text(&taken, "Leave out").unwrap().center(), 1.7);
    assert_eq!(waiting(&app), ["a.jpg", "d.jpg"]);

    // The photo between two: the map shows both, each on its own spot.
    let listed = frame(&mut app, 1280., 1.9, vec![]);
    click(&mut app, 1280., list_row(&listed, "d.jpg"), 2.);
    let between = frame_showing(&mut app, "Between these two photos, by the time taken", 2.2);
    for text in ["taken 4 min earlier", "taken 4 min later"] {
        assert!(find_text(&between, text).is_some(), "{text}");
    }
    let (first, second) = (marker(&app, "c.jpg"), marker(&app, "e.jpg"));
    assert!(app.canvas_rect.contains(first) && app.canvas_rect.contains(second), "{first:?} {second:?}");
    assert!(first.distance(second) >= PhotoApp::pair_apart(), "{first:?} {second:?}");

    // Apply gives the two that were taken their positions; the one left
    // out and the one with nothing near stay without.
    click(&mut app, 1280., find_text(&between, "Apply").expect("Apply under the list").center(), 2.4);
    for step in 0..3 {
        frame(&mut app, 1280., 2.6 + step as f64 * 0.05, vec![]);
    }
    assert!(waiting(&app).is_empty() && app.proposals_waiting().is_empty());
    assert_eq!(app.stored_position(&name("a.jpg")), at(64.1466, -21.9426));
    assert_eq!(app.stored_position(&name("d.jpg")), at(64.2233, -21.7213));
    assert_eq!(app.stored_position(&name("b.jpg")), None);
    assert_eq!(app.stored_position(&name("f.jpg")), None);
    let applied = frame(&mut app, 1280., 3., vec![]);
    assert!(find_text(&applied, "Proposal left out").is_none() && find_text(&applied, "Nothing within 10 min").is_none(), "the review is over");
}

/// The menu entry opens the location editor and proposes there; the time
/// limit comes from the preferences; a folder still being read is waited
/// for; positions that wait already are left alone; Discard drops it all.
#[test]
fn proposals_follow_the_time_limit_and_wait_for_the_folder_to_be_read() {
    let mut app = morning_folder();
    let name = |name: &str| PathBuf::from(name);
    frame(&mut app, 1280., 0., vec![]);
    // The entry is for the chosen photo alone: the editor opens with that
    // photo as its list, as Edit location does, and b gets a proposal from
    // c, which the list does not show.
    app.settings.preferences.nearby_minutes = 3;
    app.coordinates_asked(place::Ask::Propose, &[name("b.jpg")]);
    assert!(app.location_editing(), "the entry opens the location editor");
    assert_eq!(app.location_rows_listed(), ["b.jpg"], "with the chosen photo alone");
    assert_eq!(waiting(&app), ["b.jpg"]);
    assert_eq!(app.location_active(), Some(&name("b.jpg")));
    let alone = frame_showing(&mut app, "From c, 2 min later", 0.1);
    assert!(find_text(&alone, "taken 2 min later").is_some(), "the photo it comes from, beside the map");
    // With all the photos listed (as after selecting them all), the others
    // have not been asked about.
    app.edit_locations_of(app.paths.clone());
    let one = frame_showing(&mut app, "From c, 2 min later", 0.15);
    assert_eq!(app.location_rows_listed().len(), 7);
    assert!(find_text(&one, "Nothing within 3 min").is_none(), "the other photos were not asked about");
    // Propose beside the coordinates does the same for the picked row: a
    // has nothing within three minutes, and is told so.
    click(&mut app, 1280., list_row(&one, "a.jpg"), 0.2);
    let picked = frame_showing(&mut app, "Propose", 0.3);
    click(&mut app, 1280., find_text(&picked, "Propose").expect("Propose beside the coordinates").center(), 0.32);
    assert_eq!(waiting(&app), ["b.jpg"]);
    let told = frame_showing(&mut app, "Nothing within 3 min", 0.36);
    assert_eq!(find_texts(&told, "Nothing within 3 min").len(), 1, "a alone");
    // The button under the list is for all of them: d and f have nothing
    // within three minutes either.
    app.propose_nearby(app.paths.clone());
    assert_eq!(waiting(&app), ["b.jpg"]);
    let shown = frame_showing(&mut app, "Nothing within 3 min", 0.38);
    assert_eq!(find_texts(&shown, "Nothing within 3 min").len(), 3, "a, d and f");

    // A position typed by hand is not replaced, and is no source either.
    app.place(&[name("a.jpg")], crate::gps::Position::new(10., 20.));
    app.settings.preferences.nearby_minutes = 10;
    // While the folder's details are being read, the proposals wait.
    (app.meta_total, app.meta_done) = (7, 2);
    app.propose_nearby(app.paths.clone());
    assert_eq!(waiting(&app), ["a.jpg", "b.jpg"]);
    frame(&mut app, 1280., 0.4, vec![]);
    assert_eq!(waiting(&app), ["a.jpg", "b.jpg"]);
    (app.meta_total, app.meta_done) = (7, 7);
    frame(&mut app, 1280., 0.5, vec![]);
    assert_eq!(waiting(&app), ["a.jpg", "b.jpg", "d.jpg"]);
    assert_eq!(app.position_of(&name("a.jpg")), crate::gps::Position::new(10., 20.));
    let proposed: Vec<String> = app.proposals_waiting().into_iter().map(|(photo, _, _)| photo).collect();
    assert_eq!(proposed, ["b.jpg", "d.jpg"]);

    // Discard: nothing waits, and nothing is remembered of the proposals.
    app.leave_proposal(&name("d.jpg"));
    app.discard_positions();
    assert!(waiting(&app).is_empty() && app.proposals_waiting().is_empty());
    // With writing to the photo files switched off, nothing is proposed.
    app.settings.preferences.write_xmp = false;
    app.propose_nearby(app.paths.clone());
    assert!(waiting(&app).is_empty());
}

/// One frame in which the window is, or is not, asked to close; what the
/// app tells the window to do.
fn frame_closing(app: &mut PhotoApp, time: f64, closing: bool) -> Vec<egui::ViewportCommand> {
    let ctx = app.ctx.clone();
    let mut input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280., 800.))),
        time: Some(time),
        ..Default::default()
    };
    if closing {
        input.viewports.entry(egui::ViewportId::ROOT).or_default().events.push(egui::ViewportEvent::Close);
    }
    let output = ctx.run_ui(input, |ui| app.render(ui));
    output.viewport_output.get(&egui::ViewportId::ROOT).map(|viewport| viewport.commands.clone()).unwrap_or_default()
}

/// Positions that wait are asked about before the window closes or another
/// folder opens, and the window waits for what is on its way into the files.
#[test]
fn positions_that_wait_are_asked_about_before_they_would_be_lost() {
    let cancels = |commands: &[egui::ViewportCommand]| commands.iter().any(|c| matches!(c, egui::ViewportCommand::CancelClose));
    let closes = |commands: &[egui::ViewportCommand]| commands.iter().any(|c| matches!(c, egui::ViewportCommand::Close));
    let mut app = on_the_map();
    // Nothing waits: the window just closes.
    assert!(!cancels(&frame_closing(&mut app, 0.3, true)));
    assert_eq!(app.place.ask, None);

    let photo = PathBuf::from("c.jpg");
    let canvas = app.canvas_rect;
    app.drop_on_map(&[photo.clone()], canvas.center(), canvas);
    assert!(cancels(&frame_closing(&mut app, 0.4, true)), "the window stays");
    assert_eq!(app.place.ask, Some(place::After::Close));
    let asked = frame(&mut app, 1280., 0.5, vec![]);
    assert!(find_text_ending(&asked, "Apply writes it into the photo file.").is_some());
    // Cancel: back to work, the change still waits.
    click(&mut app, 1280., find_text(&asked, "Cancel").expect("Cancel in the dialog").center(), 0.6);
    assert_eq!(app.place.ask, None);
    assert_eq!(waiting(&app), ["c.jpg"]);
    assert!(!closes(&frame_closing(&mut app, 0.8, false)));

    // Asked again, Discard: the window closes, nothing was placed.
    assert!(cancels(&frame_closing(&mut app, 0.9, true)));
    let asked = frame(&mut app, 1280., 1., vec![]);
    let discard = find_texts(&asked, "Discard").into_iter().max_by(|a, b| a.center().y.total_cmp(&b.center().y)).expect("Discard in the dialog");
    let button = |pressed| Event::PointerButton { pos: discard.center(), button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    let mut closed = false;
    for (step, events) in [vec![Event::PointerMoved(discard.center())], vec![button(true)], vec![button(false)], vec![], vec![]].into_iter().enumerate() {
        let output = frame(&mut app, 1280., 1.1 + step as f64 * 0.02, events);
        closed |= output.viewport_output.get(&egui::ViewportId::ROOT).is_some_and(|viewport| closes(&viewport.commands));
    }
    assert!(waiting(&app).is_empty());
    assert_eq!(app.position_of(&photo), None);
    assert!(closed, "the window closes after Discard");

    // Another folder: asked first; Apply, then the folder opens.
    app.drop_on_map(&[photo.clone()], canvas.center(), canvas);
    let elsewhere = app.settings.path.parent().unwrap().join("no-such-folder");
    app.open_paths(vec![elsewhere.clone()], false);
    assert_eq!(app.place.ask, Some(place::After::Open(vec![elsewhere.clone()], false, false)));
    assert_eq!(names(&app.paths).len(), 3, "the folder is still open");
    app.answer_positions(true, place::After::Open(vec![elsewhere], false, false));
    assert!(waiting(&app).is_empty());
    assert!(app.stored_position(&photo).is_some());
    assert_eq!(app.message, t("notice.no_images"), "the folder was asked for once the positions were applied");

    // A change on its way into a file: the window waits for the writer,
    // then closes by itself.
    app.writes_waiting.set(1);
    app.writer_active.set(Instant::now());
    assert!(cancels(&frame_closing(&mut app, 2., true)));
    assert_eq!(app.place.ask, None, "no question: nothing waits for Apply");
    assert!(!closes(&frame_closing(&mut app, 2.1, false)));
    app.writes_waiting.set(0);
    assert!(closes(&frame_closing(&mut app, 2.2, false)));

    // Photos with a position that waits are not moved to another folder.
    app.drop_on_map(&[PathBuf::from("b.jpg")], canvas.center(), canvas);
    app.transfer(transfer::Mode::Move, vec![PathBuf::from("b.jpg")]);
    assert_eq!(app.message, t("position.apply_first"));
}

/// One turn while the window is in the Dock: the window toolkit draws
/// nothing then and calls `logic` alone. What the app tells the window to do.
#[cfg(not(windows))]
fn turn_unseen(app: &mut PhotoApp, closing: bool) -> Vec<egui::ViewportCommand> {
    let ctx = app.ctx.clone();
    let mut input = RawInput::default();
    let window = input.viewports.entry(egui::ViewportId::ROOT).or_default();
    window.minimized = Some(true);
    if closing {
        window.events.push(egui::ViewportEvent::Close);
    }
    let mut output = ctx.run_logic(&input, |ctx| app.go_on_unseen(ctx));
    output.viewport_commands.remove(&egui::ViewportId::ROOT).unwrap_or_default()
}
#[cfg(not(windows))]
fn comes_forward(commands: &[egui::ViewportCommand]) -> bool {
    commands.contains(&egui::ViewportCommand::Minimized(false)) && commands.contains(&egui::ViewportCommand::Focus)
}

/// In how long the window is drawn again after this drawing if nothing
/// happens until then; `Duration::MAX` while it rests.
#[cfg(not(windows))]
fn drawn_again_in(output: &FullOutput) -> Duration {
    output.viewport_output[&egui::ViewportId::ROOT].repaint_delay
}
/// A drawing long after the last thing that happened, and without input.
#[cfg(not(windows))]
fn quiet_frame(app: &mut PhotoApp, time: f64) -> FullOutput {
    app.stirred.set(Instant::now() - rest::SETTLES_IN);
    let ctx = app.ctx.clone();
    let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280., WINDOW_HEIGHT.get())));
    ctx.run_ui(RawInput { screen_rect, time: Some(time), ..Default::default() }, |ui| app.render(ui))
}
/// Draws until nothing more is to be shown now: movements on screen are
/// over, and other threads have done their work. The last drawing.
#[cfg(not(windows))]
fn until_it_settles(app: &mut PhotoApp, from: f64) -> FullOutput {
    for step in 0..500 {
        let output = quiet_frame(app, from + f64::from(step) * 0.05);
        let (settled, stirred) = (drawn_again_in(&output) > Duration::from_millis(200), app.stirred.at());
        std::thread::sleep(Duration::from_millis(if settled { 30 } else { 2 }));
        if settled && app.stirred.at() == stirred {
            return output;
        }
    }
    panic!("the window goes on drawing: {:?}", app.ctx.repaint_causes());
}
#[cfg(not(windows))]
fn until_it_rests(app: &mut PhotoApp, from: f64) -> FullOutput {
    let output = until_it_settles(app, from);
    assert_eq!(drawn_again_in(&output), Duration::MAX, "{:?}", app.ctx.repaint_causes());
    output
}

/// While nothing happens the window is not drawn, whatever it shows, and
/// costs nothing. Nothing is missing on it either: drawn later all the same,
/// it looks as before.
#[cfg(not(windows))]
#[test]
fn the_window_rests_in_every_view() {
    let views: [(&str, fn() -> PhotoApp); 9] = [
        ("a photo that cannot be read", || {
            let mut app = folder_view();
            app.image = None;
            app
        }),
        ("the photo and the filmstrip", in_the_strip),
        ("the photo alone", viewer),
        ("the grid", || grid_folder(60)),
        ("the map", on_the_map),
        ("statistics", || {
            let mut app = indexed_folder();
            app.show_folder_view(FolderView::Statistics);
            app
        }),
        ("two photos compared", || {
            let mut app = indexed_folder();
            app.start_compare();
            app
        }),
        ("the location editor", || {
            let mut app = on_the_map();
            select_all(&mut app);
            press(&mut app, egui::Key::G, CTRL, 0.25);
            assert!(app.location_editing());
            app
        }),
        ("the preferences", || {
            let mut app = keyword_panel();
            app.open_preferences();
            app
        }),
    ];
    let shown: Vec<_> = views
        .into_iter()
        .map(|(name, open)| {
            let mut app = open();
            let output = until_it_rests(&mut app, 1.);
            (name, app, output)
        })
        .collect();
    // Some of it is worked out no more often than twice a second.
    std::thread::sleep(Duration::from_millis(700));
    for (name, mut app, output) in shown {
        for step in 0..3 {
            let later = quiet_frame(&mut app, 200. + f64::from(step));
            assert!(later.shapes == output.shapes, "{name} looks different later");
            assert_eq!(drawn_again_in(&later), Duration::MAX, "{name}");
        }
    }
}

/// What only time changes is drawn when its time has come.
#[cfg(not(windows))]
#[test]
fn a_resting_window_is_drawn_when_something_is_due() {
    let mut app = viewer();
    until_it_rests(&mut app, 1.);
    let due = |app: &mut PhotoApp, time: f64, seconds: f64| {
        let output = until_it_settles(app, time);
        let left = drawn_again_in(&output).as_secs_f64();
        assert!(left > seconds - 0.7 && left <= seconds, "{left} instead of {seconds}");
        output
    };
    app.notice("Something was done");
    let output = due(&mut app, 200., 4.);
    assert!(find_text(&output, "Something was done").is_some());
    app.message_until = Instant::now();
    until_it_rests(&mut app, 300.);

    app.slideshow = true;
    app.slide_due = Instant::now() + Duration::from_secs(3);
    due(&mut app, 400., 3.);
    app.slideshow = false;

    // The toolbar over the photo, a moment after the pointer has left it.
    app.chrome.reveal(500.);
    due(&mut app, 500., 1.2);
    until_it_rests(&mut app, 510.);

    // Over a fullscreen photo the pointer goes when it is still.
    app.fullscreen = true;
    app.pointer_at = Instant::now();
    due(&mut app, 600., 2.);
    app.pointer_at = Instant::now() - rest::POINTER_STAYS;
    until_it_rests(&mut app, 700.);
    app.fullscreen = false;

    // A picture that moves, as long as it can be seen.
    let mut moving = app.image.as_deref().unwrap().clone();
    let one = |level: u8| crate::types::AnimationFrame { pixels: Arc::from([level; 16]), width: 2, height: 2, delay_ms: 900 };
    moving.frames = vec![one(0), one(255)];
    app.display(Stage::Full, Arc::new(moving));
    due(&mut app, 800., 0.9);
    app.show_folder_view(FolderView::Grid);
    until_it_rests(&mut app, 900.);
}

/// Whoever types a position may take a break: what stands in the field when
/// the keyboard leaves it still counts.
#[cfg(not(windows))]
#[test]
fn a_position_typed_with_a_break_counts() {
    let mut app = in_the_strip();
    app.info = true;
    app.side_tab = place::SideTab::Location;
    let photo = tile(&mut app, "c.jpg", 0.3);
    click(&mut app, 1280., photo, 0.35);
    let empty = frame(&mut app, 1280., 0.5, vec![]);
    let latitude = find_texts(&empty, "No position").into_iter().min_by(|a, b| a.top().total_cmp(&b.top())).expect("the empty latitude field");
    click(&mut app, 1280., latitude.center(), 0.6);
    type_text(&mut app, "52.5165, 13.3777", 0.8);
    // Drawn only when the window asks for it, for longer than the values
    // of a field that is out of sight are kept.
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(1200) {
        let output = quiet_frame(&mut app, 1. + start.elapsed().as_secs_f64());
        std::thread::sleep(drawn_again_in(&output).min(Duration::from_secs(2)));
    }
    let other = tile(&mut app, "a.jpg", 4.);
    click(&mut app, 1280., other, 4.1);
    frame(&mut app, 1280., 4.4, vec![]);
    assert_eq!(app.position_of(Path::new("c.jpg")), crate::gps::Position::new(52.5165, 13.3777));
}

/// A photo opened from outside while the window is covered or in the Dock
/// is shown, and the window comes forward with it.
#[cfg(not(windows))]
#[test]
fn a_window_out_of_sight_opens_what_it_is_handed() {
    let mut app = viewer();
    let folder = app.settings.path.parent().unwrap().to_path_buf();
    std::fs::create_dir_all(&folder).unwrap();
    let photo = folder.canonicalize().unwrap().join("from outside.png");
    image::RgbImage::new(8, 6).save(&photo).unwrap();
    let (tx, rx) = mpsc::channel();
    app.ipc_rx = rx;
    until_it_rests(&mut app, 0.1);
    assert!(!comes_forward(&turn_unseen(&mut app, false)), "nothing came");
    assert!(!app.ctx.has_requested_repaint(), "it rests until it is woken");
    tx.send(vec![photo.clone()]).unwrap();
    assert!(comes_forward(&turn_unseen(&mut app, false)));
    assert_eq!(app.current, Some(photo));
    assert!(!comes_forward(&turn_unseen(&mut app, false)), "once");
    let _ = std::fs::remove_dir_all(folder);
}

/// Quit, and the close entry of a dock or task bar, also reach a window
/// that is out of sight. It asks about positions that wait as any other.
#[cfg(not(windows))]
#[test]
fn a_window_out_of_sight_asks_before_it_closes() {
    let cancels = |commands: &[egui::ViewportCommand]| commands.contains(&egui::ViewportCommand::CancelClose);
    let mut app = on_the_map();
    assert!(!cancels(&turn_unseen(&mut app, true)), "nothing waits: it closes");
    let canvas = app.canvas_rect;
    app.drop_on_map(&[PathBuf::from("c.jpg")], canvas.center(), canvas);
    let commands = turn_unseen(&mut app, true);
    assert!(cancels(&commands) && comes_forward(&commands));
    assert_eq!(app.place.ask, Some(place::After::Close));
    app.place.ask = None;
    app.discard_positions();

    // Ratings on their way into the photos: it closes once they are there.
    app.writes_waiting.set(1);
    app.writer_active.set(Instant::now());
    let commands = turn_unseen(&mut app, true);
    assert!(cancels(&commands) && !comes_forward(&commands), "it stays where it is");
    app.writes_waiting.set(0);
    assert!(turn_unseen(&mut app, false).contains(&egui::ViewportCommand::Close));
}

/// The right-click menu of a photo in the filmstrip copies its coordinates
/// as text that pastes onto other photos. They are under Position.
#[test]
fn coordinates_are_copied_and_pasted_as_text() {
    let mut app = in_the_strip();
    let photo = tile(&mut app, "a.jpg", 0.3);
    let menu = right_click(&mut app, photo, 0.4);
    let position = find_text(&menu, "Position").expect("Position in the menu").center();
    frame(&mut app, 1280., 0.42, vec![Event::PointerMoved(position)]);
    frame(&mut app, 1280., 0.44, vec![]);
    let menu = frame(&mut app, 1280., 0.46, vec![]);
    for entry in ["Copy coordinates", "Paste coordinates", "Remove coordinates"] {
        assert!(find_text(&menu, entry).is_some(), "{entry} in the menu");
    }
    let copy = find_text(&menu, "Copy coordinates").unwrap().center();
    let mut copied = Vec::new();
    let button = |pressed| Event::PointerButton { pos: copy, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    for (step, events) in [vec![Event::PointerMoved(copy)], vec![button(true)], vec![button(false)], vec![]].into_iter().enumerate() {
        let output = frame(&mut app, 1280., 0.5 + step as f64 * 0.01, events);
        copied.extend(output.platform_output.commands.into_iter().filter_map(|command| match command {
            egui::OutputCommand::CopyText(text) => Some(text),
            _ => None,
        }));
    }
    assert_eq!(copied, ["64.1466, -21.9426"]);

    // Pasted onto the photo without a position (the text arrives from the
    // system as a paste event).
    let target = vec![PathBuf::from("c.jpg")];
    app.paste_coordinates(target.clone());
    frame(&mut app, 1280., 0.7, vec![Event::Paste(copied[0].clone())]);
    assert_eq!(app.position_of(&target[0]), app.position_of(Path::new("a.jpg")));
    assert_eq!(waiting(&app), ["c.jpg"]);
    // Text that is no position changes nothing and says so.
    app.discard_positions();
    app.paste_coordinates(target.clone());
    frame(&mut app, 1280., 0.9, vec![Event::Paste("a.jpg".into())]);
    assert!(waiting(&app).is_empty());
    assert_eq!(app.message, t("position.clipboard_empty"));
    // What other programs put on the clipboard is understood too.
    for text in ["64°08'47.8\"N 21°56'33.4\"W", "geo:64.1466,-21.9426", "64,1466 N; 21,9426 W"] {
        app.coordinates_pasted(text, &target);
        let pasted = app.position_of(&target[0]).unwrap_or_else(|| panic!("{text} is a position"));
        assert!((pasted.latitude() - 64.1466).abs() < 1e-4 && (pasted.longitude() + 21.9426).abs() < 1e-4, "{text}");
        app.discard_positions();
    }
}

/// What the index holds as text and what the clipboard holds as text come
/// back as the same position, south, west and below the sea too.
#[test]
fn a_position_survives_the_index_and_the_clipboard() {
    for (latitude, longitude, altitude) in [
        (-33.8568, 151.2153, Some(-12.5)),
        (64.1466, -21.9426, None),
        (0.000001, -0.000001, Some(0.)),
        (-89.999999, 179.999999, Some(8848.9)),
    ] {
        let position = crate::gps::Position::new(latitude, longitude).unwrap().with_altitude(altitude);
        let index: Metadata = position.summary().into_iter().map(|(key, value)| (key.to_owned(), value)).collect();
        assert_eq!(place::position_in(&index), Some(position), "{latitude}, {longitude}");
        assert_eq!(crate::gps::parse(&position.text()), Some(position.with_altitude(None)), "{}", position.text());
    }
}

/// Typing in the Location tab with the keyboard: Enter takes the position,
/// Escape drops what was typed, and what was typed goes to the photo it was
/// typed for, also when the click that ends the typing selects another one.
#[test]
fn a_typed_position_goes_to_the_photo_it_was_typed_for() {
    let mut app = in_the_strip();
    app.info = true;
    app.side_tab = place::SideTab::Location;
    let at = |latitude, longitude| crate::gps::Position::new(latitude, longitude).unwrap();
    let (a, b, c) = (PathBuf::from("a.jpg"), PathBuf::from("b.jpg"), PathBuf::from("c.jpg"));
    let third = tile(&mut app, "c.jpg", 0.3);
    click(&mut app, 1280., third, 0.35);
    assert_eq!(app.current.as_ref(), Some(&c));
    let rating = app.reviews.rating(&c);

    // The first field takes a pair; digits typed there rate nothing.
    let empty = frame(&mut app, 1280., 0.5, vec![]);
    let latitude = find_texts(&empty, "No position").into_iter().min_by(|a, b| a.top().total_cmp(&b.top())).expect("the empty latitude field");
    click(&mut app, 1280., latitude.center(), 0.6);
    type_text(&mut app, "52.5165, 13.3777", 0.8);
    assert_eq!(app.position_of(&c), None, "nothing while typing");
    press(&mut app, egui::Key::Enter, Modifiers::NONE, 0.9);
    frame(&mut app, 1280., 1., vec![]);
    assert_eq!(app.position_of(&c), Some(at(52.5165, 13.3777)));
    assert_eq!(app.reviews.rating(&c), rating);
    assert_eq!(waiting(&app), ["c.jpg"]);

    // Escape: what was typed is dropped, and the view stays.
    let placed = frame_showing(&mut app, "52.516500", 1.1);
    click(&mut app, 1280., find_text(&placed, "52.516500").unwrap().center(), 1.2);
    press(&mut app, egui::Key::End, Modifiers::NONE, 1.3);
    type_text(&mut app, "9", 1.4);
    press(&mut app, egui::Key::Escape, Modifiers::NONE, 1.5);
    frame(&mut app, 1280., 1.6, vec![]);
    assert_eq!(app.position_of(&c), Some(at(52.5165, 13.3777)));
    assert_eq!(app.folder_view, FolderView::Photo);
    assert!(!app.position_typed_wrongly());
    let back = frame(&mut app, 1280., 1.7, vec![]);
    assert!(find_text(&back, "52.516500").is_some(), "the field shows the position again");

    // Typed for one photo, ended by clicking another: it goes to the first.
    let first = tile(&mut app, "a.jpg", 1.8);
    click(&mut app, 1280., first, 1.85);
    let shown = frame_showing(&mut app, "64.146600", 2.);
    click(&mut app, 1280., find_text(&shown, "64.146600").unwrap().center(), 2.1);
    press(&mut app, egui::Key::End, Modifiers::NONE, 2.2);
    type_text(&mut app, "5", 2.3);
    let second = tile(&mut app, "b.jpg", 2.4);
    let before = app.position_of(&b);
    click(&mut app, 1280., second, 2.45);
    frame(&mut app, 1280., 2.6, vec![]);
    assert_eq!(app.current.as_ref(), Some(&b));
    assert_eq!(app.position_of(&a), Some(at(64.1466005, -21.9426)));
    assert_eq!(app.position_of(&b), before);
    assert_eq!(waiting(&app), ["a.jpg", "c.jpg"]);

    // Decimal commas, as the German examples show them.
    app.type_position("52,5165", "13,3777", "63,5");
    assert_eq!(app.position_of(&b), Some(at(52.5165, 13.3777).with_altitude(Some(63.5))));

    // Switched off while changes wait: Apply writes nothing.
    app.settings.preferences.write_xmp = false;
    assert!(!app.apply_positions());
    assert_eq!(waiting(&app).len(), 3);
    assert_eq!(app.stored_position(&c), None);
}

/// A photo whose position has not been read yet is not shown as having
/// none: the tab says it is reading, and takes what the panel itself read.
#[test]
fn the_location_tab_does_not_call_an_unread_photo_unplaced() {
    let mut app = located_folder();
    app.info = true;
    app.settings.preferences.write_xmp = true;
    app.side_tab = place::SideTab::Location;
    let photo = PathBuf::from("a.jpg");
    let read = app.metadata.remove(&photo).unwrap();
    // The folder's index is still at work on other photos.
    (app.meta_total, app.meta_done) = (3, 1);
    frame(&mut app, 1280., 0., vec![]);
    let reading = frame(&mut app, 1280., 0.1, vec![]);
    assert!(find_text(&reading, "Reading GPS positions…").is_some());
    assert!(find_text(&reading, "No position").is_none());
    app.information_cache.insert(photo.clone(), Ok(read));
    let known = frame_showing(&mut app, "64.146600", 0.2);
    assert!(find_text(&known, "Reading GPS positions…").is_none());
    assert!(app.stored_position(&photo).is_some());
}

/// A folder of `count` photos, shown as the grid.
fn grid_folder(count: usize) -> PhotoApp {
    let mut app = folder_view();
    app.paths = (0..count).map(|i| PathBuf::from(format!("g{i:03}.jpg"))).collect();
    app.visible = app.paths.clone();
    app.current = Some(app.paths[0].clone());
    press(&mut app, egui::Key::G, Modifiers::NONE, 0.);
    frame(&mut app, 1280., 0.05, vec![]);
    app
}
/// Where a photo's tile is in the grid: above its name. (The information
/// panel on the right names the shown photo too.)
fn grid_tile(app: &mut PhotoApp, name: &str, time: f64) -> Pos2 {
    let output = frame(app, 1280., time, vec![]);
    let rect = find_texts(&output, name)
        .into_iter()
        .min_by(|a, b| a.left().total_cmp(&b.left()))
        .unwrap_or_else(|| panic!("{name} in the grid"));
    rect.center() - egui::vec2(0., 40.)
}
fn shown_index(app: &PhotoApp) -> usize {
    app.visible.iter().position(|path| Some(path) == app.current.as_ref()).expect("a photo is shown")
}

/// The grid lays out the rows in view and asks the loader for those and one
/// more on either side, however large the folder is. Leaving it lets them go.
#[test]
fn the_grid_draws_and_loads_only_the_rows_in_view() {
    let mut app = grid_folder(5000);
    assert_eq!(app.folder_view, FolderView::Grid);
    assert!(app.filmstrip_rect.is_none(), "the grid takes the filmstrip's place");
    let output = frame(&mut app, 1280., 0.1, vec![]);
    let columns = app.grid_columns();
    assert!(columns >= 3, "{columns} columns");
    assert!(find_text(&output, "g000.jpg").is_some() && find_text(&output, "g4999.jpg").is_none());
    let asked = names(app.grid_asked());
    assert_eq!(asked[0], "g000.jpg");
    assert!(asked.len() % columns == 0 && asked.len() <= columns * 8, "{} asked", asked.len());
    assert_eq!(asked, names(&app.paths[..asked.len()]), "a run of the folder, in order");
    assert_eq!(app.thumb_keep.len(), asked.len());

    // The last photo: other rows, and the first ones are asked for no more.
    press(&mut app, egui::Key::End, Modifiers::NONE, 0.2);
    for step in 0..4 {
        frame(&mut app, 1280., 0.3 + step as f64 * 0.1, vec![]);
    }
    let output = frame(&mut app, 1280., 0.8, vec![]);
    assert!(find_text(&output, "g4999.jpg").is_some() && find_text(&output, "g000.jpg").is_none());
    let asked = names(app.grid_asked());
    assert_eq!(asked.last().map(String::as_str), Some("g4999.jpg"));
    assert!(asked.len() <= columns * 8 && !asked.contains(&"g000.jpg".to_string()));
    assert!(app.thumb_room >= grid::THUMB_ROOM);

    // The photo with the filmstrip: the grid's thumbnails are let go.
    press(&mut app, egui::Key::G, Modifiers::SHIFT, 1.);
    frame(&mut app, 1280., 1.1, vec![]);
    assert_eq!(app.folder_view, FolderView::Photo);
    assert!(app.filmstrip_rect.is_some() && app.grid_asked().is_empty() && app.thumb_keep.is_empty());
    assert_eq!(app.thumb_room, grid::THUMB_ROOM);
}

/// A notch of the mouse wheel scrolls the grid as far as Windows' mouse
/// settings say: 100 points at its usual 3 lines. The other systems have a
/// step of their own.
#[test]
fn a_wheel_notch_scrolls_the_grid_as_far_as_windows_says() {
    let mut app = grid_folder(400);
    let step = crate::platform::wheel_scroll_lines() * (100. / 3.);
    assert_eq!(app.ctx.options(|o| o.input_options.line_scroll_speed), step);
    let before = grid_tile(&mut app, "g000.jpg", 0.1);
    frame(&mut app, 1280., 0.12, vec![Event::PointerMoved(before + egui::vec2(0., 100.))]);
    let wheel = Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: egui::vec2(0., -1.),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: Modifiers::NONE,
    };
    frame(&mut app, 1280., 0.14, vec![wheel]);
    for frame_number in 1..40 {
        frame(&mut app, 1280., 0.14 + frame_number as f64 * 0.02, vec![]);
    }
    let after = grid_tile(&mut app, "g000.jpg", 1.);
    let moved = before.y - after.y;
    assert!((moved - step).abs() < 2., "one notch scrolled {moved}, not {step}");
}

/// Up and Down step by rows and stay in their column at the first and last
/// row; Left, Right, Home and End are what they are everywhere.
#[test]
fn arrow_keys_step_through_the_grid_by_rows() {
    let mut app = grid_folder(50);
    let columns = app.grid_columns();
    assert!(columns >= 3 && 50 % columns != 0, "{columns} columns leave a shorter last row");
    let mut time = 0.2;
    let mut step = |app: &mut PhotoApp, key| {
        time += 0.1;
        press(app, key, Modifiers::NONE, time);
        shown_index(app)
    };
    assert_eq!(step(&mut app, egui::Key::ArrowDown), columns);
    assert_eq!(step(&mut app, egui::Key::ArrowRight), columns + 1);
    assert_eq!(step(&mut app, egui::Key::ArrowUp), 1);
    assert_eq!(step(&mut app, egui::Key::ArrowUp), 1, "the first row");
    assert!(!app.comparing(), "Up and Down are Compare's keys only in Compare");
    assert_eq!(step(&mut app, egui::Key::End), 49);
    assert_eq!(step(&mut app, egui::Key::ArrowDown), 49, "the last row");
    assert_eq!(step(&mut app, egui::Key::ArrowUp), 49 - columns);
    // Below the last tile of the row before the last is no tile: the last one.
    let short = 50 % columns;
    let beyond = (50 / columns - 1) * columns + short;
    assert_eq!(step(&mut app, egui::Key::Home), 0);
    for _ in 0..beyond {
        step(&mut app, egui::Key::ArrowRight);
    }
    assert_eq!(shown_index(&app), beyond);
    assert_eq!(step(&mut app, egui::Key::ArrowDown), 49);
    let page = step(&mut app, egui::Key::PageUp);
    assert!(page < 49 && (49 - page) % columns == 0, "a page up stays in the column");
}

/// From the grid, a double-click or E shows the photo large and Escape or G
/// comes back to the grid. The other views come back to it too, until the
/// photo with the filmstrip is chosen; which of the two it is, is kept.
#[test]
fn the_grid_is_come_back_to_from_the_photo_and_the_other_views() {
    let mut app = grid_folder(12);
    let third = grid_tile(&mut app, "g003.jpg", 0.1);
    click(&mut app, 1280., third, 0.2);
    assert!(!app.focused && app.current.as_deref() == Some(Path::new("g003.jpg")));
    click(&mut app, 1280., third, 0.24);
    assert!(app.focused && app.folder_view == FolderView::Photo, "the second quick click opens the photo");
    press(&mut app, egui::Key::Escape, Modifiers::NONE, 0.5);
    assert!(!app.focused && app.folder_view == FolderView::Grid);
    press(&mut app, egui::Key::E, Modifiers::NONE, 0.6);
    assert!(app.focused);
    press(&mut app, egui::Key::G, Modifiers::NONE, 0.7);
    assert!(!app.focused && app.folder_view == FolderView::Grid);

    press(&mut app, egui::Key::M, CTRL | Modifiers::SHIFT, 0.8);
    assert_eq!(app.folder_view, FolderView::Map);
    press(&mut app, egui::Key::Escape, Modifiers::NONE, 0.9);
    assert_eq!(app.folder_view, FolderView::Grid);
    press(&mut app, egui::Key::C, Modifiers::NONE, 1.);
    frame(&mut app, 1280., 1.1, vec![]);
    assert!(app.comparing() && app.filmstrip_rect.is_some(), "Compare has its filmstrip");
    press(&mut app, egui::Key::Escape, Modifiers::NONE, 1.2);
    assert!(!app.comparing() && app.folder_view == FolderView::Grid);
    assert_eq!(crate::persistence::SettingsStore::load(&app.settings.path).browsing.view, "grid");

    // The switch in the top row.
    let bar = frame(&mut app, 1280., 1.3, vec![]);
    click(&mut app, 1280., find_text(&bar, "Photo").expect("the switch names the photo view").center(), 1.4);
    assert_eq!(app.folder_view, FolderView::Photo);
    press(&mut app, egui::Key::S, CTRL | Modifiers::SHIFT, 1.6);
    assert_eq!(app.folder_view, FolderView::Statistics);
    press(&mut app, egui::Key::Escape, Modifiers::NONE, 1.7);
    assert_eq!(app.folder_view, FolderView::Photo);
    assert_eq!(crate::persistence::SettingsStore::load(&app.settings.path).browsing.view, "photo");
    let bar = frame(&mut app, 1280., 1.8, vec![]);
    click(&mut app, 1280., find_text(&bar, "Grid").expect("the switch names the grid").center(), 1.9);
    assert_eq!(app.folder_view, FolderView::Grid);
}

/// Selecting in the grid is selecting in the filmstrip: Ctrl and Shift, and
/// the same menu on a right-click.
#[test]
fn the_grid_selects_and_offers_the_same_menu_as_the_filmstrip() {
    let mut app = grid_folder(12);
    let (second, fifth) = (grid_tile(&mut app, "g001.jpg", 0.1), grid_tile(&mut app, "g004.jpg", 0.1));
    click(&mut app, 1280., second, 0.2);
    click_with(&mut app, fifth, Modifiers::SHIFT, 0.6);
    assert_eq!(selected(&app), ["g001.jpg", "g002.jpg", "g003.jpg", "g004.jpg"]);
    right_click(&mut app, fifth, 1.);
    let menu = frame(&mut app, 1280., 1.2, vec![]);
    assert!(find_text(&menu, "Copy to folder…").is_some() && find_text(&menu, SHOW_IN_FOLDER).is_some());
    assert_eq!(selected(&app).len(), 4, "a right-click inside the selection keeps it");
}

/// The tile size is set with the slider at the right of the grid's strip:
/// smaller tiles, more of them in a row. The size is kept.
#[test]
fn the_grid_slider_changes_how_many_tiles_fit_a_row() {
    let mut app = grid_folder(200);
    let before = app.grid_columns();
    let slider = egui::pos2(app.canvas_rect.right() - 14. - 70., app.canvas_rect.top() + 20.);
    click(&mut app, 1280., slider - egui::vec2(66., 0.), 0.2);
    frame(&mut app, 1280., 0.4, vec![]);
    assert_eq!(app.settings.browsing.tile, crate::persistence::GRID_TILE.0);
    assert!(app.grid_columns() > before, "{} then {}", before, app.grid_columns());
    assert_eq!(crate::persistence::SettingsStore::load(&app.settings.path).browsing.tile, crate::persistence::GRID_TILE.0);
    click(&mut app, 1280., slider + egui::vec2(66., 0.), 0.6);
    frame(&mut app, 1280., 0.8, vec![]);
    assert_eq!(app.settings.browsing.tile, crate::persistence::GRID_TILE.1);
    assert!(app.grid_columns() < before);
}

/// The order is chosen in the grid's strip or the View menu. The filter's
/// photos and the shown photo stay; a photo without the value comes last.
#[test]
fn the_folder_is_put_in_the_chosen_order() {
    let mut app = indexed_folder();
    // Read like the others, and without a capture date.
    app.paths.push(PathBuf::from("d.png"));
    app.metadata.insert(PathBuf::from("d.png"), Metadata::new());
    app.visible = app.paths.clone();
    press(&mut app, egui::Key::G, Modifiers::NONE, 0.);
    let strip = frame(&mut app, 1280., 0.1, vec![]);
    click(&mut app, 1280., find_text(&strip, "File name").expect("the order in use").center(), 0.2);
    let menu = frame(&mut app, 1280., 0.4, vec![]);
    click(&mut app, 1280., find_text(&menu, "Capture date").expect("the menu of orders").center(), 0.5);
    assert_eq!(names(&app.paths), ["c.jpg", "b.jpg", "a.jpg", "d.png"]);
    assert_eq!(names(&app.visible), names(&app.paths));
    assert_eq!(app.current.as_deref(), Some(Path::new("a.jpg")), "the shown photo stays");
    assert!(!app.sorting.waiting);
    let settings = crate::persistence::SettingsStore::load(&app.settings.path).browsing;
    assert_eq!((settings.sort.as_str(), settings.descending), ("captured", false));

    // The other way round; the photo without a date is still last.
    app.sort_by(sorting::SortKey::Captured, true);
    assert_eq!(names(&app.paths), ["a.jpg", "b.jpg", "c.jpg", "d.png"]);
    // What the filter hides stays hidden.
    app.visible.retain(|path| path != Path::new("b.jpg"));
    app.sort_by(sorting::SortKey::Kind, true);
    assert_eq!(names(&app.paths), ["d.png", "a.jpg", "b.jpg", "c.jpg"]);
    assert_eq!(names(&app.visible), ["d.png", "a.jpg", "c.jpg"]);

    // By rating. A rating given afterwards does not move its photo.
    app.visible = app.paths.clone();
    app.reviews.set_rating(Path::new("b.jpg"), 4).unwrap();
    app.reviews.set_rating(Path::new("c.jpg"), 2).unwrap();
    app.sort_by(sorting::SortKey::Rating, true);
    assert_eq!(names(&app.paths), ["b.jpg", "c.jpg", "a.jpg", "d.png"]);
    app.reviews.set_rating(Path::new("d.png"), 5).unwrap();
    frame(&mut app, 1280., 1., vec![]);
    assert_eq!(names(&app.paths), ["b.jpg", "c.jpg", "a.jpg", "d.png"]);
    app.sort_by(sorting::SortKey::Name, true);
    assert_eq!(names(&app.paths), ["d.png", "c.jpg", "b.jpg", "a.jpg"]);
}

/// The direction is the arrow after the order, in the filmstrip's line as
/// in the grid's strip; the menus choose only what to sort by.
#[test]
fn the_arrow_beside_the_order_turns_it_round() {
    let mut app = indexed_folder();
    frame(&mut app, 1280., 0., vec![]);
    let line = frame(&mut app, 1280., 0.1, vec![]);
    let order = find_text(&line, "Sort by File name").expect("the filmstrip's order");
    let arrow = find_text(&line, &icons::SORT_ASCENDING.to_string()).expect("the direction");
    assert!(arrow.left() > order.right() && (arrow.center().y - order.center().y).abs() < 3., "after the order, on its line");
    // Pointed at first, as the pointer comes to it.
    frame(&mut app, 1280., 0.15, vec![Event::PointerMoved(arrow.center())]);
    click(&mut app, 1280., arrow.center(), 0.2);
    assert!(app.settings.browsing.descending);
    assert_eq!(names(&app.paths), ["c.jpg", "b.jpg", "a.jpg"]);
    let line = frame(&mut app, 1280., 0.4, vec![]);
    assert!(find_text(&line, &icons::SORT_DESCENDING.to_string()).is_some());
    click(&mut app, 1280., order.center(), 0.5);
    let menu = frame(&mut app, 1280., 0.7, vec![]);
    assert!(find_text(&menu, "Capture date").is_some(), "the menu is open");
    assert!(find_text(&menu, "Descending").is_none());
    assert_eq!(sorting::SortKey::Name.direction_label(true), "Z to A");
    assert_eq!(sorting::SortKey::Captured.direction_label(true), "Newest first");
}

/// Capture dates that are still being read: the photos are put in order
/// once, when the folder's index is complete.
#[test]
fn an_order_by_capture_date_waits_for_the_folder_to_be_read() {
    let mut app = indexed_folder();
    let late = app.metadata.remove(Path::new("c.jpg")).unwrap();
    // The index is at work on the last photo.
    (app.meta_total, app.meta_done) = (3, 2);
    app.sort_by(sorting::SortKey::Captured, false);
    assert!(app.sorting.waiting);
    assert_eq!(names(&app.paths), ["b.jpg", "a.jpg", "c.jpg"], "what is known so far");
    let generation = app.meta_token.load(Ordering::Relaxed);
    let found = crate::records::Found {
        path: PathBuf::from("c.jpg"),
        stamp: None,
        counted: true,
        answer: crate::records::Answer::Read { details: late, file: None },
    };
    app.meta_tx.send((generation, vec![found], true)).unwrap();
    frame(&mut app, 1280., 0.1, vec![]);
    assert!(!app.sorting.waiting);
    assert_eq!(names(&app.paths), ["c.jpg", "b.jpg", "a.jpg"]);
}

/// A real folder: it opens in the order that is set, and the files'
/// modified dates are read in the background when they are asked for.
#[test]
fn a_folder_opens_in_the_order_in_use_and_sorts_by_date_modified() {
    let folder = std::env::temp_dir().join(format!("photo-desk-sort-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let start = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    for (name, age) in [("one.jpg", 300), ("two.jpg", 100), ("three.jpg", 200)] {
        let file = std::fs::File::create(folder.join(name)).unwrap();
        file.set_modified(start + Duration::from_secs(age)).unwrap();
    }
    let mut app = folder_view();
    app.settings.browsing.descending = true;
    app.open_paths(vec![folder.clone()], false);
    let wait = |app: &mut PhotoApp, done: &dyn Fn(&PhotoApp) -> bool| {
        for step in 0..400 {
            frame(app, 1280., step as f64 * 0.05, vec![]);
            if done(app) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("the folder was not read in time");
    };
    let files = |app: &PhotoApp| app.paths.iter().map(|path| file_name(path)).collect::<Vec<_>>();
    wait(&mut app, &|app| app.paths.len() == 3);
    assert_eq!(files(&app), ["two.jpg", "three.jpg", "one.jpg"], "names, from the end");
    assert_eq!(app.visible, app.paths);
    app.sort_by(sorting::SortKey::Modified, false);
    assert!(app.sorting.waiting);
    wait(&mut app, &|app| !app.sorting.waiting);
    assert_eq!(files(&app), ["two.jpg", "three.jpg", "one.jpg"], "oldest change first");
    app.sort_by(sorting::SortKey::Modified, true);
    assert!(!app.sorting.waiting, "the dates are read once per folder");
    assert_eq!(files(&app), ["one.jpg", "three.jpg", "two.jpg"]);
    let _ = std::fs::remove_dir_all(folder);
}

/// A folder tree on disk: `2023` (no photos), `2024/2 Rügen` (two photos)
/// and `2024/10 Harz` (one).
fn photo_folders(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("photo-desk-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for (folder, photos) in [("2023", 0), ("2024/2 Rügen", 2), ("2024/10 Harz", 1)] {
        std::fs::create_dir_all(root.join(folder)).unwrap();
        for photo in 0..photos {
            std::fs::write(root.join(folder).join(format!("photo{photo}.jpg")), b"").unwrap();
        }
    }
    library::absolute_path(&root).unwrap()
}
/// Frames until `done`, for what a background thread has to read first.
fn until(app: &mut PhotoApp, clock: &mut f64, what: &str, done: impl Fn(&PhotoApp, &FullOutput) -> bool) -> FullOutput {
    for _ in 0..400 {
        *clock += 0.05;
        let output = frame(app, 1280., *clock, vec![]);
        if done(app, &output) {
            // Once more, so that what the last frame changed is drawn.
            *clock += 0.05;
            return frame(app, 1280., *clock, vec![]);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("waited in vain for {what}");
}
/// A row of the folder tree by its name: where its arrow is, and its name.
fn tree_row(output: &FullOutput, name: &str) -> (Pos2, Pos2) {
    let text = find_text(output, name).unwrap_or_else(|| panic!("{name} in the tree"));
    let arrows = [icons::CHEVRON_RIGHT, icons::CHEVRON_DOWN].map(|icon| find_texts(output, &icon.to_string()));
    let in_row = |arrow: &Rect| arrow.left() > text.left() && arrow.left() < 480. && (arrow.center().y - text.center().y).abs() < 8.;
    let arrow = arrows.iter().flatten().find(|arrow| in_row(arrow)).map_or(Pos2::ZERO, Rect::center);
    (arrow, text.center())
}

/// The tree lists a folder's subfolders when it is opened in the tree, shows
/// a folder's photos on a click, and says so when a folder has none. Folders
/// opened this way do not fill the recent folders.
#[test]
fn the_folder_tree_opens_folders_and_reads_only_what_is_opened() {
    let root = photo_folders("tree");
    let mut app = folder_view();
    app.settings.recent_folders.clear();
    app.settings.browsing.roots = vec![root.to_string_lossy().into_owned()];
    let mut clock = 0.;
    let before = app.paths.clone();
    press(&mut app, egui::Key::B, CTRL, 0.);
    let shown = frame(&mut app, 1280., 0.1, vec![]);
    clock += 0.2;
    assert!(app.settings.browsing.folders && find_text(&shown, "Folders").is_some());
    assert!(find_text(&shown, "2024").is_none() && app.folders_open().is_empty(), "nothing is read before it is asked for");

    // The arrow opens the folder in the tree.
    let (arrow, _) = tree_row(&shown, &file_name(&root));
    click(&mut app, 1280., arrow, clock);
    assert_eq!(app.folders_open(), [root.to_string_lossy()]);
    let listed = until(&mut app, &mut clock, "the root's folders", |_, output| find_text(output, "2024").is_some());
    assert!(find_text(&listed, "2023").is_some());
    assert!(app.paths == before && app.folders.current.is_none(), "opening in the tree shows no photos");
    let (arrow, _) = tree_row(&listed, "2024");
    click(&mut app, 1280., arrow, clock + 0.1);
    clock += 0.3;
    let listed = until(&mut app, &mut clock, "the year's folders", |_, output| find_text(output, "10 Harz").is_some());
    let (ruegen, harz) = (tree_row(&listed, "2 Rügen").1, tree_row(&listed, "10 Harz").1);
    assert!(ruegen.y < harz.y, "2 comes before 10");

    // A click on the name shows the folder's photos.
    click(&mut app, 1280., ruegen, clock + 0.1);
    clock += 0.3;
    until(&mut app, &mut clock, "the folder's photos", |app, _| app.paths.len() == 2);
    assert_eq!(app.folders.current.as_deref(), Some(root.join("2024").join("2 Rügen").as_path()));
    assert_eq!(app.settings.last_folder, root.join("2024").join("2 Rügen").to_string_lossy());
    assert!(app.settings.recent_folders.is_empty(), "a walk through the tree is not a list of recent folders");

    // A folder without photos: the photo area says so, and nothing warns.
    let shown = frame(&mut app, 1280., clock + 0.1, vec![]);
    click(&mut app, 1280., tree_row(&shown, "2023").1, clock + 0.2);
    clock += 0.4;
    let empty = until(&mut app, &mut clock, "the empty folder", |app, _| app.paths.is_empty() && app.empty_folder);
    assert!(find_text(&empty, "No photos in this folder").is_some());
    assert!(app.message.is_empty(), "{}", app.message);

    // Opened some other way: the tree follows, and the folder is a recent one.
    app.folders_close_all();
    app.open_paths(vec![root.join("2024").join("10 Harz")], false);
    let followed = until(&mut app, &mut clock, "the tree to follow", |app, output| app.paths.len() == 1 && find_text(output, "10 Harz").is_some());
    assert!(find_text(&followed, "2 Rügen").is_some());
    assert_eq!(app.settings.recent_folders, [root.join("2024").join("10 Harz").to_string_lossy()]);

    // On the map the tree changes the folder, not the view; and a root
    // that lies inside another one is a second row of its own.
    app.settings.preferences.map_layer = "builtin".into();
    app.show_folder_view(FolderView::Map);
    app.settings.browsing.roots.push(root.join("2024").to_string_lossy().into_owned());
    let map = frame(&mut app, 1280., clock + 0.1, vec![]);
    click(&mut app, 1280., tree_row(&map, "2 Rügen").1, clock + 0.2);
    clock += 0.4;
    let twice = until(&mut app, &mut clock, "the folder on the map", |app, _| app.paths.len() == 2);
    assert_eq!(app.folder_view, FolderView::Map);
    assert_eq!(find_texts(&twice, "2024").len(), 2);
    app.settings.browsing.roots.pop();
    let followed = frame(&mut app, 1280., clock + 0.1, vec![]);
    clock += 0.2;

    // Closed again in the tree; removed from it; hidden.
    let (arrow, name) = tree_row(&followed, &file_name(&root));
    click(&mut app, 1280., arrow, clock + 0.1);
    let closed = frame(&mut app, 1280., clock + 0.3, vec![]);
    assert!(find_text(&closed, "2024").is_none());
    right_click(&mut app, name, clock + 0.4);
    let menu = frame(&mut app, 1280., clock + 0.6, vec![]);
    click(&mut app, 1280., find_text(&menu, "Remove from the tree").expect("the root's menu").center(), clock + 0.7);
    let removed = frame(&mut app, 1280., clock + 0.9, vec![]);
    assert!(app.settings.browsing.roots.is_empty());
    assert!(find_text(&removed, &file_name(&root)).is_none());
    assert!(crate::persistence::SettingsStore::load(&app.settings.path).browsing.roots.is_empty());
    press(&mut app, egui::Key::B, CTRL, clock + 1.);
    let hidden = frame(&mut app, 1280., clock + 1.1, vec![]);
    assert!(!app.settings.browsing.folders && find_text(&hidden, "Folders").is_none());
    let _ = std::fs::remove_dir_all(root);
}

/// The tree has its button in the top row (and Ctrl+B), not an entry in
/// the View menu, and it is not shown in the photo view.
#[test]
fn the_folder_tree_has_its_button_and_leaves_the_photo_view_alone() {
    let mut app = strip_folder();
    let bar = frame(&mut app, 1280., 0., vec![]);
    click(&mut app, 1280., find_text(&bar, "View").unwrap().center(), 0.1);
    let menu = frame(&mut app, 1280., 0.3, vec![]);
    assert!(find_text(&menu, "Folder tree").is_none(), "its button is always in sight");
    press(&mut app, egui::Key::Escape, Modifiers::NONE, 0.35);
    press(&mut app, egui::Key::B, CTRL, 0.4);
    let shown = frame(&mut app, 1280., 0.6, vec![]);
    assert!(app.settings.browsing.folders);
    assert!(find_text(&shown, "Folders").is_some() && find_text(&shown, "Add the folder that holds your photos with the button above; its subfolders appear under it.").is_none());
    let canvas = app.canvas_rect;
    assert!(canvas.left() > 150., "the tree takes room on the left: {canvas:?}");
    press(&mut app, egui::Key::E, Modifiers::NONE, 0.8);
    let photo = frame(&mut app, 1280., 0.9, vec![]);
    assert!(app.focused && find_text(&photo, "Folders").is_none());
    assert_eq!(app.canvas_rect.left(), 0.);
}

/// With nothing opened yet, the grid shows the welcome and its buttons, as
/// the photo view does.
#[test]
fn the_grid_welcomes_when_nothing_is_open() {
    let mut app = folder_view();
    app.clear_selection();
    app.paths.clear();
    app.visible.clear();
    press(&mut app, egui::Key::G, Modifiers::NONE, 0.);
    let shown = frame(&mut app, 1280., 0.2, vec![]);
    assert_eq!(app.folder_view, FolderView::Grid);
    assert!(find_text(&shown, &t("canvas.welcome")).is_some());
    assert!(find_text(&shown, "No photos in this folder").is_none());
    // The photo view too, and neither shows what needs photos: no filter,
    // no "0 / 0", no zoom figure (a placeholder's 173152%), no empty
    // filmstrip, and an information panel that says why it is empty.
    app.info = true;
    press(&mut app, egui::Key::G, Modifiers::SHIFT, 0.3);
    frame(&mut app, 1280., 0.4, vec![]);
    let shown = frame(&mut app, 1280., 0.5, vec![]);
    assert_eq!(app.folder_view, FolderView::Photo);
    assert!(app.nothing_open());
    assert!(find_text(&shown, &t("canvas.welcome")).is_some());
    for absent in ["Filter", "Presets", "0 / 0", "RATING AND FLAG"] {
        assert!(find_text(&shown, absent).is_none(), "{absent} with nothing open");
    }
    assert!(find_text_ending(&shown, "%").is_none(), "no zoom figure");
    assert!(app.filmstrip_rect.is_none(), "no empty filmstrip");
    assert!(find_text(&shown, "No photo selected").is_some());
    for button in ["Open a folder", "Choose photos"] {
        let rect = find_text(&shown, button).unwrap_or_else(|| panic!("{button} on the welcome"));
        assert!(app.canvas_rect.contains_rect(rect), "{button} in the photo area");
    }
}

/// In the light appearance the photo area, the floating toolbar and the
/// labels on the photo are light as well. A dark background chosen in the
/// preferences stays, and what lies on it is then drawn dark.
#[test]
fn the_photo_area_follows_the_light_appearance() {
    let mut app = viewer();
    app.settings.preferences.show_ribbon = true;
    app.ctx.set_theme(egui::ThemePreference::Light);
    frame(&mut app, 1280., 0., vec![]);
    let output = frame(&mut app, 1280., 0.1, vec![]);
    let light = &crate::theme::LIGHT;
    assert!(!crate::theme::pal().dark && !app.photo_dark());
    assert!(!filled_around(&output, light.well, app.canvas_rect.shrink(1.)).is_empty(), "a light photo area");
    let toolbar = app.chrome_rect.expect("the floating toolbar");
    let fill = crate::theme::island_fill();
    assert!(fill.r() > 200, "a light toolbar: {fill:?}");
    assert!(!filled_around(&output, fill, toolbar.shrink(6.)).is_empty(), "the toolbar has the light surface");
    // "Always dark" chosen in the preferences: the photo lies on charcoal,
    // and the toolbar over it is dark.
    app.settings.preferences.background = "dark".into();
    frame(&mut app, 1280., 0.2, vec![]);
    let output = frame(&mut app, 1280., 0.3, vec![]);
    assert!(app.photo_dark());
    assert!(!filled_around(&output, crate::theme::DARK.well, app.canvas_rect.shrink(1.)).is_empty());
    let dark_fill = crate::theme::DARK.raised;
    let toolbar = app.chrome_rect.unwrap();
    let island: Vec<Rect> = output_fills(&output).into_iter().filter(|(rect, fill)| rect.contains_rect(toolbar.shrink(6.)) && fill.r() < 60 && fill.a() > 200).map(|(rect, _)| rect).collect();
    assert!(!island.is_empty(), "the toolbar is dark on a dark background (raised {dark_fill:?})");
}

/// Every filled rect drawn, with its fill.
fn output_fills(output: &FullOutput) -> Vec<(Rect, Color32)> {
    fn visit(shape: &egui::Shape, found: &mut Vec<(Rect, Color32)>) {
        match shape {
            egui::Shape::Rect(rect) => found.push((rect.rect, rect.fill)),
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| visit(shape, found)),
            _ => {}
        }
    }
    let mut found = Vec::new();
    output.shapes.iter().for_each(|shape| visit(&shape.shape, &mut found));
    found
}

/// A folder clicked in the tree while positions wait is opened after the
/// answer, and still does not join the recent folders.
#[test]
fn a_tree_click_that_waits_for_an_answer_stays_out_of_the_recent_folders() {
    let root = photo_folders("tree-ask");
    let mut app = folder_view();
    app.settings.recent_folders.clear();
    app.settings.browsing.roots = vec![root.to_string_lossy().into_owned()];
    app.settings.browsing.folders = true;
    app.settings.preferences.write_xmp = true;
    let photo = app.visible[0].clone();
    app.place(&[photo], crate::gps::Position::new(54.3, 13.4));
    let mut clock = 0.2;
    let shown = frame(&mut app, 1280., 0.1, vec![]);
    click(&mut app, 1280., tree_row(&shown, &file_name(&root)).1, clock);
    let Some(place::After::Open(paths, external, true)) = app.place.ask.clone() else {
        panic!("the click waits for the answer: {:?}", app.place.ask);
    };
    app.answer_positions(false, place::After::Open(paths, external, true));
    until(&mut app, &mut clock, "the folder", |app, _| app.paths.len() == 3);
    assert_eq!(app.folders.current.as_deref(), Some(root.as_path()));
    assert!(app.settings.recent_folders.is_empty());
    let _ = std::fs::remove_dir_all(root);
}

/// A right-click menu is as wide as its longest entry, not as wide as egui
/// lets a new menu be while it measures it. Shift+click in the tree shows a
/// run of folders; Ctrl+Shift+click adds one.
#[test]
fn the_folder_menu_fits_its_entries_and_shift_click_shows_a_run() {
    let root = photo_folders("tree-run");
    let mut app = folder_view();
    app.settings.browsing.roots = vec![root.to_string_lossy().into_owned()];
    app.settings.browsing.folders = true;
    let mut clock = 0.2;
    let shown = frame(&mut app, 1280., 0.1, vec![]);
    let (arrow, name) = tree_row(&shown, &file_name(&root));
    right_click(&mut app, name, clock);
    frame(&mut app, 1280., clock + 0.2, vec![]);
    let menu = frame(&mut app, 1280., clock + 0.3, vec![]);
    let entry = find_text(&menu, SHOW_IN_FOLDER).expect("the folder's menu");
    // The menu is the widest area around its entry, and its texts are drawn
    // after it. How wide they are depends on the system's font.
    fn visit(shape: &egui::Shape, entry: Rect, menu: &mut Rect, longest: &mut f32) {
        match shape {
            egui::Shape::Rect(rect) if rect.rect.contains_rect(entry) && rect.rect.width() > menu.width() => (*menu, *longest) = (rect.rect, 0.),
            egui::Shape::Text(text) => *longest = longest.max(text.visual_bounding_rect().right()),
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| visit(shape, entry, menu, longest)),
            _ => {}
        }
    }
    let (mut around, mut longest) = (Rect::NOTHING, 0.);
    menu.shapes.iter().for_each(|shape| visit(&shape.shape, entry, &mut around, &mut longest));
    let beside = around.right() - longest;
    assert!((0. ..18.).contains(&beside), "a menu {} wide has {beside} free beside its longest entry", around.width());
    frame(&mut app, 1280., clock + 0.4, vec![Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
    clock += 0.6;

    // Open the tree down to the year's folders.
    click(&mut app, 1280., arrow, clock);
    clock += 0.2;
    let listed = until(&mut app, &mut clock, "the root's folders", |_, output| find_text(output, "2024").is_some());
    click(&mut app, 1280., tree_row(&listed, "2024").0, clock + 0.1);
    clock += 0.3;
    let listed = until(&mut app, &mut clock, "the year's folders", |_, output| find_text(output, "10 Harz").is_some());
    let (ruegen, harz, before) = (tree_row(&listed, "2 Rügen").1, tree_row(&listed, "10 Harz").1, tree_row(&listed, "2023").1);
    let year = root.join("2024");

    // A click, then Shift+click two rows further: the folders between.
    click(&mut app, 1280., ruegen, clock + 0.1);
    clock += 0.3;
    until(&mut app, &mut clock, "one folder", |app, _| app.paths.len() == 2);
    app.show_home(FolderView::Photo);
    click_with(&mut app, harz, Modifiers::SHIFT, clock + 0.1);
    clock += 0.3;
    until(&mut app, &mut clock, "two folders", |app, _| app.paths.len() == 3);
    assert_eq!(app.folders.chosen, [year.join("2 Rügen"), year.join("10 Harz")]);
    assert_eq!(app.folder_view, FolderView::Photo, "the view stays");
    // From the same start upwards: the run replaces what was shown.
    click_with(&mut app, before, Modifiers::SHIFT, clock + 0.1);
    clock += 0.3;
    until(&mut app, &mut clock, "the run upwards", |app, _| app.folders.chosen.len() == 3);
    assert_eq!(app.folders.chosen, [root.join("2023"), year.clone(), year.join("2 Rügen")]);
    // Ctrl+Shift adds a run to what is shown.
    click(&mut app, 1280., harz, clock + 0.1);
    clock += 0.3;
    until(&mut app, &mut clock, "one folder again", |app, _| app.paths.len() == 1);
    click_with(&mut app, before, Modifiers::SHIFT | CTRL, clock + 0.1);
    clock += 0.3;
    until(&mut app, &mut clock, "the run added", |app, _| app.folders.chosen.len() == 4 && app.paths.len() == 3);
    assert_eq!(app.folders.chosen[0], year.join("10 Harz"));
    let _ = std::fs::remove_dir_all(root);
}

/// A folder opened from the File menu (or dropped, or from Explorer) joins
/// the tree, shown open; one that lies in a folder of the tree only opens
/// the tree down to it; a photo opened on its own does not bring its folder.
#[test]
fn an_opened_folder_joins_the_tree() {
    let root = photo_folders("tree-adopt");
    let other = photo_folders("tree-adopt-other");
    let mut app = folder_view();
    app.settings.browsing.roots.clear();
    app.settings.browsing.folders = true;
    let mut clock = 0.;
    app.open_paths(vec![root.clone()], false);
    let shown = until(&mut app, &mut clock, "the folder in the tree, open", |app, output| app.paths.len() == 3 && find_text(output, "2024").is_some());
    assert_eq!(app.settings.browsing.roots, [root.to_string_lossy()]);
    assert!(find_text(&shown, &file_name(&root)).is_some());
    assert_eq!(crate::persistence::SettingsStore::load(&app.settings.path).browsing.roots, [root.to_string_lossy()], "kept");

    // Inside it: the tree opens down to it, nothing joins. In any spelling,
    // on a disk that takes capitals and small letters for the same.
    let upper = PathBuf::from(root.join("2024").to_string_lossy().to_uppercase());
    app.open_paths(vec![if upper.exists() { upper } else { root.join("2024") }], false);
    until(&mut app, &mut clock, "the folder inside", |app, _| app.paths.len() == 3 && app.folders.current.as_ref().is_some_and(|f| f.ends_with("2024")));
    app.open_paths(vec![root.join("2024").join("2 Rügen")], false);
    until(&mut app, &mut clock, "the folder further inside", |app, _| app.paths.len() == 2 && app.folders.current.as_ref().is_some_and(|f| f.ends_with("2 Rügen")));
    assert_eq!(app.settings.browsing.roots.len(), 1);

    // A photo from somewhere else, as from Explorer: its folder stays out.
    app.open_paths(vec![other.join("2024").join("10 Harz").join("photo0.jpg")], true);
    until(&mut app, &mut clock, "the photo and its folder", |app, _| app.current.as_ref().is_some_and(|p| p.starts_with(&other)) && app.paths.len() == 1);
    assert_eq!(app.settings.browsing.roots.len(), 1);
    let _ = std::fs::remove_dir_all(root);
    let _ = std::fs::remove_dir_all(other);
}

/// A folder shows the photos of the folders inside it, unless that is
/// switched off; Ctrl+click shows several folders together.
#[test]
fn a_folder_comes_with_its_subfolders_and_ctrl_click_shows_several() {
    let root = photo_folders("tree-inside");
    let mut app = folder_view();
    app.settings.browsing.roots = vec![root.to_string_lossy().into_owned()];
    app.settings.browsing.folders = true;
    assert!(app.settings.browsing.subfolders, "subfolders are included unless switched off");
    let mut clock = 0.2;
    let shown = frame(&mut app, 1280., 0.1, vec![]);
    let (arrow, name) = tree_row(&shown, &file_name(&root));
    click(&mut app, 1280., name, clock);
    clock += 0.2;
    until(&mut app, &mut clock, "all photos below the folder", |app, _| app.paths.len() == 3);
    assert_eq!(app.folders.chosen, [root.clone()]);

    // Switched off in the tree's header: only the folder's own photos.
    let shown = frame(&mut app, 1280., clock + 0.1, vec![]);
    // The switch is an icon on the title's line, its middle level with the title's.
    let switch = app.folders.subfolders_at.expect("the subfolder switch");
    let title = find_text(&shown, "Folders").expect("the tree's title");
    assert!((switch.y - title.center().y).abs() < 1.5, "title at {}, switch at {}", title.center().y, switch.y);
    click(&mut app, 1280., switch, clock + 0.2);
    clock += 0.4;
    assert!(!app.settings.browsing.subfolders);
    until(&mut app, &mut clock, "the folder alone", |app, _| app.paths.is_empty() && app.empty_folder);

    // Ctrl+click adds a folder to the shown ones, and takes it away again.
    click(&mut app, 1280., arrow, clock + 0.1);
    clock += 0.3;
    let listed = until(&mut app, &mut clock, "the root's folders", |_, output| find_text(output, "2024").is_some());
    click(&mut app, 1280., tree_row(&listed, "2024").0, clock + 0.1);
    clock += 0.3;
    let listed = until(&mut app, &mut clock, "the year's folders", |_, output| find_text(output, "10 Harz").is_some());
    let (ruegen, harz) = (tree_row(&listed, "2 Rügen").1, tree_row(&listed, "10 Harz").1);
    click(&mut app, 1280., ruegen, clock + 0.1);
    clock += 0.3;
    until(&mut app, &mut clock, "one folder", |app, _| app.paths.len() == 2);
    click_with(&mut app, harz, CTRL, clock + 0.1);
    clock += 0.3;
    until(&mut app, &mut clock, "two folders", |app, _| app.paths.len() == 3);
    assert_eq!(app.folders.chosen.len(), 2);
    click_with(&mut app, ruegen, CTRL, clock + 0.1);
    clock += 0.3;
    until(&mut app, &mut clock, "the other folder", |app, _| app.paths.len() == 1);
    assert_eq!(app.folders.chosen, [root.join("2024").join("10 Harz")]);
    // The last shown folder stays.
    click_with(&mut app, harz, CTRL, clock + 0.1);
    clock += 0.3;
    frame(&mut app, 1280., clock, vec![]);
    assert_eq!(app.folders.chosen.len(), 1);

    // Switched on again from the View menu's command: the shown folder is read again.
    app.open_paths(vec![root.clone()], false);
    until(&mut app, &mut clock, "the folder alone again", |app, _| app.empty_folder);
    app.run_command(Command::Subfolders);
    until(&mut app, &mut clock, "all photos again", |app, _| app.paths.len() == 3);

    // With the folder shown whole, Ctrl+click takes one folder inside it
    // out, and brings it back. The view stays as it is.
    let (year, ruegen_folder, harz_folder) = (root.join("2024"), root.join("2024").join("2 Rügen"), root.join("2024").join("10 Harz"));
    app.show_home(FolderView::Photo);
    let listed = frame(&mut app, 1280., clock + 0.1, vec![]);
    let (ruegen, harz) = (tree_row(&listed, "2 Rügen").1, tree_row(&listed, "10 Harz").1);
    assert!(app.folder_shown(&ruegen_folder) && app.folder_shown(&harz_folder));
    click_with(&mut app, ruegen, CTRL, clock + 0.2);
    clock += 0.4;
    until(&mut app, &mut clock, "without the folder taken out", |app, _| app.paths.len() == 1);
    assert_eq!((app.folders.chosen.clone(), app.folders.left_out.clone()), (vec![root.clone()], vec![ruegen_folder.clone()]));
    assert!(!app.folder_shown(&ruegen_folder) && app.folder_shown(&harz_folder) && app.folder_shown(&year));
    assert_eq!(app.folder_view, FolderView::Photo, "the view stays");
    assert!(app.paths[0].starts_with(&harz_folder));
    click_with(&mut app, ruegen, CTRL, clock + 0.1);
    clock += 0.3;
    until(&mut app, &mut clock, "with it again", |app, _| app.paths.len() == 3);
    assert!(app.folders.left_out.is_empty());
    // The folder around them taken out, one inside it brought back.
    let listed = frame(&mut app, 1280., clock + 0.1, vec![]);
    click_with(&mut app, tree_row(&listed, "2024").1, CTRL, clock + 0.2);
    clock += 0.4;
    until(&mut app, &mut clock, "nothing of the year", |app, _| app.paths.is_empty() && app.empty_folder);
    assert!(!app.folder_shown(&harz_folder));
    click_with(&mut app, harz, CTRL, clock + 0.1);
    clock += 0.3;
    until(&mut app, &mut clock, "one folder of the year", |app, _| app.paths.len() == 1);
    assert_eq!(app.folders.chosen, [root.clone(), harz_folder.clone()]);
    assert!(app.folder_shown(&harz_folder) && !app.folder_shown(&ruegen_folder));
    // A plain click on the folder shows it whole again.
    let listed = frame(&mut app, 1280., clock + 0.1, vec![]);
    click(&mut app, 1280., tree_row(&listed, &file_name(&root)).1, clock + 0.2);
    clock += 0.4;
    until(&mut app, &mut clock, "the whole folder", |app, _| app.paths.len() == 3);
    assert!(app.folders.left_out.is_empty() && app.folders.chosen == [root.clone()]);
    let _ = std::fs::remove_dir_all(root);
}

/// The filmstrip remembers how far it was scrolled. After a long list (a
/// folder with its subfolders) a short one (a folder inside it) ends before
/// that place.
#[test]
fn the_filmstrip_survives_a_much_shorter_list() {
    let mut app = folder_view();
    app.paths = (0..600).map(|photo| PathBuf::from(format!("photo-{photo:04}.jpg"))).collect();
    app.visible = app.paths.clone();
    app.current = app.paths.last().cloned();
    app.show_home(FolderView::Photo);
    for step in 0..6 {
        frame(&mut app, 1280., step as f64 * 0.1, vec![]);
    }
    // Another folder is opened from the grid, where the strip is not drawn.
    app.show_home(FolderView::Grid);
    frame(&mut app, 1280., 1., vec![]);
    app.paths.truncate(2);
    app.visible = app.paths.clone();
    app.current = app.paths.first().cloned();
    frame(&mut app, 1280., 1.1, vec![]);
    app.show_home(FolderView::Photo);
    let shown = frame(&mut app, 1280., 1.2, vec![]);
    frame(&mut app, 1280., 1.3, vec![]);
    let shown = [shown, frame(&mut app, 1280., 1.4, vec![])];
    assert!(shown.iter().any(|output| find_text(output, "photo-0000.jpg").is_some()), "the short list's photos are in the strip");
}

/// A menu that is taller than the window scrolls; its last entry is not lost
/// below the window's edge.
#[test]
fn a_menu_taller_than_the_window_scrolls() {
    WINDOW_HEIGHT.set(300.);
    let mut app = strip_folder();
    let bar = frame(&mut app, 1280., 0., vec![]);
    click(&mut app, 1280., find_text(&bar, "Photos").unwrap().center(), 0.1);
    let menu = frame(&mut app, 1280., 0.3, vec![]);
    let first = find_texts(&menu, "Rating").into_iter().max_by(|a, b| a.top().total_cmp(&b.top())).expect("the Photos menu");
    assert!(first.top() > 44., "the menu hangs under the top row: {first:?}");
    frame(&mut app, 1280., 0.4, vec![Event::PointerMoved(first.center())]);
    let wheel = Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: egui::vec2(0., -30.),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: Modifiers::NONE,
    };
    frame(&mut app, 1280., 0.42, vec![wheel]);
    let mut output = frame(&mut app, 1280., 0.44, vec![]);
    for step in 1..40 {
        output = frame(&mut app, 1280., 0.44 + step as f64 * 0.02, vec![]);
    }
    let last = find_text(&output, SHOW_IN_FOLDER).expect("the menu's last entry");
    assert!(last.bottom() < 300. && last.top() > 44., "{last:?}");
}

/// Trial, the top row as title bar: the window's buttons take the right end
/// of the row, and in a narrow window the view switch shows its icons alone
/// before the row gives up the stretch the window is moved by.
#[test]
fn the_merged_top_row_keeps_a_stretch_to_move_the_window_by() {
    let mut app = strip_folder();
    frame(&mut app, 1280., 0., vec![]);
    assert!(!app.merged() && app.caption_gap.is_none());
    app.settings.preferences.merge_title_bar = true;
    for (step, width) in [1280., 1100., 960.].into_iter().enumerate() {
        frame(&mut app, width, 0.1 + step as f64 * 0.2, vec![]);
        let output = frame(&mut app, width, 0.2 + step as f64 * 0.2, vec![]);
        let (from, to) = app.caption_gap.expect("the row's empty stretch");
        assert!(to - from >= 44., "at {width}: only {from} to {to} is empty");
        // Right of it: at least the zoom menu, information and fullscreen,
        // then the window's three buttons.
        assert!(to <= width - 3. * 46. - 130., "at {width}: the stretch ends at {to}");
        assert!(from > find_text(&output, "Help").unwrap().right());
    }
    // Not in fullscreen, where there is no title bar to stand in for.
    app.set_window_fullscreen(true);
    assert!(!app.merged());
}

/// The row's buttons and its empty stretch are where they are drawn, also
/// with a question open, and what they take does not reach the app.
#[cfg(not(windows))]
#[test]
fn the_merged_top_row_closes_and_moves_the_window() {
    let mut app = strip_folder();
    app.ctx.add_plugin(crate::caption::Frames::default());
    app.settings.preferences.merge_title_bar = true;
    frame(&mut app, 1280., 0., vec![]);
    let asked = |app: &mut PhotoApp, time: f64, events: Vec<Event>| {
        frame(app, 1280., time, events).viewport_output[&egui::ViewportId::ROOT].commands.clone()
    };
    let mouse = |pos: Pos2, pressed: bool| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    let close = egui::pos2(1280. - 23., 22.);
    let (from, to) = app.caption_gap.expect("the row's empty stretch");
    let free = egui::pos2((from + to) / 2., 22.);
    let pull = |time: f64| (time, vec![Event::PointerMoved(free), mouse(free, true), Event::PointerMoved(free + egui::vec2(9., 0.))]);
    let (time, events) = pull(1.);
    assert!(asked(&mut app, time, events).contains(&egui::ViewportCommand::StartDrag));
    assert!(!app.ctx.input(|input| input.pointer.any_down()), "the desktop has the mouse now");
    assert!(asked(&mut app, 2., vec![mouse(close, true), mouse(close, false)]).contains(&egui::ViewportCommand::Close));
    // In the focused view the strip has them, higher up.
    app.focused = true;
    asked(&mut app, 3., vec![]);
    let close = egui::pos2(close.x, 16.);
    assert!(asked(&mut app, 4., vec![mouse(close, true), mouse(close, false)]).contains(&egui::ViewportCommand::Close));
    // In fullscreen there is no row, and the corner is the photo's.
    app.set_window_fullscreen(true);
    asked(&mut app, 5., vec![]);
    assert!(!asked(&mut app, 6., vec![mouse(close, true), mouse(close, false)]).contains(&egui::ViewportCommand::Close));
}

/// A keyword's row in the tree: the lowest place its name is drawn (the
/// chips above the tree name the photo's keywords too).
fn tree_name(output: &FullOutput, name: &str) -> Rect {
    find_texts(output, name)
        .into_iter()
        .max_by(|a, b| a.top().total_cmp(&b.top()))
        .unwrap_or_else(|| panic!("{name} in the keyword tree"))
}

/// As in digiKam: a keyword is dragged onto another to go below it, and
/// the photos shown follow, once the dialog has a yes. One that no photo
/// has moves at once; the search row takes one to the top; Esc lets go.
#[test]
fn a_keyword_is_dragged_into_another_and_the_photos_follow() {
    use crate::keywords::Step;
    let mut app = keyword_panel();
    app.change_keywords(vec![Step::Add(keyword("Wald"))]);
    let output = frame(&mut app, 1280., 0.5, vec![]);
    let (from, to) = (tree_name(&output, "Wald").center(), tree_name(&output, "Bauwerk").center());
    drag(&mut app, from, to, 0.6);
    assert!(app.kw.list.contains(&keyword("Wald")), "not before the yes");
    let output = frame_showing(&mut app, "Move “Wald” into “Bauwerk”?", 0.9);
    assert!(find_text(&output, "1 photo in the folders shown is changed.").is_some());
    assert!(find_text_ending(&output, "with its subfolders.").is_some(), "the dialog says which photos change");
    click(&mut app, 1280., find_text(&output, "Move").expect("the Move button").center(), 1.0);
    assert!(app.kw.confirm.is_none());
    assert_eq!(keywords_of_current(&app), ["Bauwerk/Wald", "Bauwerk"]);
    assert!(app.kw.list.contains(&keyword("Bauwerk/Wald")) && !app.kw.list.contains(&keyword("Wald")));
    // Ctrl+Z puts the photo and the list back; the move is then done again.
    app.undo_keywords();
    assert_eq!(keywords_of_current(&app), ["Wald"]);
    assert!(app.kw.list.contains(&keyword("Wald")) && !app.kw.list.contains(&keyword("Bauwerk/Wald")));
    app.move_keyword(&keyword("Wald"), &keyword("Bauwerk"));
    assert!(app.kw.list.contains(&keyword("Bauwerk/Wald")));

    // Dropped on the search row, a keyword no photo has goes to the top at once.
    let output = frame(&mut app, 1280., 1.2, vec![]);
    let search = find_text(&output, "Search the keyword list").expect("the search row");
    drag(&mut app, tree_name(&output, "Turm").center(), search.center(), 1.3);
    assert!(app.kw.confirm.is_none());
    assert!(app.kw.list.contains(&keyword("Turm")) && !app.kw.list.contains(&keyword("Bauwerk/Turm")));

    // Not into itself or a keyword below it.
    let output = frame(&mut app, 1280., 1.6, vec![]);
    drag(&mut app, tree_name(&output, "Bauwerk").center(), tree_name(&output, "Halle").center(), 1.7);
    assert!(app.kw.confirm.is_none() && app.kw.list.contains(&keyword("Bauwerk/Halle")));

    // Esc lets go of a drag: nothing moves.
    let output = frame(&mut app, 1280., 2.0, vec![]);
    let (from, to) = (tree_name(&output, "Halle").center(), tree_name(&output, "Turm").center());
    let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    frame(&mut app, 1280., 2.1, vec![Event::PointerMoved(from)]);
    frame(&mut app, 1280., 2.11, vec![button(from, true)]);
    for step in 1..=5 {
        frame(&mut app, 1280., 2.11 + step as f64 * 0.02, vec![Event::PointerMoved(from + (to - from) * (step as f32 / 5.))]);
    }
    press(&mut app, egui::Key::Escape, Modifiers::NONE, 2.3);
    frame(&mut app, 1280., 2.35, vec![button(to, false)]);
    frame(&mut app, 1280., 2.4, vec![]);
    assert!(app.kw.confirm.is_none() && app.kw.list.contains(&keyword("Bauwerk/Halle")), "Esc cancelled the drag");
    assert!(app.folder_view == FolderView::Photo || app.focused, "Esc did nothing else");
}

/// "Delete…" takes a keyword and those below it off the shown photos and out
/// of the list, after a yes, and not while the photos are still being read.
#[test]
fn a_keyword_is_deleted_from_the_shown_photos_and_the_list() {
    use crate::keywords::Step;
    let mut app = keyword_panel();
    app.change_keywords(vec![Step::Add(keyword("Bauwerk/Turm"))]);
    let delete = |app: &mut PhotoApp, time: f64| {
        let output = frame(app, 1280., time, vec![]);
        right_click(app, tree_name(&output, "Bauwerk").center(), time + 0.1);
        let menu = frame_showing(app, "Delete…", time + 0.2);
        click(app, 1280., find_text(&menu, "Delete…").expect("Delete… in the menu").center(), time + 0.3);
    };
    app.review_import_running = true;
    delete(&mut app, 0.5);
    assert!(app.kw.confirm.is_none());
    assert_eq!(app.message, "The photos' keywords are still being read. Try again in a moment.");
    app.review_import_running = false;

    delete(&mut app, 1.0);
    let dialog = frame_showing(&mut app, "Delete “Bauwerk”?", 1.5);
    assert!(find_text(&dialog, "The 2 keywords below it go too.").is_some());
    assert!(find_text(&dialog, "It is taken off 1 photo in the folders shown.").is_some());
    click(&mut app, 1280., find_text(&dialog, "Delete").expect("the Delete button").center(), 1.6);
    assert!(keywords_of_current(&app).is_empty());
    assert!(!app.kw.list.contains(&keyword("Bauwerk")) && !app.kw.list.contains(&keyword("Bauwerk/Turm")));
    assert!(app.kw.list.contains(&keyword("Wald")));
    // Undone, it is back on the photo, and the list is as it was, with the
    // keyword below it that no photo had.
    app.undo_keywords();
    assert_eq!(keywords_of_current(&app), ["Bauwerk", "Bauwerk/Turm"]);
    assert!(app.kw.list.contains(&keyword("Bauwerk/Turm")) && app.kw.list.contains(&keyword("Bauwerk/Halle")));
    // A keyword no photo has is deleted at once from the list; Ctrl+Z still
    // brings it back.
    delete_wald(&mut app, 2.0);
    let dialog = frame_showing(&mut app, "Delete “Wald”?", 2.5);
    click(&mut app, 1280., find_text(&dialog, "Delete").expect("the Delete button").center(), 2.6);
    assert!(!app.kw.list.contains(&keyword("Wald")));
    app.undo_keywords();
    assert!(app.kw.list.contains(&keyword("Wald")));
    assert_eq!(app.message, "Keyword list change undone");
}

/// Renaming changes the list and the shown photos; Ctrl+Z puts both back,
/// also for a keyword that is only a name in the list.
#[test]
fn a_renamed_keyword_comes_back_with_ctrl_z() {
    use crate::keywords::Step;
    let sorted = |app: &PhotoApp| {
        let mut names = keywords_of_current(app);
        names.sort();
        names
    };
    let mut app = keyword_panel();
    app.change_keywords(vec![Step::Add(keyword("Bauwerk/Turm"))]);
    app.rename_keyword(&keyword("Bauwerk/Turm"), "Wachturm");
    assert_eq!(sorted(&app), ["Bauwerk", "Bauwerk/Wachturm"]);
    assert!(app.kw.list.contains(&keyword("Bauwerk/Wachturm")) && !app.kw.list.contains(&keyword("Bauwerk/Turm")));
    app.undo_keywords();
    assert_eq!(sorted(&app), ["Bauwerk", "Bauwerk/Turm"]);
    assert!(app.kw.list.contains(&keyword("Bauwerk/Turm")) && !app.kw.list.contains(&keyword("Bauwerk/Wachturm")));

    app.rename_keyword(&keyword("Wald"), "Forst");
    assert!(app.kw.list.contains(&keyword("Forst")) && !app.kw.list.contains(&keyword("Wald")));
    app.undo_keywords();
    assert!(app.kw.list.contains(&keyword("Wald")) && !app.kw.list.contains(&keyword("Forst")));
    assert_eq!(app.message, "Keyword list change undone");
}

/// Every change to the list is one Ctrl+Z can take back, so an older
/// snapshot never wipes a later change.
#[test]
fn ctrl_z_takes_back_the_last_list_change_and_no_older_one() {
    use crate::keywords::Step;
    let mut app = keyword_panel();
    // Delete a keyword that is only in the list, then make a new one: Ctrl+Z
    // takes back the new one, and the deleted one stays deleted.
    app.delete_keyword(&keyword("Wald"));
    app.create_keyword(Vec::new(), "Fluss");
    assert!(app.kw.list.contains(&keyword("Fluss")));
    app.undo_keywords();
    assert!(!app.kw.list.contains(&keyword("Fluss")) && !app.kw.list.contains(&keyword("Wald")));
    assert_eq!(app.message, "Keyword list change undone");

    // A keyword typed for a photo joins the list; Ctrl+Z takes it off both.
    app.change_keywords(vec![Step::Add(keyword("Fluss/Ufer"))]);
    assert!(keywords_of_current(&app).contains(&"Fluss/Ufer".to_owned()));
    assert!(app.kw.list.contains(&keyword("Fluss/Ufer")));
    app.undo_keywords();
    assert!(keywords_of_current(&app).is_empty());
    assert!(!app.kw.list.contains(&keyword("Fluss")));

    // What the folder reader adds after a list change ends that change's undo.
    app.delete_keyword(&keyword("Natur/See"));
    let (tx, rx) = std::sync::mpsc::channel();
    app.kw.folder_rx = Some(rx);
    let mut found = crate::keywords::KeywordSet::default();
    found.add(&keyword("Fluss/Ufer"));
    tx.send((vec![found], Some(1))).unwrap();
    app.poll_keyword_folder();
    app.undo_keywords();
    assert!(app.kw.list.contains(&keyword("Fluss/Ufer")), "the keyword read stays");
    assert!(!app.kw.list.contains(&keyword("Natur/See")));
    assert_eq!(app.message, "No keyword change to undo");
}

fn delete_wald(app: &mut PhotoApp, time: f64) {
    let output = frame(app, 1280., time, vec![]);
    right_click(app, tree_name(&output, "Wald").center(), time + 0.1);
    let menu = frame_showing(app, "Delete…", time + 0.2);
    click(app, 1280., find_text(&menu, "Delete…").expect("Delete… in the menu").center(), time + 0.3);
}

/// Keywords that the photos carry do not join the list by themselves; the
/// list menu adds them on request.
#[test]
fn keywords_on_the_photos_join_the_list_only_when_asked() {
    let mut app = keyword_panel();
    let current = app.current.clone().unwrap();
    let mut set = crate::keywords::KeywordSet::default();
    set.add(&keyword("Fluss/Ufer"));
    app.keywords_read(current, set);
    let output = frame(&mut app, 1280., 0.5, vec![]);
    assert!(find_text(&output, "Ufer").is_some(), "the photo's chip shows it");
    assert!(!app.kw.list.contains(&keyword("Fluss/Ufer")), "the list does not take it in");
    let output = frame(&mut app, 1280., 0.6, vec![]);
    click(&mut app, 1280., list_chip(&output, "Keywords"), 0.7);
    let menu = frame_showing(&mut app, "Add the keywords of the folders shown", 0.8);
    click(&mut app, 1280., find_text(&menu, "Add the keywords of the folders shown").unwrap().center(), 0.9);
    assert!(app.kw.list.contains(&keyword("Fluss/Ufer")));
    assert_eq!(app.message, "2 keywords added to the list");
}

/// The preferences: a list of sections, each with its settings in rows.
/// A click on a switch's row changes the draft; Save keeps it, Cancel not.
#[test]
fn preferences_are_grouped_in_sections_and_saved() {
    let mut app = folder_view();
    assert!(app.settings.preferences.write_xmp);
    let open = |app: &mut PhotoApp| {
        let preferences = app.settings.preferences.clone();
        app.dialogs.open_preferences(&preferences);
    };
    open(&mut app);
    let output = frame_showing(&mut app, "Date format", 0.5);
    for name in ["General", "Appearance", "Viewing", "Info overlay", "Files", "Keyboard", "System"] {
        assert!(find_text(&output, name).is_some(), "{name} in the list of sections");
    }
    assert!(find_text(&output, "Date format").is_some() && find_text(&output, "Number format").is_some());
    let sections = [
        ("Appearance", &["Color mode", "Photo background", "Top row in place of the title bar (trial)", "Always show the toolbar over the photo"][..]),
        ("Viewing", &["Photo sizing", "Start photos in fullscreen", EXTERNAL_FOCUSED, "Keep the shown photo in the middle of the filmstrip", "Slideshow interval"]),
        ("Info overlay", &["Position", "Set 1", "Set 2"]),
        ("Keyboard", &["Keyboard shortcuts", "Change…"]),
        ("System", &[OPEN_BY_DOUBLE_CLICK.0, OPEN_BY_DOUBLE_CLICK.1, "Export…", "Import…"]),
        ("Files", &["Save ratings, flags, keywords and positions in the photo files", "Develop RAW sensor data when zooming past the camera preview"]),
    ];
    let mut time = 0.6;
    for (section, settings) in sections {
        let output = frame(&mut app, 1280., time, vec![]);
        click(&mut app, 1280., find_texts(&output, section)[0].center(), time + 0.05);
        let output = frame(&mut app, 1280., time + 0.1, vec![]);
        for setting in settings {
            // This one exists on Windows only.
            let elsewhere = setting.contains("title bar");
            assert_eq!(find_text(&output, setting).is_some(), cfg!(windows) || !elsewhere, "{setting} under {section}");
        }
        time += 0.2;
    }
    // Files is shown: its first switch goes off with a click on its row.
    let output = frame(&mut app, 1280., time, vec![]);
    let title = find_text(&output, "Save ratings, flags, keywords and positions in the photo files").unwrap();
    click(&mut app, 1280., title.center(), time + 0.05);
    assert!(!app.dialogs.draft_preferences.write_xmp && app.settings.preferences.write_xmp, "only the draft");
    let output = frame(&mut app, 1280., time + 0.1, vec![]);
    click(&mut app, 1280., find_text(&output, "Cancel").unwrap().center(), time + 0.15);
    assert!(!app.dialogs.busy() && app.settings.preferences.write_xmp, "Cancel keeps what was");
    // Opened again, at the section seen last; this time saved.
    open(&mut app);
    let output = frame_showing(&mut app, "Files", time + 0.3);
    let title = find_text(&output, "Save ratings, flags, keywords and positions in the photo files").expect("Files again");
    click(&mut app, 1280., title.center(), time + 0.35);
    let output = frame(&mut app, 1280., time + 0.4, vec![]);
    click(&mut app, 1280., find_text(&output, "Save preferences").unwrap().center(), time + 0.45);
    frame(&mut app, 1280., time + 0.5, vec![]);
    assert!(!app.dialogs.busy() && !app.settings.preferences.write_xmp);
}

/// The chip that names the keyword list in use (its menu opens from it),
/// on the line of its label.
fn list_chip(output: &FullOutput, name: &str) -> Pos2 {
    let label = find_text(output, "List").expect("the list's label");
    find_texts(output, name)
        .into_iter()
        .find(|rect| (rect.top() - label.top()).abs() < 1.5 && rect.left() > label.right())
        .unwrap_or_else(|| panic!("the chip naming {name}: label {label:?}, found {:?}", find_texts(output, name)))
        .center()
}

/// Lists like Animals and People: made from the menu, each with its own
/// tree; a keyword moves to another list from its menu.
#[test]
fn keyword_lists_are_made_switched_and_keywords_moved_between_them() {
    let mut app = keyword_panel();
    let output = frame(&mut app, 1280., 0.5, vec![]);
    click(&mut app, 1280., list_chip(&output, "Keywords"), 0.6);
    let menu = frame_showing(&mut app, "New list…", 0.7);
    click(&mut app, 1280., find_text(&menu, "New list…").unwrap().center(), 0.8);
    let dialog = frame_showing(&mut app, "New keyword list", 0.9);
    assert!(find_text(&dialog, "Name, for example Animals or People").is_some());
    type_text(&mut app, "Tiere", 1.0);
    press(&mut app, egui::Key::Enter, Modifiers::NONE, 1.1);
    let output = frame(&mut app, 1280., 1.2, vec![]);
    assert!(app.kw.confirm.is_none());
    assert_eq!(app.kw.list.active_name(), "Tiere");
    assert!(find_text_starting(&output, "This list is empty.").is_some(), "a new list starts empty");
    assert!(find_text(&output, "Turm").is_none());

    // Back to the first list; Turm goes to the new one from its menu.
    click(&mut app, 1280., list_chip(&output, "Tiere"), 1.3);
    let menu = frame_showing(&mut app, "New list…", 1.4);
    let first = find_texts(&menu, "Keywords").into_iter().max_by(|a, b| a.top().total_cmp(&b.top())).unwrap();
    click(&mut app, 1280., first.center(), 1.5);
    assert_eq!(app.kw.list.active_name(), "Keywords");
    let output = frame(&mut app, 1280., 1.6, vec![]);
    right_click(&mut app, tree_name(&output, "Turm").center(), 1.7);
    let menu = frame_showing(&mut app, "Move to list", 1.8);
    let entry = find_text(&menu, "Move to list").unwrap().center();
    frame(&mut app, 1280., 1.9, vec![Event::PointerMoved(entry)]);
    click(&mut app, 1280., entry, 2.0);
    let submenu = frame_showing(&mut app, "Tiere", 2.1);
    let opener = find_text(&submenu, "Move to list").unwrap();
    assert_eq!(filled_around(&submenu, crate::theme::pal().button_hover, opener).len(), 1, "lit while its lists show");
    click(&mut app, 1280., find_text(&submenu, "Tiere").unwrap().center(), 2.2);
    assert!(!app.kw.list.contains(&keyword("Bauwerk/Turm")) && app.kw.list.contains(&keyword("Bauwerk/Halle")));
    assert_eq!(app.message, "“Bauwerk / Turm” moved to the list “Tiere”");
    assert!(app.kw.list.use_list(1));
    assert!(app.kw.list.contains(&keyword("Bauwerk/Turm")));
}

/// The button beside the search names a keyword at the top; a keyword's
/// menu names one below it. Neither goes onto a photo.
#[test]
fn new_keywords_are_named_in_the_tree_without_touching_a_photo() {
    let mut app = keyword_panel();
    frame(&mut app, 1280., 0.5, vec![]);
    let new = app.kw.new_at.expect("the button for a new keyword");
    click(&mut app, 1280., new, 0.6);
    type_text(&mut app, "Natur", 0.7);
    press(&mut app, egui::Key::Enter, Modifiers::NONE, 0.8);
    assert!(app.kw.list.contains(&keyword("Natur")));
    let output = frame(&mut app, 1280., 0.9, vec![]);
    right_click(&mut app, tree_name(&output, "Natur").center(), 1.0);
    let menu = frame_showing(&mut app, "New keyword below…", 1.1);
    click(&mut app, 1280., find_text(&menu, "New keyword below…").unwrap().center(), 1.2);
    frame(&mut app, 1280., 1.3, vec![]);
    type_text(&mut app, "See", 1.4);
    press(&mut app, egui::Key::Enter, Modifiers::NONE, 1.5);
    assert!(app.kw.list.contains(&keyword("Natur/See")));
    assert!(keywords_of_current(&app).is_empty(), "no photo gets them");
    // The tree shows it below its parent, one level in.
    let output = frame(&mut app, 1280., 1.6, vec![]);
    let (parent, child) = (tree_name(&output, "Natur"), tree_name(&output, "See"));
    assert!(child.top() > parent.top() && child.left() - parent.left() > 10., "{parent:?} {child:?}");
    // Esc leaves the field: nothing is named, and Esc does nothing else.
    let before = (app.folder_view, app.focused, app.info, app.current.clone());
    click(&mut app, 1280., new, 1.7);
    let field = frame(&mut app, 1280., 1.75, vec![]);
    assert!(find_text(&field, on("Name, then Enter", "Name, then Return", "Name, then Enter")).is_some(), "the field is open");
    type_text(&mut app, "Wüste", 1.8);
    press(&mut app, egui::Key::Escape, Modifiers::NONE, 1.9);
    let output = frame(&mut app, 1280., 2.0, vec![]);
    assert!(find_text(&output, on("Name, then Enter", "Name, then Return", "Name, then Enter")).is_none() && find_text(&output, "Wüste").is_none(), "the field is gone");
    assert!(!app.kw.list.contains(&keyword("Wüste")), "nothing was named");
    assert_eq!((app.folder_view, app.focused, app.info, app.current.clone()), before, "Esc did nothing else");
}

/// The filmstrip moves only when the shown photo would leave it, and then
/// just far enough, as in Lightroom; kept in the middle when that is chosen.
#[test]
fn the_filmstrip_moves_only_as_far_as_it_must_unless_it_keeps_the_photo_in_the_middle() {
    let mut app = folder_view();
    app.paths = (0..60).map(|i| PathBuf::from(format!("p{i:02}.jpg"))).collect();
    app.visible = app.paths.clone();
    app.current = Some(app.paths[0].clone());
    frame(&mut app, 1280., 0., vec![]);
    let mut clock = 0.05;
    let start = tile(&mut app, "p01.jpg", clock);
    let step = |app: &mut PhotoApp, clock: &mut f64| {
        press(app, egui::Key::ArrowRight, Modifiers::NONE, *clock);
        for _ in 0..30 {
            *clock += 0.02;
            frame(app, 1280., *clock, vec![]);
        }
    };
    for _ in 0..3 {
        step(&mut app, &mut clock);
    }
    assert_eq!(app.current.as_deref(), Some(Path::new("p03.jpg")));
    assert_eq!(tile(&mut app, "p01.jpg", clock).x, start.x, "the strip stays while the photo is in it");
    // On to where the strip has to move: it moves less than a tile, and
    // the photo is at its right end.
    let strip = app.filmstrip_rect.expect("the filmstrip");
    let mut index = 3;
    while tile(&mut app, "p01.jpg", clock).x == start.x {
        step(&mut app, &mut clock);
        index += 1;
        assert!(index < 20, "the strip never moved");
    }
    let moved = start.x - tile(&mut app, "p01.jpg", clock).x;
    assert!(moved > 0. && moved < 126., "just far enough: {moved}");
    let shown = tile(&mut app, &format!("p{index:02}.jpg"), clock);
    assert!(shown.x > strip.right() - 130. && shown.x < strip.right(), "at the right end, at {}", shown.x);
    app.settings.preferences.filmstrip_centred = true;
    step(&mut app, &mut clock);
    let shown = tile(&mut app, &format!("p{:02}.jpg", index + 1), clock);
    assert!((shown.x - strip.center().x).abs() < 70., "in the middle: {} of {:?}", shown.x, strip.x_range());
}

/// View → Keywords under thumbnails: each photo's keywords under its name,
/// the deepest ones by their own name, in the grid and the filmstrip.
#[test]
fn keywords_show_under_the_thumbnails_when_asked_for() {
    use crate::keywords::KeywordSet;
    let mut app = grid_folder(6);
    let mut set = KeywordSet::default();
    set.add(&keyword("Bauwerk/Leuchtturm"));
    set.add(&keyword("Küste"));
    app.kw.photos.insert(app.paths[1].clone(), set);
    let output = frame(&mut app, 1280., 0.1, vec![]);
    assert!(find_text(&output, "Leuchtturm, Küste").is_none(), "off at first");
    app.run_command(Command::TileKeywords);
    assert!(app.settings.preferences.tile_keywords);
    let output = frame(&mut app, 1280., 0.2, vec![]);
    let line = find_text(&output, "Leuchtturm, Küste").expect("the keywords under the thumbnail");
    let name = find_texts(&output, "g001.jpg").into_iter().min_by(|a, b| a.left().total_cmp(&b.left())).unwrap();
    assert!(line.top() >= name.bottom() - 1. && (line.left() - name.left()).abs() < 2., "under the name: {line:?} {name:?}");
    // The filmstrip at its usual height has room for them too.
    app.run_command(Command::Photo);
    frame(&mut app, 1280., 0.3, vec![]);
    let output = frame(&mut app, 1280., 0.4, vec![]);
    let strip = app.filmstrip_rect.expect("the filmstrip");
    let line = find_text(&output, "Leuchtturm, Küste").expect("the keywords in the filmstrip");
    let name = find_texts(&output, "g001.jpg").into_iter().find(|rect| strip.contains_rect(*rect)).expect("the tile's name");
    assert!(strip.contains_rect(line), "inside the strip: {line:?} {strip:?}");
    assert!(line.top() >= name.bottom() - 1. && (line.left() - name.left()).abs() < 2., "under the name: {line:?} {name:?}");
}

/// A name ends inside its tile, however narrow the strip's height makes it and
/// whatever the letters' width; resting the pointer on a cut one tells it
/// whole. In the grid's large tiles a long name has the room it needs.
#[test]
fn a_long_file_name_ends_inside_its_tile() {
    let long = "panorama-midnight-sun-over-the-bay-0123.jpg";
    let mut app = grid_folder(6);
    app.paths[1] = long.into();
    app.visible = app.paths.clone();
    app.settings.browsing.tile = crate::persistence::GRID_TILE.1;
    let output = frame(&mut app, 1280., 0.1, vec![]);
    assert!(whole_text(&output, long, app.canvas_rect).is_some(), "whole in a large tile of the grid");

    app.run_command(Command::Photo);
    let mut time = 0.2;
    for wide in [false, true] {
        if wide {
            wide_letters(&app.ctx);
        }
        for (keywords, height) in [(false, 120.), (false, 150.), (true, 150.), (true, 300.)] {
            app.settings.preferences.tile_keywords = keywords;
            app.settings.preferences.filmstrip_height = height;
            for _ in 0..3 {
                frame(&mut app, 1280., time, vec![Event::PointerGone]);
                time += 0.1;
            }
            let output = frame(&mut app, 1280., time, vec![]);
            let strip = app.filmstrip_rect.expect("the filmstrip");
            let at = |name: &str| find_texts(&output, name).into_iter().find(|rect| strip.contains_rect(*rect)).expect("the tile's name");
            let (name, next) = (at(long), at("g002.jpg"));
            // Between the two names are the margins of both tiles.
            assert!(name.right() <= next.left() - 16., "keywords {keywords}, height {height}, wide {wide}: {name:?} {next:?}");
            let whole = whole_text(&output, long, strip).is_some();
            assert!(whole || name.right() > next.left() - 40., "uses the room there is: {name:?} {next:?}");
            time += 0.1;
        }
    }
    app.settings.preferences.filmstrip_height = 150.;
    frame(&mut app, 1280., time, vec![]);
    let output = frame(&mut app, 1280., time + 0.1, vec![]);
    let strip = app.filmstrip_rect.expect("the filmstrip");
    let name = find_texts(&output, long).into_iter().find(|rect| strip.contains_rect(*rect)).expect("the tile's name");
    assert!(whole_text(&output, long, Rect::EVERYTHING).is_none(), "cut");
    frame(&mut app, 1280., time + 0.2, vec![Event::PointerMoved(name.center())]);
    frame(&mut app, 1280., time + 1.5, vec![]);
    let output = frame(&mut app, 1280., time + 1.6, vec![]);
    assert!(whole_text(&output, long, Rect::EVERYTHING).is_some(), "whole beside the pointer");
}

/// The side panel keeps its width while the Keywords tab shows: no row of
/// the tab is wider than the room it is given.
#[test]
fn the_keywords_tab_does_not_widen_the_panel() {
    let mut app = keyword_panel();
    let mut edges = Vec::new();
    for step in 0..8 {
        let output = frame(&mut app, 1280., 1.0 + step as f64 * 0.05, vec![]);
        edges.push(find_text(&output, "Information").expect("the panel's tabs").left());
    }
    assert!(edges.windows(2).all(|pair| pair[0] == pair[1]), "the panel's left edge moved: {edges:?}");
}

/// The background preparing shows as a ring beside the tree's title, level
/// with it; resting the pointer on it tells how many photos are done. While
/// nothing is prepared there is no ring.
#[test]
fn the_preparing_is_a_ring_beside_the_tree_title_with_the_count_on_hover() {
    let mut app = folder_view();
    app.capture_sample_folders();
    frame(&mut app, 1280., 0., vec![]);
    let shown = frame(&mut app, 1280., 0.1, vec![]);
    let title = find_text(&shown, "Folders").expect("the tree's title");
    let ring = app.folders.ring_at.expect("the ring");
    assert!((ring.y - title.center().y).abs() < 1.5, "title at {}, ring at {}", title.center().y, ring.y);
    assert!(ring.x > title.right() && ring.x < title.right() + 24., "title ends at {}, ring at {}", title.right(), ring.x);
    assert!(find_text_starting(&shown, "Making thumbnails").is_none(), "no line under the tree");

    let mut time = 0.2;
    frame(&mut app, 1280., time, vec![Event::PointerMoved(ring)]);
    let tip = loop {
        time += 0.1;
        let output = frame(&mut app, 1280., time, vec![]);
        if let Some(tip) = find_text_starting(&output, "Making thumbnails: 1,284 of 3,907 photos\n") {
            break tip;
        }
        assert!(time < 3., "no tooltip with the count");
    };
    assert!(tip.top() > ring.y, "the tooltip opens below the ring");

    app.prepare_sample = None;
    frame(&mut app, 1280., time + 0.1, vec![Event::PointerGone]);
    assert_eq!(app.folders.ring_at, None, "no ring while nothing is prepared");
}

/// The ring and its tooltip's first line for this progress of the preparer.
fn ring_for(app: &mut PhotoApp, state: crate::prepare::State, phase: crate::prepare::Phase, done: usize, total: usize) -> Option<(controls::Ring, String)> {
    app.prepare_sample = Some(crate::prepare::Progress { state, phase, done, total, ..Default::default() });
    app.prepare_status()
}

/// The ring is one sweep over both steps, the details first; it greys
/// while the preparer waits, warns when the store is full, and is gone
/// once the work is done.
#[test]
fn the_ring_follows_the_preparer_through_its_states() {
    use crate::prepare::{Phase, State};
    use controls::Ring;
    let mut app = folder_view();
    let share = |found: Option<(Ring, String)>| match found {
        Some((Ring::Working(share) | Ring::Waiting(share), _)) => share,
        other => panic!("no share in {other:?}"),
    };
    let close = |share: Option<f32>, expected: f32| share.is_some_and(|share| (share - expected).abs() < 1e-6);

    let listing = ring_for(&mut app, State::Listing, Phase::Records, 0, 0);
    assert_eq!(listing, Some((Ring::Working(None), "Looking for photos in the tree's folders".into())));
    let waiting = ring_for(&mut app, State::Paused, Phase::Records, 0, 0);
    assert_eq!(waiting, Some((Ring::Waiting(None), "Looking for photos in the tree's folders · paused while photos load".into())));

    let details = ring_for(&mut app, State::Preparing, Phase::Records, 50, 100);
    assert_eq!(details.as_ref().map(|(_, line)| line.as_str()), Some("Reading details: 50 of 100 photos"));
    assert!(close(share(details), 0.075));
    assert!(close(share(ring_for(&mut app, State::Preparing, Phase::Records, 100, 100)), 0.15));
    assert!(close(share(ring_for(&mut app, State::Preparing, Phase::Thumbnails, 0, 100)), 0.15), "no jump between the steps");
    assert!(close(share(ring_for(&mut app, State::Preparing, Phase::Thumbnails, 50, 100)), 0.575));
    assert!(close(share(ring_for(&mut app, State::Preparing, Phase::Thumbnails, 100, 100)), 1.));

    let paused = ring_for(&mut app, State::Paused, Phase::Thumbnails, 50, 100);
    assert!(matches!(paused, Some((Ring::Waiting(Some(_)), ref line)) if line == "Making thumbnails: 50 of 100 photos · paused while photos load"), "{paused:?}");
    let full = ring_for(&mut app, State::Full, Phase::Thumbnails, 50, 100);
    assert_eq!(full, Some((Ring::Halted, "The store is full (1 GB): no more photos are prepared.".into())));
    assert_eq!(ring_for(&mut app, State::Done, Phase::Thumbnails, 100, 100), None);
}

/// What only a Mac has.
#[cfg(target_os = "macos")]
#[path = "mac_menu_tests.rs"]
mod mac_menus;

#[cfg(target_os = "macos")]
mod on_a_mac {
    use super::*;

    /// Presses and releases the left button at `at` with `held` down.
    fn click_holding(app: &mut PhotoApp, at: Pos2, held: Modifiers, time: f64) -> FullOutput {
        for (step, pressed) in [(0.01, true), (0.02, false)] {
            // The key may go up before the button does.
            let modifiers = if pressed { held } else { Modifiers::NONE };
            let button = Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers };
            frame_with(app, 1280., time + step, modifiers, vec![Event::PointerMoved(at), button]);
        }
        frame(app, 1280., time + 0.03, vec![]);
        frame(app, 1280., time + 0.2, vec![])
    }

    #[test]
    fn a_click_with_the_control_key_is_a_right_click() {
        let mut app = folder_view();
        frame(&mut app, 1280., 0., vec![]);
        frame(&mut app, 1280., 0.1, vec![]);
        let photo = egui::pos2(500., 350.);
        assert!(find_text(&click_holding(&mut app, photo, Modifiers::NONE, 0.2), SHOW_IN_FOLDER).is_none());
        assert!(find_text(&click_holding(&mut app, photo, Modifiers::CTRL, 1.), SHOW_IN_FOLDER).is_some(), "the photo's menu");
        // The next click is an ordinary one again: it closes the menu.
        assert!(find_text(&click_holding(&mut app, photo, Modifiers::NONE, 2.), SHOW_IN_FOLDER).is_none());
    }

    #[test]
    fn two_fingers_zoom_the_photo_where_the_pointer_is() {
        let mut app = folder_view();
        frame(&mut app, 1280., 0., vec![]);
        frame(&mut app, 1280., 0.1, vec![]);
        let at = egui::pos2(420., 300.);
        frame(&mut app, 1280., 0.2, vec![Event::PointerMoved(at)]);
        let area = app.canvas_rect;
        let place = |app: &PhotoApp| {
            let photo = app.view.image_rect(area);
            (at - photo.min) / photo.size()
        };
        let (zoom, before) = (app.view.zoom, place(&app));
        frame(&mut app, 1280., 0.3, vec![Event::Zoom(8.)]);
        frame(&mut app, 1280., 0.4, vec![Event::Zoom(1.25)]);
        assert!((app.view.zoom / zoom - 10.).abs() < 0.01, "{} from {zoom}", app.view.zoom);
        assert!((place(&app) - before).length() < 0.01, "the place under the pointer stays: {before} {}", place(&app));
        frame(&mut app, 1280., 0.5, vec![]);
        assert!((app.view.zoom / zoom - 10.).abs() < 0.01, "and nothing moves on without the fingers");
    }

    /// The green button and the Window menu switch fullscreen without asking
    /// the app, which then shows it as if it had done so itself.
    #[test]
    fn fullscreen_follows_the_windows_own_button() {
        let mut app = folder_view();
        let look = |app: &mut PhotoApp, time: f64, fullscreen: bool, events: Vec<Event>| {
            let ctx = app.ctx.clone();
            let mut input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280., 800.))), time: Some(time), events, ..Default::default() };
            input.viewports.entry(egui::ViewportId::ROOT).or_default().fullscreen = Some(fullscreen);
            let _ = ctx.run_ui(input, |ui| app.render(ui));
            (app.window_fullscreen, app.fullscreen)
        };
        assert_eq!(look(&mut app, 0., false, vec![]), (false, false));
        assert_eq!(look(&mut app, 0.1, true, vec![]), (true, false), "the green button: with the panels");
        // F for the photo alone, then the green button again: out of both.
        assert_eq!(look(&mut app, 0.2, true, vec![key(egui::Key::F), release(egui::Key::F)]), (true, true));
        assert_eq!(look(&mut app, 0.3, true, vec![]), (true, true));
        assert_eq!(look(&mut app, 0.4, false, vec![]), (false, false));
        // The app's own key: the window follows a frame later, and no answer
        // of the window in between undoes it.
        assert_eq!(look(&mut app, 0.5, false, vec![key(egui::Key::F), release(egui::Key::F)]), (false, true));
        assert_eq!(look(&mut app, 0.6, false, vec![]), (false, true));
        assert_eq!(look(&mut app, 0.7, true, vec![]), (false, true));
        assert_eq!(look(&mut app, 0.8, true, vec![key(egui::Key::Escape), release(egui::Key::Escape)]), (false, false));
        assert_eq!(look(&mut app, 0.9, true, vec![]), (false, false));
        assert_eq!(look(&mut app, 1., false, vec![]), (false, false));
    }

    /// A sign the Mac's own font lacks would come from another one and look
    /// foreign beside the rest.
    #[test]
    fn the_macs_font_has_every_letter_of_the_texts() {
        let ctx = Context::default();
        let mut fonts = egui::FontDefinitions::empty();
        fonts.font_data.insert("interface".into(), Arc::new(egui::FontData::from_owned(platform::interface_font().unwrap())));
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            fonts.families.insert(family, vec!["interface".into()]);
        }
        ctx.set_fonts(fonts);
        let _ = ctx.run_ui(RawInput::default(), |_| {});
        let font = FontId::proportional(12.5);
        for source in [include_str!("../lang/en.toml"), include_str!("../lang/de.toml")] {
            for (key, text) in lang::parse(source) {
                let missing: String = ctx.fonts_mut(|fonts| text.chars().filter(|letter| !letter.is_whitespace() && !fonts.has_glyph(&font, *letter)).collect());
                assert!(missing.is_empty(), "{key} has {missing}");
            }
        }
        assert!(!ctx.fonts_mut(|fonts| fonts.has_glyph(&font, '⇥')), "the test tells a missing one");
    }
}
