//! The menu bar of a Mac. What every program has in it is put there once; the
//! app's own menus are filled each time macOS opens one, with what the app
//! says they hold at that moment.

use super::unix;
use crate::lang::t;
use crate::shortcuts::KeyCombo;
use eframe::egui::Key;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSControlStateValueOff, NSControlStateValueOn, NSEvent, NSEventModifierFlags, NSMenu, NSMenuDelegate, NSMenuItem,
    NSUserInterfaceItemIdentification,
};
use objc2_foundation::{NSDictionary, NSInteger, NSNumber, NSString, NSUserDefaults, ns_string};
use std::cell::{Cell, OnceCell, RefCell};
use std::ffi::c_void;

/// The program's own menu, the first one, as `menus_answered_by` is asked for it.
pub const PROGRAM_MENU: &str = "program";

/// One line of a menu.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuLine {
    Entry(MenuEntry),
    /// Between two groups of entries.
    Gap,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MenuEntry {
    pub label: String,
    /// Shown beside the name. The window answers the key itself.
    pub key: Option<KeyCombo>,
    pub ticked: bool,
    pub enabled: bool,
    pub hint: Option<String>,
    /// The menu that opens beside the entry.
    pub below: Option<Vec<MenuLine>>,
}

/// An entry that was chosen.
#[derive(Clone, Debug, PartialEq)]
pub struct Chosen {
    /// The menu, as `show_menu_bar` was given it.
    pub menu: String,
    /// The entry's line there, or the lines that lead to it from menu to menu.
    pub place: Vec<usize>,
    pub label: String,
}

/// What a menu holds now, or `None` while the app cannot say.
type Answer = Box<dyn Fn(&str) -> Option<Vec<MenuLine>>>;

