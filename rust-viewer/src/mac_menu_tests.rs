//! The menus at the top of a Mac's screen: that they hold what the window's
//! hold, do the same, and leave the keys to the window.
use super::*;
use platform::{Chosen, MenuLine, PROGRAM_MENU};

/// The window as a Mac shows it.
fn on_a_mac(mut app: PhotoApp) -> PhotoApp {
    app.menus_in_window = false;
    app
}
/// The menus from left to right.
const ALL: [&str; 6] = [PROGRAM_MENU, FILE_POPUP, EDIT_POPUP, VIEW_POPUP, PHOTOS_POPUP, HELP_POPUP];

/// A menu as text: an entry with its tick, its key and what is below it; one
/// in brackets cannot be chosen.
fn written(lines: &[MenuLine]) -> String {
    let mut text = String::new();
    for line in lines {
        let MenuLine::Entry(entry) = line else {
            text += "---\n";
            continue;
        };
        let tick = if entry.ticked { "✓ " } else { "" };
        let key = entry.key.map(|key| format!(" {}", key.label())).unwrap_or_default();
        let named = format!("{tick}{}{key}", entry.label);
        text += &if entry.enabled { format!("{named}\n") } else { format!("({named})\n") };
        written(entry.below.as_deref().unwrap_or_default()).lines().for_each(|line| text += &format!("    {line}\n"));
    }
    text
}
fn menu(app: &mut PhotoApp, menu: &str) -> String {
    written(&app.listed(menu))
}
/// Whether anything in the menus can be chosen.
fn live(app: &mut PhotoApp, menus: &[&str]) -> bool {
    fn any(lines: &[MenuLine]) -> bool {
        lines.iter().any(|line| matches!(line, MenuLine::Entry(entry) if entry.enabled || any(entry.below.as_deref().unwrap_or_default())))
    }
    menus.iter().any(|menu| any(&app.listed(menu)))
}
/// Chooses the entry that the names lead to, as macOS says it.
fn choose(app: &mut PhotoApp, menu: &str, names: &[&str]) {
    let (mut lines, mut place) = (app.listed(menu), Vec::new());
    for name in names {
        let found = lines.iter().enumerate().find_map(|(at, line)| match line {
            MenuLine::Entry(entry) if entry.label == *name => Some((at, entry.clone())),
            _ => None,
        });
        let (at, entry) = found.unwrap_or_else(|| panic!("{name} in {}", written(&lines)));
        place.push(at);
        lines = entry.below.unwrap_or_default();
    }
    platform::choose_in_menu(Chosen { menu: menu.into(), place, label: names[names.len() - 1].into() });
}
/// The same, and the drawings that follow.
fn choose_and_draw(app: &mut PhotoApp, menu: &str, names: &[&str], time: f64) -> FullOutput {
    choose(app, menu, names);
    frame(app, 1280., time, vec![]);
    frame(app, 1280., time + 0.01, vec![])
}

