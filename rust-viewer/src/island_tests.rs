//! Real egui frames and pointer events exercise the floating viewer controls.
//! This is a child of app.rs so its fixtures cannot reach normal user settings.
use super::*;
use crate::filters::Rule;
use eframe::egui::{Event, FullOutput, Modifiers, PointerButton, RawInput};

fn viewer() -> PhotoApp {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "photo-viewer-island-test-{}-{unique}",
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
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(width, 800.))),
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
        assert!(find_text(&open, "Show in Explorer").is_some(), "{width}");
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
    let menu = if find_text(&menu, "Show in Explorer").is_some() {
        menu
    } else {
        frame(&mut app, 1280., 0.08, vec![])
    };
    assert!(find_text(&menu, "Show in Explorer").is_some(), "right-click menu is open");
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
            modifiers: Modifiers::CTRL,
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
        "Photo viewer",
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
    let file = find_text(&output, "File").expect("File menu");
    let view = find_text(&output, "View").expect("View menu");
    let tools = find_text(&output, "Tools").expect("Tools menu");
    let filter = find_text(&output, "Filter").expect("filter button");
    let zoom = find_text_ending(&output, "%").expect("zoom number");
    for rect in [file, view, tools, filter, zoom] {
        assert!(rect.bottom() <= 44., "{rect:?} is in the single bar");
    }
    assert!(file.right() < view.left() && view.right() < tools.left() && tools.right() < filter.left());
    // The filter bar is one slim row between the toolbar and the photo.
    let presets = find_text(&output, "Presets").expect("presets in the filter bar");
    let add = find_text(&output, "Add").expect("add a rule");
    for rect in [presets, add] {
        assert!(rect.top() >= 44. && rect.bottom() <= app.canvas_rect.top(), "{rect:?}");
    }
    assert!(
        app.canvas_rect.top() <= 90.,
        "the photo starts right below the filter bar: {:?}",
        app.canvas_rect
    );
    // Ctrl+Shift+F hides it; the photo then starts right below the toolbar.
    press(&mut app, egui::Key::F, Modifiers::CTRL | Modifiers::SHIFT, 0.2);
    let output = frame(&mut app, 1280., 0.3, vec![]);
    assert!(!app.settings.preferences.show_filter_bar);
    assert!(find_text(&output, "Presets").is_none());
    assert!(app.canvas_rect.top() <= 46., "{:?}", app.canvas_rect);
    assert!(!SettingsStore::load(&app.settings.path).preferences.show_filter_bar, "remembered");
}

#[test]
fn the_menus_hold_the_commands_and_the_pointer_moves_between_them() {
    let mut app = folder_view();
    frame(&mut app, 1280., 0., vec![]);
    let bar = frame(&mut app, 1280., 0.1, vec![]);
    let file = find_text(&bar, "File").unwrap();
    let view = find_text(&bar, "View").unwrap();
    let tools = find_text(&bar, "Tools").unwrap();
    // File: where the photos are, opening, and what is done with the file.
    let open = click(&mut app, 1280., file.center(), 0.2);
    for entry in [
        r"D:\Photos\2026 Iceland",
        "Open folder…",
        "Open images…",
        "Copy to folder…",
        "Move to folder…",
        "Show in Explorer",
        "Export ratings and flags…",
    ] {
        let rect = find_text(&open, entry).unwrap_or_else(|| panic!("{entry} is in the File menu"));
        assert!(rect.top() >= 40., "{entry} is in the menu under the bar: {rect:?}");
    }
    assert!(find_text(&open, "Preferences…").is_none());
    // With a menu open, moving onto the next one opens it instead.
    frame(&mut app, 1280., 0.4, vec![Event::PointerMoved(view.center())]);
    let open = frame(&mut app, 1280., 0.5, vec![]);
    assert!(find_text(&open, "Open folder…").is_none(), "File closed");
    for entry in [
        "Photo information",
        "Filter bar",
        "GPS badges on thumbnails",
        "Zoom in",
        "Fit entire photo",
        "Fill viewing area",
        "Actual pixels (100%)",
        "Rotate clockwise",
        "Fullscreen photo",
        "Start slideshow",
    ] {
        assert!(find_text(&open, entry).is_some(), "{entry} is in the View menu");
    }
    assert!(find_text(&open, "Rotate counterclockwise").is_none(), "keyboard-only");
    // The four views are in the menu as well as in the switch.
    for name in ["Photo", "Compare", "Statistics", "Map"] {
        assert_eq!(find_texts(&open, name).len(), 2, "{name}: switch and View menu");
    }
    let map = find_texts(&open, "Map").into_iter().find(|rect| rect.top() >= 44.).unwrap();
    click(&mut app, 1280., map.center(), 0.6);
    assert_eq!(app.folder_view, FolderView::Map);
    let closed = frame(&mut app, 1280., 0.8, vec![]);
    assert!(find_text(&closed, "Photo information").is_none(), "choosing closes the menu");
    // Tools: setting the program up.
    let open = click(&mut app, 1280., tools.center(), 1.0);
    for entry in ["Preferences…", "Keyboard shortcuts", "Customize shortcuts…"] {
        assert!(find_text(&open, entry).is_some(), "{entry} is in the Tools menu");
    }
    let preferences = find_text(&open, "Preferences…").unwrap();
    click(&mut app, 1280., preferences.center(), 1.2);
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
    press(&mut app, egui::Key::L, Modifiers::CTRL, 1.1);
    assert!(!app.filter.enabled && app.filter.has_rules());
    assert_eq!(app.visible.len(), 3);
    press(&mut app, egui::Key::L, Modifiers::CTRL, 1.2);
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
    press(&mut app, egui::Key::F, Modifiers::CTRL, 0.05);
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
    press(&mut app, egui::Key::F, Modifiers::CTRL, 1.4);
    assert!(app.fui.palette_open);
    frame(&mut app, 1280., 1.45, vec![]);
    press(&mut app, egui::Key::F, Modifiers::CTRL, 1.5);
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
    let add = find_text(&output, "Add").expect("add in the filter bar");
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
    assert!(find_text(&output, "Turn filter off · Ctrl+L").is_some());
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
    let off = find_text(&output, "Turn filter off · Ctrl+L").unwrap();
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
    assert_eq!(other.message, "That file has no Photo viewer presets");
}