thread_local! {
    // macOS keeps menus to the main thread, and so does the app.
    static ANSWER: RefCell<Option<Answer>> = const { RefCell::new(None) };
    static CHOSEN: RefCell<Option<Chosen>> = const { RefCell::new(None) };
    static BAR: OnceCell<Bar> = const { OnceCell::new() };
    /// The menu that is open.
    static OPEN: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Who says what the menus hold.
pub fn menus_answered_by(answer: impl Fn(&str) -> Option<Vec<MenuLine>> + 'static) {
    ANSWER.set(Some(Box::new(answer)));
}
fn answer(menu: &str) -> Option<Vec<MenuLine>> {
    ANSWER.with_borrow(|answer| answer.as_ref()?(menu))
}
/// What was chosen in the menu bar since the last look.
pub fn chosen_in_menu() -> Option<Chosen> {
    CHOSEN.take()
}
/// As if it had been chosen in the menu bar.
#[cfg(test)]
pub fn choose_in_menu(chosen: Chosen) {
    CHOSEN.set(Some(chosen));
}
fn choose(chosen: Chosen) {
    CHOSEN.set(Some(chosen));
    unix::wake();
}
/// None of the program's windows is in front. With all of them in the Dock,
/// its menu bar is still there.
pub fn no_window_in_front() -> bool {
    MainThreadMarker::new().is_some_and(|main_thread| NSApplication::sharedApplication(main_thread).keyWindow().is_none())
}

/// The menu bar as it stands.
struct Bar {
    menus: Retained<Menus>,
    /// The program's own menu, the first one.
    program: Retained<NSMenu>,
    /// The entries whose names are texts of the app, in its language.
    named: Vec<(Retained<NSMenuItem>, &'static str)>,
}

/// Shows the menu bar, and again when the language or the keys change.
/// `program`: what the app has in the program's own menu, which is not asked
/// for again. `menus`: the app's other menus, each with the text it is named
/// with; the last one is Help.
pub fn show_menu_bar(program: &[MenuLine], menus: &[(&'static str, &'static str)]) {
    let Some(main_thread) = MainThreadMarker::new() else {
        return;
    };
    BAR.with(|bar| {
        let bar = bar.get_or_init(|| build(main_thread, menus));
        for (entry, name) in &bar.named {
            let name = NSString::from_str(t(name));
            entry.setTitle(&name);
            if let Some(menu) = entry.submenu() {
                menu.setTitle(&name);
            }
        }
        bar.menus.fill(&bar.program, program);
    });
}

fn build(main_thread: MainThreadMarker, own: &[(&'static str, &'static str)]) -> Bar {
    let app = NSApplication::sharedApplication(main_thread);
    // The app has its own entry for fullscreen; macOS would add another one.
    // SAFETY: the setting is a number, as macOS expects it.
    unsafe {
        let off = NSNumber::new_bool(false);
        NSUserDefaults::standardUserDefaults()
            .registerDefaults(&NSDictionary::from_slices(&[ns_string!("NSFullScreenMenuItemEverywhere")], &[off.as_ref()]));
    }
    let menus = Menus::alloc(main_thread).set_ivars(());
    // SAFETY: NSObject is made with `init`.
    let menus: Retained<Menus> = unsafe { msg_send![super(menus), init] };
    let mut named = Vec::new();
    let mut entry = |name: &'static str, action: Option<Sel>, key: &str| {
        // SAFETY: each action below is a method that takes the entry alone.
        let entry = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(main_thread), ns_string!(""), action, &NSString::from_str(key)) };
        named.push((entry.clone(), name));
        entry
    };
    let line = || NSMenuItem::separatorItem(main_thread);
    let menu = |entries: &[&NSMenuItem]| {
        let menu = NSMenu::new(main_thread);
        entries.iter().for_each(|entry| menu.addItem(entry));
        menu
    };

    let services = menu(&[]);
    let services_entry = entry("mac.services", None, "");
    services_entry.setSubmenu(Some(&services));
    let others = entry("mac.hide_others", Some(sel!(hideOtherApplications:)), "h");
    others.setKeyEquivalentModifierMask(NSEventModifierFlags::Command | NSEventModifierFlags::Option);
    let program = menu(&[
        &line(),
        &services_entry,
        &line(),
        &entry("mac.hide", Some(sel!(hide:)), "h"),
        &others,
        &entry("mac.show_all", Some(sel!(unhideAllApplications:)), ""),
        &line(),
        &entry("mac.quit", Some(sel!(terminate:)), "q"),
    ]);
    let windows = menu(&[
        &entry("mac.close", Some(sel!(performClose:)), "w"),
        &entry("mac.minimize", Some(sel!(performMiniaturize:)), "m"),
        &entry("mac.zoom", Some(sel!(performZoom:)), ""),
        &line(),
        &entry("mac.to_front", Some(sel!(arrangeInFront:)), ""),
    ]);

    let bar = NSMenu::new(main_thread);
    let program_entry = NSMenuItem::new(main_thread);
    program.setIdentifier(Some(&NSString::from_str(PROGRAM_MENU)));
    program_entry.setSubmenu(Some(&program));
    bar.addItem(&program_entry);
    let mut help = None;
    for (index, (menu, name)) in own.iter().enumerate() {
        // Help comes last on a Mac, after the menu with the windows.
        let last = index + 1 == own.len();
        if last {
            let entry = entry("mac.window", None, "");
            entry.setSubmenu(Some(&windows));
            bar.addItem(&entry);
        }
        let own = NSMenu::new(main_thread);
        own.setIdentifier(Some(&NSString::from_str(menu)));
        own.setAutoenablesItems(false);
        // A menu does not keep its delegate; `Bar` does.
        own.setDelegate(Some(ProtocolObject::from_ref(&*menus)));
        let entry = entry(name, None, "");
        entry.setSubmenu(Some(&own));
        bar.addItem(&entry);
        help = last.then_some(own);
    }
    app.setMainMenu(Some(&bar));
    app.setServicesMenu(Some(&services));
    app.setWindowsMenu(Some(&windows));
    app.setHelpMenu(help.as_deref());
    Bar { menus, program, named }
}