/// Every entry, with its key and its place. The window has the same ones:
/// the next test compares them.
#[test]
fn the_menu_bar_holds_everything() {
    let mut app = on_a_mac(located_folder());
    app.settings.preferences.write_xmp = true;
    let folder = app.settings.path.parent().unwrap().to_path_buf();
    let (rome, oslo) = (folder.join("Rome"), folder.join("Oslo"));
    [&rome, &oslo].iter().for_each(|folder| std::fs::create_dir_all(folder).unwrap());
    app.settings.last_folder = "/Volumes/Photos/2026".into();
    app.settings.recent_folders = [&rome, &oslo, &folder.join("gone")].map(|folder| folder.display().to_string()).into();
    app.selection.clear();
    frame(&mut app, 1280., 0., vec![]);
    assert_eq!(menu(&mut app, PROGRAM_MENU), "About Photo Desk\n---\nPreferences… ⌘,\n");
    assert_eq!(
        menu(&mut app, FILE_POPUP),
        "(/Volumes/Photos/2026)\n---\nOpen folder… ⇧⌘I\nOpen photos… ⌘O\nRecent folders\n    Rome\n    Oslo\n---\nExport ratings and flags… ⇧⌘E\n"
    );
    assert_eq!(menu(&mut app, EDIT_POPUP), "(Undo the last keyword change ⌘Z)\n---\nSelect all ⌘A\nSelect none ⌘D\n");
    assert_eq!(
        menu(&mut app, VIEW_POPUP),
        "Photo only E\nHide panels Tab\nFullscreen with panels ⌃⌘F\nStart slideshow ⌘⏎\n---\n\
         Info overlay\n    ✓ Off\n    Set 1\n    Set 2\nThumbnails\n    GPS badges on thumbnails\n    Keywords under thumbnails\n"
    );
    assert_eq!(
        menu(&mut app, PHOTOS_POPUP),
        "Rating\n    ✓ No rating 0\n    1 star 1\n    2 stars 2\n    3 stars 3\n    4 stars 4\n    5 stars 5\n\
         Flag\n    Pick P\n    ✓ No flag U\n    Reject X\n---\n\
         Keywords… ⌘K\nEdit location on the map… ⌘G\nPosition\n    Copy coordinates\n    Paste coordinates\n    Remove coordinates\n    ---\n    (Propose from nearby photos…)\n---\n\
         Copy to folder…\nMove to folder…\nShow in Finder\n"
    );
    assert_eq!(menu(&mut app, HELP_POPUP), "Keyboard shortcuts ⌘/\n");
    let _ = std::fs::remove_dir_all(folder);
}

/// The entries drawn for a menu, from top to bottom: name and key.
fn drawn(app: &mut PhotoApp, menu: &str) -> Vec<String> {
    fn visit(shape: &egui::Shape, found: &mut Vec<(Rect, String)>) {
        match shape {
            egui::Shape::Text(text) => found.push((text.visual_bounding_rect(), text.galley.text().into())),
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| visit(shape, found)),
            _ => {}
        }
    }
    let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280., 900.)));
    let ctx = app.ctx.clone();
    let output = ctx.run_ui(RawInput { screen_rect, ..Default::default() }, |ui| app.fill_menu(menu, &mut menus::Menu::Drawn(ui)));
    let mut found = Vec::new();
    output.shapes.iter().for_each(|shape| visit(&shape.shape, &mut found));
    // Without the icons, and the arrow of an entry with a menu beside it.
    found.retain(|(_, text)| text.chars().any(|letter| letter.is_ascii_graphic()) || text.chars().count() > 1);
    let mut rows: Vec<(f32, String)> = Vec::new();
    for (rect, text) in found {
        match rows.iter_mut().find(|(height, _)| (*height - rect.center().y).abs() < 6.) {
            Some((_, row)) => *row += &format!(" {text}"),
            None => rows.push((rect.center().y, text)),
        }
    }
    rows.into_iter().map(|(_, row)| row).collect()
}

/// The window's menus and those of the menu bar name the same, in the same
/// order. Only what a Mac has in the program's own menu is not said twice.
#[test]
fn both_kinds_of_menus_name_the_same() {
    let states: [fn() -> PhotoApp; 4] = [located_folder, folder_view, viewer, || {
        let mut app = strip_folder();
        select_all(&mut app);
        app
    }];
    for (state, open) in states.into_iter().enumerate() {
        let mut app = open();
        app.focused = false;
        frame(&mut app, 1280., 0., vec![]);
        for menu in &ALL[1..] {
            let mut in_window = drawn(&mut app, menu);
            let own: Vec<String> = app
                .listed(menu)
                .iter()
                .filter_map(|line| match line {
                    MenuLine::Entry(entry) => Some(entry.key.map_or(entry.label.clone(), |key| format!("{} {}", entry.label, key.label()))),
                    MenuLine::Gap => None,
                })
                .collect();
            let program: Vec<String> = app.listed(PROGRAM_MENU).iter().filter_map(|line| match line {
                MenuLine::Entry(entry) => Some(entry.label.clone()),
                MenuLine::Gap => None,
            }).collect();
            let before = in_window.len();
            in_window.retain(|name| !program.iter().any(|own| name.starts_with(own.as_str())));
            let left_out = before - in_window.len();
            assert_eq!(in_window, own, "{menu} in state {state}");
            assert_eq!(left_out, usize::from(matches!(*menu, FILE_POPUP | HELP_POPUP)), "{menu} in state {state}");
        }
    }
}