#[test]
fn f_shows_the_photo_and_f11_keeps_the_layout() {
    let mut app = folder_view();
    frame(&mut app, 1280., 0., vec![]);
    frame(&mut app, 1280., 0.05, vec![key(egui::Key::F11)]);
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
    assert_eq!(settings.recent_folders, vec![r"D:\C", r"d:\a", r"D:\B"]);
    assert_eq!(settings.last_folder, r"D:\C");
    for index in 0..20 {
        settings.remember_folder(&format!(r"D:\{index}"));
    }
    assert_eq!(settings.recent_folders.len(), 8);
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
    press(&mut app, egui::Key::Num1, Modifiers::CTRL, 0.2);
    frame(&mut app, 1280., 0.25, vec![]);
    let zoom = |app: &PhotoApp| (app.view.zoom, app.compare.as_ref().unwrap().view.zoom);
    let (select, candidate) = zoom(&app);
    assert_eq!(select, candidate);
    assert_eq!(app.compare.as_ref().unwrap().view.sizing, Sizing::Manual);

    app.toggle_compare_link();
    press(&mut app, egui::Key::Num0, Modifiers::CTRL, 0.3);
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
    press(&mut app, egui::Key::S, Modifiers::CTRL | Modifiers::SHIFT, 0.1);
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

/// The map groups photos taken close together; a box drawn with Shift held
/// filters to the photos inside it.
#[test]
fn the_map_groups_nearby_photos_and_filters_to_a_drawn_area() {
    let mut app = located_folder();
    frame(&mut app, 1280., 0., vec![]);
    press(&mut app, egui::Key::M, Modifiers::CTRL | Modifiers::SHIFT, 0.1);
    let shown = frame(&mut app, 1280., 0.2, vec![]);
    assert_eq!(app.folder_view, FolderView::Map);
    assert!(find_text(&shown, "2 of 3 photos have a GPS position").is_some());
    // Fitted to both photos, they are far enough apart to show apart.
    assert!(find_text(&shown, "2").is_none(), "two markers, not one group of two");

    // Shift-drag a box around the whole view.
    let canvas = app.canvas_rect;
    let (from, to) = (canvas.min + egui::vec2(20., 80.), canvas.max - egui::vec2(20., 20.));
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
    fn circles(shape: &egui::Shape, found: &mut Vec<Pos2>) {
        match shape {
            egui::Shape::Circle(circle) if circle.radius == 6. => found.push(circle.center),
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| circles(shape, found)),
            _ => {}
        }
    }
    let mut app = located_folder();
    frame(&mut app, 1280., 0., vec![]);
    press(&mut app, egui::Key::M, Modifiers::CTRL | Modifiers::SHIFT, 0.1);
    let shown = frame(&mut app, 1280., 0.2, vec![]);
    let mut markers = Vec::new();
    for shape in &shown.shapes {
        circles(&shape.shape, &mut markers);
    }
    assert_eq!(markers.len(), 2, "one marker for each located photo");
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
    click_with(&mut app, p02, Modifiers::CTRL, 0.1);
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

    press(&mut app, egui::Key::A, Modifiers::CTRL, 0.7);
    assert_eq!(selected(&app).len(), 6);
    press(&mut app, egui::Key::D, Modifiers::CTRL, 0.8);
    assert_eq!(selected(&app), ["p04.jpg"]);

    click_with(&mut app, p02, Modifiers::CTRL, 0.9);
    press(&mut app, egui::Key::ArrowRight, Modifiers::NONE, 1.0);
    assert_eq!(selected(&app), ["p03.jpg"], "stepping leaves the multiple selection");

    // Two selected photos open in Compare side by side.
    let p05 = tile(&mut app, "p05.jpg", 1.1);
    click_with(&mut app, p05, Modifiers::CTRL, 1.2);
    let p01 = tile(&mut app, "p01.jpg", 1.3);
    click_with(&mut app, p01, Modifiers::CTRL, 1.4);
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