define_class!(
    /// Fills the app's menus and hears what is chosen in them.
    // SAFETY: NSObject asks nothing of the classes made from it, and this one
    // has no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PhotoDeskMenus"]
    #[ivars = ()]
    struct Menus;

    // SAFETY: these protocols ask for nothing beyond the methods' types.
    unsafe impl NSObjectProtocol for Menus {}
    unsafe impl NSMenuDelegate for Menus {
        #[unsafe(method(menuNeedsUpdate:))]
        fn needs_update(&self, menu: &NSMenu) {
            // A menu beside an entry was filled with the one it belongs to.
            let Some(name) = menu.identifier() else {
                return;
            };
            match answer(&name.to_string()) {
                Some(lines) => self.fill(menu, &lines),
                None => self.own_entries(menu).for_each(|(_, entry)| entry.setEnabled(false)),
            }
        }
        #[unsafe(method(menuWillOpen:))]
        fn opens(&self, menu: &NSMenu) {
            if let Some(name) = menu.identifier() {
                OPEN.set(Some(name.to_string()));
            }
        }
        #[unsafe(method(menuDidClose:))]
        fn closed(&self, menu: &NSMenu) {
            // The next one may be open by now.
            OPEN.with_borrow_mut(|open| open.take_if(|open| menu.identifier().is_some_and(|name| name.to_string() == *open)));
            self.forget_keys(menu);
        }
    }
    impl Menus {
        /// A key goes to the window, which knows whether somebody is typing.
        /// Only where there is none, as while it is in the Dock, the keys
        /// with Command are looked up here.
        #[unsafe(method(menuHasKeyEquivalent:forEvent:target:action:))]
        fn has_key(&self, menu: &NSMenu, event: &NSEvent, target: *mut *const AnyObject, action: *mut *const c_void) -> bool {
            let window = NSApplication::sharedApplication(self.mtm()).keyWindow();
            let name = menu.identifier().map(|name| name.to_string());
            // Whatever is said here, macOS then looks at the entries as they
            // were when it last wanted them, to show or only to search them.
            if name.is_some() && OPEN.with_borrow(|open| *open != name) {
                self.forget_keys(menu);
            }
            let chosen = name.filter(|_| window.is_none()).and_then(|name| with_key(&name, event));
            let found = chosen.is_some();
            if found {
                KEYED.set(chosen);
                // SAFETY: macOS hands over places for its two answers, an
                // object and a selector.
                unsafe {
                    *target = std::ptr::from_ref(self).cast();
                    *action.cast::<Option<Sel>>() = Some(sel!(photoDeskMenuKey:));
                }
            }
            found
        }
        #[unsafe(method(photoDeskMenuKey:))]
        fn keyed(&self, _: Option<&AnyObject>) {
            if let Some(chosen) = KEYED.take() {
                choose(chosen);
            }
        }
        #[unsafe(method(photoDeskMenuEntry:))]
        fn chosen(&self, entry: &NSMenuItem) {
            let label = entry.title().to_string();
            let mut place = vec![entry.tag() as usize];
            // SAFETY: the menus above an entry are there while it is chosen.
            let above_it = |entry: &NSMenuItem| unsafe { entry.parentItem() };
            let mut above = above_it(entry);
            while let Some(parent) = above {
                above = above_it(&parent);
                if above.is_some() {
                    place.insert(0, parent.tag() as usize);
                } else if let Some(menu) = parent.submenu().and_then(|menu| menu.identifier()) {
                    return choose(Chosen { menu: menu.to_string(), place, label });
                }
            }
        }
        /// The entries in the program's own menu, which macOS greys itself.
        #[unsafe(method(validateMenuItem:))]
        fn validate(&self, entry: &NSMenuItem) -> bool {
            let lines = answer(PROGRAM_MENU).unwrap_or_default();
            matches!(lines.get(entry.tag() as usize), Some(MenuLine::Entry(entry)) if entry.enabled)
        }
    }
);
thread_local! {
    /// The entry a key belongs to, between macOS' question and its answer.
    static KEYED: Cell<Option<Chosen>> = const { Cell::new(None) };
}