/// An entry does from the menu bar what it does in the window.
#[test]
fn what_is_chosen_at_the_top_is_done() {
    let mut app = on_a_mac(strip_folder());
    let photo = |name: &str| PathBuf::from(name);
    frame(&mut app, 1280., 0., vec![]);
    // Edit, and a rating and a flag for the whole selection.
    choose_and_draw(&mut app, EDIT_POPUP, &["Select all"], 0.1);
    assert_eq!(selected(&app).len(), 6);
    choose_and_draw(&mut app, PHOTOS_POPUP, &["Rating · 6 photos", "4 stars"], 0.2);
    choose_and_draw(&mut app, PHOTOS_POPUP, &["Flag · 6 photos", "Pick"], 0.3);
    assert!(app.visible.iter().all(|photo| app.reviews.rating(photo) == 4 && app.reviews.flag(photo) == "pick"));
    let ticked = menu(&mut app, PHOTOS_POPUP);
    assert!(ticked.contains("    ✓ 4 stars\n") && ticked.contains("    ✓ Pick\n"), "all have them, and no key rates several: {ticked}");
    choose_and_draw(&mut app, EDIT_POPUP, &["Select none"], 0.4);
    assert_eq!(selected(&app), ["p00.jpg"]);
    choose_and_draw(&mut app, PHOTOS_POPUP, &["Rating", "1 star"], 0.5);
    assert_eq!((app.reviews.rating(&photo("p00.jpg")), app.reviews.rating(&photo("p01.jpg"))), (1, 4));
    // View: what is on has a tick.
    choose_and_draw(&mut app, VIEW_POPUP, &["Info overlay", "Set 2"], 0.6);
    choose_and_draw(&mut app, VIEW_POPUP, &["Thumbnails", "Keywords under thumbnails"], 0.7);
    choose_and_draw(&mut app, VIEW_POPUP, &["Hide panels"], 0.8);
    choose_and_draw(&mut app, VIEW_POPUP, &["Fullscreen with panels"], 0.9);
    choose_and_draw(&mut app, VIEW_POPUP, &["Start slideshow"], 1.);
    assert!(app.settings.preferences.overlay.shown == 2 && app.settings.preferences.tile_keywords);
    assert!(app.distraction && app.window_fullscreen && app.slideshow);
    let shown = menu(&mut app, VIEW_POPUP);
    for on in ["✓ Hide panels", "✓ Fullscreen with panels", "Stop slideshow", "    Off", "    ✓ Set 2", "    GPS badges on thumbnails", "    ✓ Keywords under thumbnails"] {
        assert!(shown.lines().any(|line| line.starts_with(on)), "{on} in {shown}");
    }
    choose_and_draw(&mut app, VIEW_POPUP, &["Hide panels"], 1.1);
    choose_and_draw(&mut app, VIEW_POPUP, &["Fullscreen with panels"], 1.2);
    choose_and_draw(&mut app, VIEW_POPUP, &["Stop slideshow"], 1.3);
    assert!(!app.distraction && !app.window_fullscreen && !app.slideshow);
    // The photo alone has no panels to hide, and is alone already.
    choose_and_draw(&mut app, VIEW_POPUP, &["Photo only"], 1.4);
    assert!(app.focused);
    let alone = menu(&mut app, VIEW_POPUP);
    assert!(alone.starts_with("(Photo only E)\n(Hide panels Tab)\nFullscreen with panels ⌃⌘F\n"), "{alone}");
    choose_and_draw(&mut app, PHOTOS_POPUP, &["Keywords…"], 1.5);
    assert!(app.side_tab == place::SideTab::Keywords);
    // The program's own menu and Help.
    choose_and_draw(&mut app, HELP_POPUP, &["Keyboard shortcuts"], 1.6);
    assert!(std::mem::take(&mut app.help));
    choose_and_draw(&mut app, PROGRAM_MENU, &["About Photo Desk"], 1.7);
    assert!(std::mem::take(&mut app.about));
    choose_and_draw(&mut app, PROGRAM_MENU, &["Preferences…"], 1.8);
    assert!(app.dialogs.busy());
}

