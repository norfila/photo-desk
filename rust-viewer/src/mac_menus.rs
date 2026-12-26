//! The menus of a Mac, at the top of its screen. What they hold is said in
//! `menus.rs`, once for every system: here it is taken down for macOS, which
//! draws it. A choice comes back the same way. The menu is gone through once
//! more, and the entry that was chosen says so, as one in the window does
//! when it is clicked.

use super::menus::{MENUS, Menu};
use super::*;
use platform::{Chosen, MenuEntry, MenuLine, PROGRAM_MENU};
use std::{cell::RefCell, rc::Rc};

/// The longest folder a menu names in full.
const LONGEST_PATH: usize = 56;
/// How long a field may take to give the keyboard back.
const PATIENCE: Duration = Duration::from_secs(1);
/// How long the window may take to come out of the Dock.
const COMES_WITHIN: Duration = Duration::from_secs(3);

/// What can be chosen in a menu, as the window in front is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Live {
    /// What the menu says itself.
    All,
    /// The location editor is in front: what it does with its rows. The rest
    /// belongs to the main window.
    Rows,
    /// Something is open that is answered first.
    Nothing,
}
impl Live {
    fn has(self, command: Option<Command>) -> bool {
        match self {
            Self::All => true,
            Self::Rows => matches!(command, Some(Command::SelectAll | Command::SelectNone)),
            Self::Nothing => false,
        }
    }
}

/// A menu that is gone through.
pub(super) struct Listed {
    lines: Vec<MenuLine>,
    live: Live,
    /// The entry that was chosen: its place, seen from this menu, and name.
    chosen: Option<(Vec<usize>, String)>,
}
impl Listed {
    /// Takes an entry down, and says whether it is the one that was chosen.
    pub(super) fn entry(&mut self, app: &PhotoApp, mark: Mark, label: &str, command: Option<Command>, enabled: bool, hint: Option<&str>) -> bool {
        let enabled = enabled && self.live.has(command);
        let chosen = enabled && self.chosen.as_ref().is_some_and(|(place, name)| *place == [self.lines.len()] && name == label);
        self.lines.push(MenuLine::Entry(MenuEntry {
            label: label.into(),
            key: command.and_then(|command| app.keymap.bindings(command).first().copied()),
            ticked: mark == Mark::Tick(true),
            enabled,
            hint: hint.map(Into::into),
            below: None,
        }));
        chosen
    }
    pub(super) fn below<R>(&mut self, label: &str, enabled: bool, add: impl FnOnce(&mut Menu) -> R) -> Option<R> {
        let enabled = enabled && self.live == Live::All;
        let chosen = self.chosen.as_ref().and_then(|(place, name)| {
            let (first, further) = place.split_first()?;
            (*first == self.lines.len()).then(|| (further.to_vec(), name.clone()))
        });
        let mut below = Self { lines: Vec::new(), live: self.live, chosen };
        let added = enabled.then(|| add(&mut Menu::Listed(&mut below)));
        self.lines.push(MenuLine::Entry(MenuEntry { label: label.into(), enabled, below: Some(below.lines), ..Default::default() }));
        added
    }
    pub(super) fn line(&mut self) {
        self.lines.push(MenuLine::Gap);
    }
    pub(super) fn title(&mut self, text: &str) {
        self.lines.push(MenuLine::Entry(MenuEntry { label: shortened(text), hint: Some(text.into()), ..Default::default() }));
    }
}
/// The end of a long path, which says most.
fn shortened(path: &str) -> String {
    if path.chars().count() <= LONGEST_PATH {
        return path.into();
    }
    let ends = path.rmatch_indices('/').map(|(at, _)| &path[at..]);
    match ends.take_while(|end| end.chars().count() < LONGEST_PATH).last() {
        Some(end) => format!("…{end}"),
        None => elide(&file_name(Path::new(path)), LONGEST_PATH),
    }
}