impl Menus {
    /// The entries of `menu` that are the app's. macOS adds some of its own.
    fn own_entries<'a>(&'a self, menu: &'a NSMenu) -> impl Iterator<Item = (NSInteger, Retained<NSMenuItem>)> + 'a {
        (0..menu.numberOfItems())
            .filter_map(|index| Some((index, menu.itemAtIndex(index)?)))
            .filter(|(_, entry)| entry.representedObject().is_some_and(|mark| std::ptr::addr_eq(&*mark, self)))
    }
    /// The keys are beside the entries only while the menu can be seen: macOS
    /// would answer them itself, and with what the menu held then.
    fn forget_keys(&self, menu: &NSMenu) {
        for (_, entry) in self.own_entries(menu) {
            entry.setKeyEquivalent(ns_string!(""));
            if let Some(below) = entry.submenu() {
                self.forget_keys(&below);
            }
        }
    }
    /// Puts `lines` into `menu`, in place of those it was given before.
    fn fill(&self, menu: &NSMenu, lines: &[MenuLine]) {
        let before: Vec<_> = self.own_entries(menu).collect();
        // The search field that macOS has in Help stays on top.
        let help = NSApplication::sharedApplication(self.mtm()).helpMenu().is_some_and(|help| std::ptr::eq(&*help, menu));
        let first = before.first().map(|(index, _)| *index).unwrap_or(if help { menu.numberOfItems() } else { 0 });
        before.iter().for_each(|(_, entry)| menu.removeItem(entry));
        for (index, line) in lines.iter().enumerate() {
            let entry = self.entry(line);
            entry.setTag(index as NSInteger);
            // SAFETY: this object is there for as long as the program runs.
            unsafe { entry.setRepresentedObject(Some(self)) };
            menu.insertItem_atIndex(&entry, first + index as NSInteger);
        }
    }
    fn entry(&self, line: &MenuLine) -> Retained<NSMenuItem> {
        let main_thread = self.mtm();
        let MenuLine::Entry(line) = line else {
            return NSMenuItem::separatorItem(main_thread);
        };
        let (key, held) = line.key.as_ref().and_then(key_equivalent).unwrap_or((String::new(), NSEventModifierFlags::empty()));
        // SAFETY: the action is this class' own and takes the entry alone.
        let entry = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(main_thread),
                &NSString::from_str(&line.label),
                Some(sel!(photoDeskMenuEntry:)),
                &NSString::from_str(&key),
            )
        };
        // SAFETY: this object is there for as long as the program runs.
        unsafe { entry.setTarget(Some(self)) };
        entry.setKeyEquivalentModifierMask(held);
        // As the window answers it, whatever the keyboard.
        entry.setAllowsAutomaticKeyEquivalentLocalization(false);
        entry.setAllowsAutomaticKeyEquivalentMirroring(false);
        entry.setState(if line.ticked { NSControlStateValueOn } else { NSControlStateValueOff });
        entry.setEnabled(line.enabled);
        entry.setToolTip(line.hint.as_deref().map(NSString::from_str).as_deref());
        if let Some(lines) = &line.below {
            let below = NSMenu::new(main_thread);
            below.setAutoenablesItems(false);
            below.setDelegate(Some(ProtocolObject::from_ref(self)));
            self.fill(&below, lines);
            entry.setSubmenu(Some(&below));
        }
        entry
    }
}

/// The entry of `menu` that `event`, a key held with Command, belongs to.
fn with_key(menu: &str, event: &NSEvent) -> Option<Chosen> {
    let kinds = NSEventModifierFlags::Command | NSEventModifierFlags::Shift | NSEventModifierFlags::Option | NSEventModifierFlags::Control;
    let held = event.modifierFlags() & kinds;
    if !held.contains(NSEventModifierFlags::Command) {
        return None;
    }
    let pressed = event.charactersIgnoringModifiers()?.to_string().to_lowercase();
    let (place, label) = find(&answer(menu)?, &|entry| entry.key.as_ref().and_then(key_equivalent) == Some((pressed.clone(), held)))?;
    Some(Chosen { menu: menu.into(), place, label })
}
fn find(lines: &[MenuLine], wanted: &dyn Fn(&MenuEntry) -> bool) -> Option<(Vec<usize>, String)> {
    lines.iter().enumerate().find_map(|(index, line)| {
        let MenuLine::Entry(entry) = line else {
            return None;
        };
        if !entry.enabled {
            return None;
        }
        if wanted(entry) {
            return Some((vec![index], entry.label.clone()));
        }
        let (mut place, label) = find(entry.below.as_ref()?, wanted)?;
        place.insert(0, index);
        Some((place, label))
    })
}