/// A folder is opened by its place in the menu: two can have the same name.
#[test]
fn a_recent_folder_is_opened_from_the_menu_bar() {
    let mut app = on_a_mac(viewer());
    let root = app.settings.path.parent().unwrap().to_path_buf();
    let folders = ["2025/Rome", "2026/Rome"].map(|name| root.join(name));
    for (index, folder) in folders.iter().enumerate() {
        std::fs::create_dir_all(folder).unwrap();
        image::RgbImage::new(8, 6).save(folder.join(format!("{index}.png"))).unwrap();
    }
    app.settings.recent_folders = folders.iter().map(|folder| folder.display().to_string()).collect();
    frame(&mut app, 1280., 0., vec![]);
    let shown = menu(&mut app, FILE_POPUP);
    let at = app.listed(FILE_POPUP).iter().position(|line| matches!(line, MenuLine::Entry(entry) if entry.below.is_some())).unwrap();
    assert!(shown.contains("Recent folders\n    Rome\n    Rome\n"), "{shown}");
    platform::choose_in_menu(Chosen { menu: FILE_POPUP.into(), place: vec![at, 1], label: "Rome".into() });
    let started = Instant::now();
    while app.paths != [folders[1].canonicalize().unwrap().join("1.png")] && app.paths != [folders[1].join("1.png")] {
        assert!(started.elapsed() < Duration::from_secs(10), "{:?}", app.paths);
        frame(&mut app, 1280., 0.1 + started.elapsed().as_secs_f64(), vec![]);
        std::thread::sleep(Duration::from_millis(5));
    }
    let _ = std::fs::remove_dir_all(root);
}

/// A menu can change while it is open. What was chosen is done only if it is
/// still there and can still be chosen.
#[test]
fn an_entry_that_is_gone_does_nothing() {
    let mut app = on_a_mac(strip_folder());
    frame(&mut app, 1280., 0., vec![]);
    choose(&mut app, VIEW_POPUP, &["Start slideshow"]);
    (app.slideshow, app.slide_due) = (true, Instant::now() + Duration::from_secs(60));
    frame(&mut app, 1280., 0.1, vec![]);
    assert!(app.slideshow, "it says Stop now, which was not chosen");
    app.slideshow = false;
    choose(&mut app, EDIT_POPUP, &["Select all"]);
    app.help = true;
    frame(&mut app, 1280., 0.2, vec![]);
    app.help = false;
    frame(&mut app, 1280., 0.3, vec![]);
    assert_eq!(selected(&app), ["p00.jpg"], "nothing is chosen behind an open window");
}

/// Nothing can be chosen while something is open that comes first, and the
/// keys wait as well.
#[test]
fn the_menus_are_grey_while_something_is_asked() {
    let mut app = on_a_mac(on_the_map());
    assert!(ALL.iter().all(|menu| live(&mut app, &[menu])), "each has something to choose");
    let opened: [(&str, fn(&mut PhotoApp), fn(&mut PhotoApp)); 6] = [
        ("About", |app| app.about = true, |app| app.about = false),
        ("the shortcuts", |app| app.help = true, |app| app.help = false),
        ("the preferences", |app| app.open_preferences(), |app| app.dialogs = Dialogs::default()),
        ("the keys' editor", |app| app.shortcut_editor.open(&app.settings.preferences.shortcuts), |app| app.shortcut_editor = shortcuts::Editor::default()),
        (
            "a question about positions",
            |app| {
                app.place.pending.insert(PathBuf::from("c.jpg"), crate::gps::Position::new(1., 2.));
                app.place.ask = Some(place::After::Close);
            },
            |app| app.answer_positions(false, place::After::Leave),
        ),
        (
            "a question about a keyword",
            |app| app.kw.confirm = Some(keyword_panel::Confirm::Delete { keyword: keyword("Wald"), photos: 1, below: 0 }),
            |app| app.kw.confirm = None,
        ),
    ];
    for (index, (what, open, close)) in opened.into_iter().enumerate() {
        let time = 1. + index as f64;
        open(&mut app);
        frame(&mut app, 1280., time, vec![]);
        assert!(!live(&mut app, &ALL), "{what} is open");
        let view = app.folder_view;
        for (step, key) in [egui::Key::G, egui::Key::B].into_iter().enumerate() {
            press(&mut app, key, if key == egui::Key::B { CTRL } else { Modifiers::NONE }, time + 0.1 + step as f64 * 0.1);
        }
        assert!(app.folder_view == view && !app.settings.browsing.folders, "no key passes {what}");
        close(&mut app);
        frame(&mut app, 1280., time + 0.5, vec![]);
        assert!(ALL.iter().all(|menu| live(&mut app, &[menu])), "{what} is closed");
    }
}