/// Something that was chosen in the menu bar, or a key that is as good.
pub(super) struct Waiting {
    asked: Asked,
    since: Instant,
    /// The location editor was in front, and is meant.
    editor: bool,
    /// No field has the keyboard any more.
    typed: bool,
}
enum Asked {
    Chosen(Chosen),
    Keys(Vec<Command>),
}

impl PhotoApp {
    /// The menu bar, at the start and when the language or the keys change.
    pub(super) fn update_menu_bar(&mut self) {
        platform::show_menu_bar(&self.program_lines(), &MENUS.map(|(menu, _, title)| (menu, title)));
    }
    /// What the app has in the program's own menu. macOS answers the keys in
    /// it, whatever has the keyboard: one without Command would be missing
    /// while somebody types.
    pub(super) fn program_lines(&mut self) -> Vec<MenuLine> {
        let mut lines = self.listed(PROGRAM_MENU);
        for line in &mut lines {
            if let MenuLine::Entry(entry) = line {
                entry.key = entry.key.filter(|key| key.ctrl);
            }
        }
        lines
    }
    /// What a menu holds now.
    pub(super) fn listed(&mut self, menu: &str) -> Vec<MenuLine> {
        if menu == PHOTOS_POPUP {
            self.ensure_index();
        }
        self.gone_through(menu, self.live(menu), None)
    }
    /// The entries of a menu. The chosen one, if any, does what it says.
    fn gone_through(&mut self, menu: &str, live: Live, chosen: Option<(Vec<usize>, String)>) -> Vec<MenuLine> {
        let mut listed = Listed { lines: Vec::new(), live, chosen };
        let mut fill = |app: &mut Self| app.fill_menu(menu, &mut Menu::Listed(&mut listed));
        if live == Live::Rows { self.as_editor(fill) } else { fill(self) }
        listed.lines
    }
    fn live(&self, menu: &str) -> Live {
        // These two are the program's, whichever of its windows is in front.
        let program = matches!(menu, PROGRAM_MENU | HELP_POPUP);
        let editor = self.editor_in_front();
        match (editor, editor && self.place.ask.is_some() || (program || !editor) && self.asks_first()) {
            (_, true) => Live::Nothing,
            (true, _) if !program => Live::Rows,
            _ => Live::All,
        }
    }
    /// Something lies over the photos that is answered or closed first: the
    /// keys wait for it, and the menus are grey.
    pub(super) fn asks_first(&self) -> bool {
        self.about
            || self.help
            || self.dialogs.busy()
            || self.kw.confirm.is_some()
            || self.shortcut_editor.is_open()
            || self.fui.import.is_some()
            // Leaving the location editor is asked about in its own window.
            || self.place.ask.as_ref().is_some_and(|after| self.place.embedded || *after != place::After::Leave)
    }