/// A key the way a menu of macOS takes it: a character, and what is held.
fn key_equivalent(combo: &KeyCombo) -> Option<(String, NSEventModifierFlags)> {
    let character = match combo.key {
        Key::ArrowUp => '\u{f700}',
        Key::ArrowDown => '\u{f701}',
        Key::ArrowLeft => '\u{f702}',
        Key::ArrowRight => '\u{f703}',
        Key::Insert => '\u{f727}',
        Key::Home => '\u{f729}',
        Key::End => '\u{f72b}',
        Key::PageUp => '\u{f72c}',
        Key::PageDown => '\u{f72d}',
        Key::Enter => '\r',
        Key::Tab => '\t',
        Key::Space => ' ',
        Key::Escape => '\u{1b}',
        Key::Backspace => '\u{8}',
        Key::Delete => '\u{7f}',
        // egui names it with the sign for subtraction.
        Key::Minus => '-',
        key => match (key.name().strip_prefix('F').and_then(|number| number.parse::<u32>().ok()), key.symbol_or_name()) {
            (Some(number), _) => char::from_u32(0xf703 + number)?,
            (None, name) => name.chars().next().filter(|_| name.chars().count() == 1)?.to_ascii_lowercase(),
        },
    };
    let held = [
        (combo.ctrl, NSEventModifierFlags::Command),
        (combo.shift, NSEventModifierFlags::Shift),
        (combo.alt, NSEventModifierFlags::Option),
        (combo.control, NSEventModifierFlags::Control),
    ];
    Some((character.into(), held.into_iter().filter(|(on, _)| *on).map(|(_, flag)| flag).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_given_as_macos_writes_them() {
        use NSEventModifierFlags as Held;
        for (text, key, held) in [
            ("Ctrl+O", "o", Held::Command),
            ("Ctrl+Shift+I", "i", Held::Command | Held::Shift),
            ("Control+Ctrl+F", "f", Held::Command | Held::Control),
            ("Ctrl+Alt+0", "0", Held::Command | Held::Option),
            ("E", "e", Held::empty()),
            ("5", "5", Held::empty()),
            ("Tab", "\t", Held::empty()),
            ("Ctrl+Enter", "\r", Held::Command),
            ("Ctrl+Slash", "/", Held::Command),
            ("Ctrl+Comma", ",", Held::Command),
            ("Ctrl+Minus", "-", Held::Command),
            ("OpenBracket", "[", Held::empty()),
            ("F1", "\u{f704}", Held::empty()),
            ("F12", "\u{f70f}", Held::empty()),
            ("Ctrl+Up", "\u{f700}", Held::Command),
        ] {
            let combo = KeyCombo::parse(text).unwrap();
            assert_eq!(key_equivalent(&combo), Some((key.to_owned(), held)), "{text}");
        }
        // Every key the app has from the start can be shown.
        for command in crate::shortcuts::COMMANDS {
            for combo in crate::shortcuts::defaults(command.command) {
                assert!(key_equivalent(&combo).is_some(), "{}", combo.label());
            }
        }
    }

    #[test]
    fn a_key_finds_its_entry_unless_it_is_greyed() {
        let entry = |label: &str, enabled: bool, below: Option<Vec<MenuLine>>| MenuLine::Entry(MenuEntry { label: label.into(), enabled, below, ..Default::default() });
        let lines = [
            entry("Open", true, None),
            MenuLine::Gap,
            entry("Rating", true, Some(vec![entry("None", true, None), entry("Three", true, None)])),
            entry("Flag", false, Some(vec![entry("Pick", true, None)])),
        ];
        let named = |name: &'static str| find(&lines, &move |entry| entry.label == name);
        assert_eq!(named("Open"), Some((vec![0], "Open".into())));
        assert_eq!(named("Three"), Some((vec![2, 1], "Three".into())));
        assert_eq!(named("Pick"), None);
    }
}