/// The location editor's window in front: the menus do what its keys do with
/// its rows, and the rest waits for the main window. The program's own menu
/// and Help are for both.
#[test]
fn the_menus_belong_to_the_window_in_front() {
    let mut app = on_a_mac(on_the_map());
    app.ctx.set_embed_viewports(false);
    select_all(&mut app);
    press(&mut app, egui::Key::G, CTRL, 0.3);
    frame(&mut app, 1280., 0.4, vec![]);
    assert!(app.place.editor.is_some() && !app.place.embedded, "in a window of its own");
    // What the window toolkit says of the editor's window.
    let front = |app: &PhotoApp, focused: bool| {
        let mut input = RawInput { viewport_id: place_list::editor_viewport(), ..Default::default() };
        input.viewports.entry(input.viewport_id).or_default().focused = Some(focused);
        let _ = app.ctx.run_ui(input, |_| {});
    };
    front(&app, false);
    assert!(ALL.iter().all(|menu| live(&mut app, &[menu])), "the main window is in front");

    front(&app, true);
    assert!(!live(&mut app, &[FILE_POPUP, VIEW_POPUP, PHOTOS_POPUP]) && live(&mut app, &[PROGRAM_MENU]) && live(&mut app, &[HELP_POPUP]));
    assert_eq!(menu(&mut app, EDIT_POPUP), "(Undo the last keyword change ⌘Z)\n---\nSelect all ⌘A\nSelect none ⌘D\n");
    app.selection.clear();
    let picked = |app: &PhotoApp| {
        let editor = app.place.editor.as_ref().unwrap();
        editor.picked.selected(&editor.photos, editor.active.as_ref()).len()
    };
    assert_eq!(picked(&app), 1);
    choose(&mut app, EDIT_POPUP, &["Select all"]);
    frame(&mut app, 1280., 0.5, vec![]);
    frame(&mut app, 1280., 0.6, vec![]);
    assert_eq!((picked(&app), selected(&app).len()), (3, 1), "the editor's rows, not the photos");
    // Help opens in the main window, which comes forward for it.
    front(&app, true);
    choose(&mut app, HELP_POPUP, &["Keyboard shortcuts"]);
    let output = frame(&mut app, 1280., 0.7, vec![]);
    assert!(app.help);
    assert!(comes_forward(&output.viewport_output[&egui::ViewportId::ROOT].commands));
    app.help = false;
    // Its own question greys them all.
    app.place.pending.insert(PathBuf::from("c.jpg"), crate::gps::Position::new(1., 2.));
    app.place.ask = Some(place::After::Leave);
    front(&app, true);
    assert!(!live(&mut app, &ALL));
    front(&app, false);
    assert!(live(&mut app, &[FILE_POPUP]), "the main window goes on");
}