    /// Whenever the window looks: what was chosen in the menu bar since.
    pub(super) fn menu_bar_step(&mut self) {
        if let Some(chosen) = platform::chosen_in_menu() {
            // Not while macOS is still busy with the menu: a window that comes
            // out of the Dock then hears no key with Command any more.
            if platform::no_window_in_front() {
                self.come_forward();
            }
            let editor = self.live(&chosen.menu) == Live::Rows;
            self.wait(Asked::Chosen(chosen), editor);
        }
        while let Some(waiting) = self.waiting.front() {
            // A field takes what was typed into it when it loses the
            // keyboard, and it sees that in a drawing of its window. And a
            // panel needs the window it is to hang on.
            let typing = !waiting.typed && (waiting.editor || self.ctx.egui_wants_keyboard_input());
            let waited = waiting.since.elapsed();
            if typing && waited < PATIENCE || platform::window_is_coming() && waited < COMES_WITHIN {
                self.ctx.request_repaint_after(Duration::from_millis(20));
                return;
            }
            if let Some(waiting) = self.waiting.pop_front() {
                self.carry_out(waiting);
            }
        }
    }
    fn wait(&mut self, asked: Asked, editor: bool) {
        self.waiting.push_back(Waiting { asked, since: Instant::now(), editor, typed: false });
        self.ctx.request_repaint();
    }
    /// Before a window is drawn: its field gives the keyboard back when
    /// something waits for that.
    pub(super) fn end_typing(&mut self, editor: bool) {
        let mut waits = false;
        for waiting in self.waiting.iter_mut().filter(|waiting| waiting.editor == editor && !waiting.typed) {
            (waiting.typed, waits) = (true, true);
        }
        if waits {
            self.ctx.memory_mut(|memory| memory.stop_text_input());
            self.ctx.request_repaint();
        }
    }
    fn carry_out(&mut self, waiting: Waiting) {
        if waiting.editor && self.place.editor.is_none() {
            return;
        }
        // What a click beside it closes.
        egui::Popup::close_all(&self.ctx);
        if self.fui.palette_open {
            self.close_palette();
        }
        if self.fui.presets_open {
            self.close_presets();
        }
        if self.fui.editing.is_some() {
            self.finish_editing();
        }
        self.close_stats_panels();
        // The main window shows what it was asked for from the editor's.
        if !waiting.editor && self.editor_in_front() {
            self.come_forward();
        }
        match waiting.asked {
            Asked::Chosen(chosen) => {
                // For the window that was in front, unless it asks something now.
                let live = match self.live(&chosen.menu) {
                    Live::Nothing => Live::Nothing,
                    _ if waiting.editor => Live::Rows,
                    _ => Live::All,
                };
                self.gone_through(&chosen.menu, live, Some((chosen.place, chosen.label)));
            }
            Asked::Keys(commands) => {
                for command in commands {
                    if waiting.editor { self.as_editor(|app| app.run_command(command)) } else { self.run_command(command) }
                }
            }
        }
    }

    /// The keys with Command while a field has the keyboard, or something
    /// small is open. They are those of the menu bar and work there too; only
    /// the ones for a text stay with it.
    pub(super) fn command_keys(&mut self, editor: bool) {
        if !editor && self.asks_first() {
            return;
        }
        let typing = self.ctx.text_edit_focused();
        let commands = self.pressed_commands(|key, held| held.command && !(typing && for_a_text(key)));
        if !commands.is_empty() {
            self.wait(Asked::Keys(commands), editor);
        }
    }
    /// A key in the location editor's window that the main window answers.
    pub(super) fn key_for_the_main_window(&mut self, command: Command) {
        if matches!(command, Command::Help | Command::Preferences) && !self.asks_first() {
            self.wait(Asked::Keys(vec![command]), false);
        }
    }
}
/// Keys that mean something in a field when Command is held.
fn for_a_text(key: egui::Key) -> bool {
    use egui::Key::*;
    matches!(
        key,
        A | C | V | X | Y | Z | ArrowLeft | ArrowRight | ArrowUp | ArrowDown | Home | End | Backspace | Delete | Enter | Tab | Space
    )
}

/// The app where the menu bar can reach it: a menu is opened between two
/// drawings, and what it holds is asked then.
pub(super) struct Shared(Rc<RefCell<PhotoApp>>);
impl Shared {
    pub(super) fn new(app: PhotoApp) -> Self {
        let app = Rc::new(RefCell::new(app));
        let asked = Rc::downgrade(&app);
        // A drawing that waits for an answer, in a panel say, has the app to
        // itself. Nothing can be chosen then.
        platform::menus_answered_by(move |menu| Some(asked.upgrade()?.try_borrow_mut().ok()?.listed(menu)));
        Self(app)
    }
}
impl eframe::App for Shared {
    fn logic(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        self.0.borrow_mut().logic(ctx, frame);
    }
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.0.borrow_mut().ui(ui, frame);
    }
    fn raw_input_hook(&mut self, ctx: &Context, input: &mut egui::RawInput) {
        self.0.borrow_mut().raw_input_hook(ctx, input);
    }
    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        self.0.borrow_mut().on_exit(gl);
    }
}