/// While somebody types, the keys with Command are still those of the menu
/// bar, except the ones a text has itself. All others belong to the text.
#[test]
fn keys_with_command_work_while_somebody_types() {
    let mut app = on_a_mac(keyword_panel());
    app.run_command(Command::Keywords);
    frame(&mut app, 1280., 0.5, vec![]);
    frame(&mut app, 1280., 0.55, vec![]);
    type_text(&mut app, "Wq", 0.6);
    assert!(app.ctx.egui_wants_keyboard_input() && !app.kw_entry_is_empty());
    let photo = app.current.clone().unwrap();
    for (step, letter) in [egui::Key::E, egui::Key::G, egui::Key::C, egui::Key::F, egui::Key::X, egui::Key::Num3].into_iter().enumerate() {
        press(&mut app, letter, Modifiers::NONE, 0.7 + step as f64 * 0.01);
    }
    app.selection.clear();
    for (step, text) in [egui::Key::A, egui::Key::Z, egui::Key::ArrowUp, egui::Key::Enter].into_iter().enumerate() {
        press(&mut app, text, CTRL, 0.8 + step as f64 * 0.01);
        frame(&mut app, 1280., 0.805 + step as f64 * 0.01, vec![]);
    }
    assert!(!app.focused && !app.fullscreen && !app.comparing() && !app.slideshow && app.folder_view == FolderView::Photo);
    assert_eq!((app.reviews.rating(&photo), app.reviews.flag(&photo)), (0, "none"));
    assert!(app.ctx.egui_wants_keyboard_input() && app.kw_entry_is_empty(), "Command and Z took the letters back");
    type_text(&mut app, "Wq", 0.85);
    // Command and B: the folders, once, and the text is kept.
    assert!(!app.settings.browsing.folders);
    press(&mut app, egui::Key::B, CTRL, 0.9);
    frame(&mut app, 1280., 0.91, vec![]);
    frame(&mut app, 1280., 0.92, vec![]);
    assert!(app.settings.browsing.folders && !app.kw_entry_is_empty());
    assert!(!app.ctx.egui_wants_keyboard_input());
    frame(&mut app, 1280., 1., vec![]);
    assert!(app.settings.browsing.folders, "once");
}

/// The second key comes while the first still waits for the field.
#[test]
fn keys_right_after_each_other_are_all_done() {
    let mut app = on_a_mac(indexed_folder());
    frame(&mut app, 1280., 0., vec![]);
    app.open_palette();
    frame(&mut app, 1280., 0.1, vec![]);
    frame(&mut app, 1280., 0.12, vec![]);
    assert!(app.ctx.text_edit_focused() && !app.settings.browsing.folders && !app.window_fullscreen);
    press(&mut app, egui::Key::B, CTRL, 0.2);
    press(&mut app, egui::Key::F, Modifiers { ctrl: true, ..CTRL }, 0.21);
    assert_eq!(app.waiting.len(), 2);
    frame(&mut app, 1280., 0.3, vec![]);
    frame(&mut app, 1280., 0.31, vec![]);
    assert!(app.settings.browsing.folders && app.window_fullscreen && app.waiting.is_empty());
}

/// What was typed into a field counts, as with a click beside it, before the
/// entry that was chosen does its part.
#[test]
fn a_field_keeps_what_was_typed_when_something_is_chosen() {
    let mut app = on_a_mac(in_the_strip());
    app.info = true;
    app.side_tab = place::SideTab::Location;
    let photo = tile(&mut app, "c.jpg", 0.3);
    click(&mut app, 1280., photo, 0.35);
    let empty = frame(&mut app, 1280., 0.5, vec![]);
    let latitude = find_texts(&empty, "No position").into_iter().min_by(|a, b| a.top().total_cmp(&b.top())).unwrap();
    click(&mut app, 1280., latitude.center(), 0.6);
    type_text(&mut app, "52.5165, 13.3777", 0.8);
    assert_eq!(app.position_of(Path::new("c.jpg")), None);
    choose_and_draw(&mut app, EDIT_POPUP, &["Select all"], 0.9);
    frame(&mut app, 1280., 1., vec![]);
    assert_eq!(selected(&app).len(), 3);
    assert_eq!(waiting(&app), ["c.jpg"], "the position goes to the photo it was typed for");
}

/// A menu, the filter search or an editor of the window closes when something
/// is chosen above it, as with a click beside it.
#[test]
fn what_is_open_in_the_window_closes() {
    let mut app = on_a_mac(indexed_folder());
    frame(&mut app, 1280., 0., vec![]);
    app.open_palette();
    frame(&mut app, 1280., 0.1, vec![]);
    assert!(app.fui.palette_open);
    choose_and_draw(&mut app, VIEW_POPUP, &["Hide panels"], 0.2);
    assert!(app.distraction && !app.fui.palette_open);
    choose_and_draw(&mut app, VIEW_POPUP, &["Hide panels"], 0.3);
    app.set_filter(PhotoFilter::with(vec![rule("iso", "ge", &["200"])]));
    frame(&mut app, 1280., 0.4, vec![]);
    app.start_editing(0);
    frame(&mut app, 1280., 0.45, vec![]);
    assert!(app.fui.editing.is_some());
    choose_and_draw(&mut app, EDIT_POPUP, &["Select all"], 0.5);
    assert!(app.fui.editing.is_none() && selected(&app).len() == 2);
    egui::Popup::open_id(&app.ctx.clone(), Id::unique(BAR_ZOOM_POPUP));
    frame(&mut app, 1280., 0.6, vec![]);
    assert!(egui::Popup::is_any_open(&app.ctx));
    press(&mut app, egui::Key::D, CTRL, 0.7);
    frame(&mut app, 1280., 0.8, vec![]);
    assert!(!egui::Popup::is_any_open(&app.ctx) && selected(&app).len() == 1, "and with a key");
}

/// A choice reaches a window that is not drawn, too.
#[test]
fn a_window_out_of_sight_does_what_is_chosen() {
    let mut app = on_a_mac(strip_folder());
    frame(&mut app, 1280., 0., vec![]);
    choose(&mut app, EDIT_POPUP, &["Select all"]);
    turn_unseen(&mut app, false);
    assert_eq!(selected(&app).len(), 6);
}

/// The row at the top of the window closes up, and what is left keeps its
/// distances.
#[test]
fn the_row_in_the_window_closes_up() {
    for width in [960., 1280.] {
        let row = |menus: bool| {
            let mut app = strip_folder();
            app.menus_in_window = menus;
            frame(&mut app, width, 0., vec![]);
            let output = frame(&mut app, width, 0.1, vec![]);
            let named = ["File", "Edit", "View", "Photos", "Help"].iter().filter(|name| find_text(&output, name).is_some()).count();
            assert_eq!(named, if menus { 5 } else { 0 });
            let count = find_text(&output, "1 / 6").expect("the photo's number");
            let filter = find_texts(&output, "Filter").into_iter().find(|rect| rect.bottom() <= 44.).expect("the Filter button");
            (count.left(), filter.left() - count.left())
        };
        let (with, without) = (row(true), row(false));
        assert!((with.1 - without.1).abs() < 0.5, "{with:?} {without:?}");
        // The folders' button ends at 38. Then come a line and the number,
        // in the middle of a field that is 58 wide.
        assert!(without.0 > 44. && without.0 < 80., "{without:?}");
    }
}

/// The program's own menu gets its keys from macOS, whoever types. One
/// without Command stays with the window.
#[test]
fn a_key_without_command_is_not_given_to_macos() {
    let mut app = on_a_mac(viewer());
    let key = |app: &mut PhotoApp| match &app.program_lines()[2] {
        MenuLine::Entry(entry) => entry.key.map(|key| key.label()),
        MenuLine::Gap => panic!("a line instead of the preferences"),
    };
    assert_eq!(key(&mut app).as_deref(), Some("⌘,"));
    for (own, given) in [("Shift+Comma", None), ("P", None), ("Ctrl+Alt+P", Some("⌥⌘P"))] {
        app.keymap = Keymap::new(&[("preferences".to_owned(), vec![own.to_owned()])].into());
        assert_eq!(key(&mut app).as_deref(), given, "{own}");
        assert!(menu(&mut app, PROGRAM_MENU).contains("Preferences…"));
    }
}
