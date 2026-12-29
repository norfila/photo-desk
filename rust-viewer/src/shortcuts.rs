//! Keyboard shortcuts. The defaults follow Lightroom Classic on Windows, and
//! every command can be rebound in Preferences. Only differences from the
//! defaults are saved, so later default improvements still reach users.
//!
//! On a Mac the Command key does what Ctrl does elsewhere. Settings say
//! "Ctrl" for both, so that they fit every system.

use eframe::egui::{self, Key, Modifiers, RichText};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Command {
    NextPhoto,
    PreviousPhoto,
    FirstPhoto,
    LastPhoto,
    Loupe,
    Grid,
    Photo,
    /// Lightroom's Compare view: the selection beside a candidate.
    Compare,
    CompareSwap,
    CompareMakeSelect,
    /// Charts of the photos the filter shows.
    Statistics,
    /// Where the photos were taken.
    Map,
    /// A pin on the filmstrip's photos that have a GPS position.
    GpsMarkers,
    TileKeywords,
    Fullscreen,
    WindowFullscreen,
    Exit,
    ToggleZoom,
    ZoomIn,
    ZoomOut,
    Fit,
    Fill,
    ActualPixels,
    RotateRight,
    RotateLeft,
    Info,
    /// The lines of information over the photo: the next set, or none.
    InfoOverlay,
    /// The Keywords tab of the right panel, with the keyboard in its box.
    Keywords,
    /// The location editor: the map with a list of the selected photos.
    Location,
    Folders,
    /// A folder's photos come with those of the folders inside it, or not.
    Subfolders,
    /// Take back the last keyword change.
    UndoKeywords,
    TogglePanels,
    PinToolbar,
    Play,
    Rate(u8),
    RateAndNext(u8),
    RateUp,
    RateDown,
    Pick,
    Reject,
    Unflag,
    TogglePick,
    FlagUp,
    FlagDown,
    PickAndNext,
    RejectAndNext,
    UnflagAndNext,
    OpenImages,
    OpenFolder,
    /// Every photo the filmstrip shows.
    SelectAll,
    /// Back to the active photo alone.
    SelectNone,
    CopyToFolder,
    MoveToFolder,
    /// The filter search (palette), in every view.
    Filters,
    /// Show or hide the filter bar in the folder view.
    FilterBar,
    /// Switch the filter off and on again, keeping its rules.
    FilterToggle,
    Export,
    Preferences,
    Help,
}

pub struct CommandInfo {
    pub command: Command,
    pub id: &'static str,
    pub label: &'static str,
    pub group: &'static str,
    /// Lightroom Classic's Windows shortcut first, then useful alternatives.
    pub defaults: &'static [&'static str],
}

const MAC: bool = cfg!(target_os = "macos");
/// F11 shows the desktop on a Mac, and the app does not get to see it.
const FULLSCREEN: &str = if MAC { "Control+Ctrl+F" } else { "F11" };

const NAVIGATE: &str = "Navigation";
const VIEW: &str = "View";
const REVIEW: &str = "Rating and flags";
const FILTER: &str = "Filter";
const SELECTION: &str = "Selection";
const APP: &str = "Files and app";

macro_rules! command {
    ($command:expr, $id:literal, $label:literal, $group:expr, [$($key:expr),*]) => {
        CommandInfo { command: $command, id: $id, label: $label, group: $group, defaults: &[$($key),*] }
    };
}

pub const COMMANDS: &[CommandInfo] = &[
    command!(Command::NextPhoto, "next", "Next photo", NAVIGATE, ["Right"]),
    command!(Command::PreviousPhoto, "previous", "Previous photo", NAVIGATE, ["Left"]),
    command!(Command::FirstPhoto, "first", "First photo", NAVIGATE, ["Home"]),
    command!(Command::LastPhoto, "last", "Last photo", NAVIGATE, ["End"]),
    command!(Command::Loupe, "loupe", "Photo only", VIEW, ["E", "Enter"]),
    command!(Command::Grid, "grid", "Thumbnail grid", VIEW, ["G"]),
    command!(Command::Photo, "photo", "Photo with filmstrip", VIEW, ["Shift+G"]),
    command!(Command::Compare, "compare", "Compare view", VIEW, ["C"]),
    command!(Command::CompareSwap, "compare-swap", "Swap select and candidate", VIEW, ["Down"]),
    command!(Command::CompareMakeSelect, "compare-make-select", "Make the candidate the select", VIEW, ["Up"]),
    command!(Command::Statistics, "statistics", "Statistics", VIEW, ["Ctrl+Shift+S"]),
    command!(Command::Map, "map", "Map", VIEW, ["Ctrl+Shift+M"]),
    command!(Command::GpsMarkers, "gps-markers", "GPS badges on thumbnails", VIEW, []),
    command!(Command::TileKeywords, "tile-keywords", "Keywords under thumbnails", VIEW, []),
    command!(Command::Fullscreen, "fullscreen", "Fullscreen", VIEW, ["F"]),
    command!(Command::WindowFullscreen, "window-fullscreen", "Fullscreen with panels", VIEW, [FULLSCREEN]),
    command!(Command::Exit, "exit", "Back one step", VIEW, ["Escape"]),
    command!(Command::ToggleZoom, "toggle-zoom", "Toggle zoom (fit ↔ 100%)", VIEW, ["Z", "Space"]),
    command!(Command::ZoomIn, "zoom-in", "Zoom in", VIEW, ["Ctrl+Equals", "Ctrl+Plus"]),
    command!(Command::ZoomOut, "zoom-out", "Zoom out", VIEW, ["Ctrl+Minus"]),
    command!(Command::Fit, "fit", "Fit entire photo", VIEW, ["Ctrl+0"]),
    command!(Command::Fill, "fill", "Fill viewing area", VIEW, ["Ctrl+Alt+0"]),
    command!(Command::ActualPixels, "actual-pixels", "Actual pixels (100%)", VIEW, ["Ctrl+1"]),
    command!(Command::RotateRight, "rotate-right", "Rotate clockwise", VIEW, ["Ctrl+CloseBracket"]),
    command!(Command::RotateLeft, "rotate-left", "Rotate counterclockwise", VIEW, ["Ctrl+OpenBracket"]),
    command!(Command::Info, "info", "Photo information", VIEW, ["Ctrl+I"]),
    command!(Command::InfoOverlay, "info-overlay", "Info overlay: next set", VIEW, ["I"]),
    command!(Command::Keywords, "keywords", "Keywords", VIEW, ["Ctrl+K"]),
    command!(Command::Location, "location", "Edit location on the map…", VIEW, ["Ctrl+G"]),
    command!(Command::Folders, "folders", "Folder tree", VIEW, ["Ctrl+B"]),
    command!(Command::Subfolders, "subfolders", "Include subfolders", VIEW, []),
    command!(Command::UndoKeywords, "undo-keywords", "Undo the last keyword change", REVIEW, ["Ctrl+Z"]),
    command!(Command::TogglePanels, "panels", "Hide or show panels", VIEW, ["Tab"]),
    command!(Command::PinToolbar, "pin-toolbar", "Keep toolbar visible", VIEW, ["T", "F10"]),
    command!(Command::Play, "play", "Slideshow (or pause an animation)", VIEW, ["Ctrl+Enter"]),
    command!(Command::Rate(0), "rate-0", "Clear rating", REVIEW, ["0"]),
    command!(Command::Rate(1), "rate-1", "Rate 1 star", REVIEW, ["1"]),
    command!(Command::Rate(2), "rate-2", "Rate 2 stars", REVIEW, ["2"]),
    command!(Command::Rate(3), "rate-3", "Rate 3 stars", REVIEW, ["3"]),
    command!(Command::Rate(4), "rate-4", "Rate 4 stars", REVIEW, ["4"]),
    command!(Command::Rate(5), "rate-5", "Rate 5 stars", REVIEW, ["5"]),
    command!(Command::RateAndNext(0), "rate-0-next", "Clear rating, go to next", REVIEW, ["Shift+0"]),
    command!(Command::RateAndNext(1), "rate-1-next", "Rate 1 star, go to next", REVIEW, ["Shift+1"]),
    command!(Command::RateAndNext(2), "rate-2-next", "Rate 2 stars, go to next", REVIEW, ["Shift+2"]),
    command!(Command::RateAndNext(3), "rate-3-next", "Rate 3 stars, go to next", REVIEW, ["Shift+3"]),
    command!(Command::RateAndNext(4), "rate-4-next", "Rate 4 stars, go to next", REVIEW, ["Shift+4"]),
    command!(Command::RateAndNext(5), "rate-5-next", "Rate 5 stars, go to next", REVIEW, ["Shift+5"]),
    command!(Command::RateUp, "rate-up", "Increase rating", REVIEW, ["CloseBracket"]),
    command!(Command::RateDown, "rate-down", "Decrease rating", REVIEW, ["OpenBracket"]),
    command!(Command::Pick, "pick", "Flag as pick", REVIEW, ["P"]),
    command!(Command::Reject, "reject", "Flag as rejected", REVIEW, ["X"]),
    command!(Command::Unflag, "unflag", "Remove flag", REVIEW, ["U"]),
    command!(Command::TogglePick, "toggle-pick", "Toggle pick flag", REVIEW, ["Backtick"]),
    command!(Command::PickAndNext, "pick-next", "Pick, go to next", REVIEW, ["Shift+P"]),
    command!(Command::RejectAndNext, "reject-next", "Reject, go to next", REVIEW, ["Shift+X"]),
    command!(Command::UnflagAndNext, "unflag-next", "Remove flag, go to next", REVIEW, ["Shift+U"]),
    command!(Command::FlagUp, "flag-up", "Raise flag (reject → none → pick)", REVIEW, ["Ctrl+Up"]),
    command!(Command::FlagDown, "flag-down", "Lower flag (pick → none → reject)", REVIEW, ["Ctrl+Down"]),
    command!(Command::OpenImages, "open-images", "Open photos…", APP, ["Ctrl+O"]),
    command!(Command::OpenFolder, "open-folder", "Open folder…", APP, ["Ctrl+Shift+I", "Ctrl+Shift+O"]),
    command!(Command::CopyToFolder, "copy-to-folder", "Copy to folder…", APP, []),
    command!(Command::MoveToFolder, "move-to-folder", "Move to folder…", APP, []),
    command!(Command::SelectAll, "select-all", "Select all", SELECTION, ["Ctrl+A"]),
    command!(Command::SelectNone, "select-none", "Select none", SELECTION, ["Ctrl+D"]),
    command!(Command::Filters, "filters", "Add filter", FILTER, ["Ctrl+F"]),
    command!(Command::FilterBar, "filter-bar", "Show or hide the filter bar", FILTER, ["Ctrl+Shift+F"]),
    command!(Command::FilterToggle, "filter-toggle", "Switch the filter off or on", FILTER, ["Ctrl+L"]),
    command!(Command::Export, "export", "Export ratings and flags (CSV)…", APP, ["Ctrl+Shift+E"]),
    command!(Command::Preferences, "preferences", "Preferences…", APP, ["Ctrl+Comma"]),
    command!(Command::Help, "help", "Keyboard shortcuts", APP, ["Ctrl+Slash", "F1"]),
];

pub const GROUPS: [&str; 6] = [NAVIGATE, VIEW, REVIEW, SELECTION, FILTER, APP];

impl CommandInfo {
    /// The command's name in the interface language, where the language file
    /// has one (`command.<id>`); otherwise the built-in label.
    pub fn title(&self) -> &'static str {
        crate::lang::try_t(&format!("command.{}", self.id)).unwrap_or(self.label)
    }
}
/// A group heading in the interface language (`command.group.<name>`).
pub fn group_title(group: &'static str) -> &'static str {
    crate::lang::try_t(&format!("command.group.{}", group.to_lowercase().replace(' ', "-"))).unwrap_or(group)
}

pub fn info(command: Command) -> &'static CommandInfo {
    COMMANDS
        .iter()
        .find(|info| info.command == command)
        .expect("every command is listed")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct KeyCombo {
    /// Ctrl, or the Command key of a Mac.
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    /// The Control key of a Mac.
    pub control: bool,
    pub key: Key,
}

fn is_digit(key: Key) -> bool {
    matches!(
        key,
        Key::Num0
            | Key::Num1
            | Key::Num2
            | Key::Num3
            | Key::Num4
            | Key::Num5
            | Key::Num6
            | Key::Num7
            | Key::Num8
            | Key::Num9
    )
}
/// Punctuation whose shifted/AltGr form differs between keyboard layouts.
fn is_symbol(key: Key) -> bool {
    let name = key.symbol_or_name();
    name.chars().count() == 1
        && !name.chars().all(|c| c.is_ascii_alphanumeric())
        && !matches!(
            key,
            Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp
        )
}
fn is_modifier_only(key: Key) -> bool {
    // egui does not report modifier presses as keys; nothing to filter today.
    let _ = key;
    false
}

impl KeyCombo {
    pub fn parse(text: &str) -> Option<Self> {
        let mut combo = KeyCombo {
            ctrl: false,
            shift: false,
            alt: false,
            control: false,
            key: Key::A,
        };
        let mut rest = text.trim();
        loop {
            let lower = rest.to_ascii_lowercase();
            if lower.starts_with("ctrl+") && rest.len() > 5 {
                combo.ctrl = true;
                rest = &rest[5..];
            } else if lower.starts_with("shift+") && rest.len() > 6 {
                combo.shift = true;
                rest = &rest[6..];
            } else if lower.starts_with("alt+") && rest.len() > 4 {
                combo.alt = true;
                rest = &rest[4..];
            } else if MAC && lower.starts_with("control+") && rest.len() > 8 {
                combo.control = true;
                rest = &rest[8..];
            } else {
                break;
            }
        }
        combo.key = Key::from_name(rest)?;
        Some(combo)
    }
    pub fn storage(&self) -> String {
        format!("{}{}", self.prefix(), self.key.name())
    }
    /// The combination as the interface shows it, with the keys named as the
    /// language's keyboards name them (Ctrl is Strg on German keyboards). A
    /// Mac shows their signs, in the order of its menus.
    pub fn label(&self) -> String {
        let (ctrl, alt, shift, control) = ((self.ctrl, "key.ctrl"), (self.alt, "key.alt"), (self.shift, "key.shift"), (self.control, "key.control"));
        let mut text = String::new();
        for (held, name) in if MAC { [control, alt, shift, ctrl] } else { [control, ctrl, alt, shift] } {
            if held {
                text.push_str(crate::lang::t(name));
                text.push_str(BETWEEN_KEYS);
            }
        }
        text + &key_label(self.key)
    }
    /// The modifiers as settings store them, in English whatever the language.
    fn prefix(&self) -> String {
        let mut text = String::new();
        if self.control {
            text.push_str("Control+");
        }
        if self.ctrl {
            text.push_str("Ctrl+");
        }
        if self.alt {
            text.push_str("Alt+");
        }
        if self.shift {
            text.push_str("Shift+");
        }
        text
    }
    /// Recognize a key press. Digits also match by physical position (Shift+1
    /// types "!" on US keyboards and "=" is Shift+0 on German ones); for
    /// punctuation, Shift and AltGr are part of typing the character itself,
    /// and on a Mac the Option key.
    pub fn matches(&self, key: Key, physical: Option<Key>, modifiers: Modifiers) -> bool {
        let same_key = self.key == key || (is_digit(self.key) && physical == Some(self.key));
        if !same_key {
            return false;
        }
        let (mut ctrl, control) = held(modifiers);
        let mut alt = modifiers.alt;
        let mut shift = modifiers.shift;
        if is_symbol(self.key) {
            if MAC {
                alt &= self.alt;
            } else if ctrl && alt && !self.ctrl && !self.alt {
                ctrl = false;
                alt = false;
            }
            if !self.shift {
                shift = false;
            }
        }
        ctrl == self.ctrl && control == self.control && alt == self.alt && shift == self.shift
    }
    /// The combination a key press would be stored as in the editor.
    pub fn from_press(key: Key, physical: Option<Key>, modifiers: Modifiers) -> Option<Self> {
        if is_modifier_only(key) {
            return None;
        }
        let key = match physical {
            Some(physical) if is_digit(physical) && modifiers.shift => physical,
            _ => key,
        };
        let symbol = is_symbol(key);
        let (ctrl, control) = held(modifiers);
        let altgr = symbol && modifiers.alt && (MAC || ctrl);
        Some(KeyCombo {
            ctrl: ctrl && (MAC || !altgr),
            alt: modifiers.alt && !altgr,
            shift: modifiers.shift && !symbol,
            control,
            key,
        })
    }
}
/// What stands between the keys of a combination.
pub const BETWEEN_KEYS: &str = if MAC { "" } else { "+" };

/// Whether the key for "Ctrl" is held, and whether a Mac's Control key is.
fn held(modifiers: Modifiers) -> (bool, bool) {
    if MAC { (modifiers.command, modifiers.ctrl) } else { (modifiers.ctrl || modifiers.command, false) }
}
/// Ctrl, or the Command key of a Mac, for a key that is looked at directly.
pub const CTRL: Modifiers = if MAC { Modifiers::COMMAND } else { Modifiers::CTRL };

pub fn key_label(key: Key) -> String {
    let named = match key {
        Key::ArrowLeft => "key.left",
        Key::ArrowRight => "key.right",
        Key::ArrowUp => "key.up",
        Key::ArrowDown => "key.down",
        Key::Escape => "key.escape",
        Key::Enter => "key.enter",
        Key::Space => "key.space",
        Key::Tab => "key.tab",
        Key::Backspace => "key.backspace",
        Key::Delete => "key.delete",
        Key::Home => "key.home",
        Key::End => "key.end",
        Key::PageUp => "key.page_up",
        Key::PageDown => "key.page_down",
        _ => "",
    };
    match key {
        _ if !named.is_empty() => crate::lang::t(named).into(),
        _ => {
            let symbol = key.symbol_or_name();
            if symbol.chars().count() == 1 {
                symbol.into()
            } else {
                key.name().into()
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Keymap {
    bindings: Vec<(Command, Vec<KeyCombo>)>,
}

pub fn defaults(command: Command) -> Vec<KeyCombo> {
    info(command)
        .defaults
        .iter()
        .filter_map(|text| KeyCombo::parse(text))
        .collect()
}

impl Keymap {
    /// `overrides` maps command ids to their complete binding list (possibly empty).
    pub fn new(overrides: &BTreeMap<String, Vec<String>>) -> Self {
        let bindings = COMMANDS
            .iter()
            .map(|info| {
                let combos = match overrides.get(info.id) {
                    Some(list) => list.iter().filter_map(|t| KeyCombo::parse(t)).collect(),
                    None => defaults(info.command),
                };
                (info.command, combos)
            })
            .collect();
        Self { bindings }
    }
    pub fn bindings(&self, command: Command) -> &[KeyCombo] {
        self.bindings
            .iter()
            .find(|(c, _)| *c == command)
            .map(|(_, combos)| combos.as_slice())
            .unwrap_or(&[])
    }
    /// The first binding, for tooltips and menus.
    pub fn label(&self, command: Command) -> Option<String> {
        self.bindings(command).first().map(KeyCombo::label)
    }
    /// "Label · Shortcut", or the label alone when the command is unbound.
    pub fn hint(&self, text: &str, command: Command) -> String {
        match self.label(command) {
            Some(key) => format!("{text} · {key}"),
            None => text.into(),
        }
    }
    pub fn find(&self, key: Key, physical: Option<Key>, modifiers: Modifiers) -> Option<Command> {
        self.bindings
            .iter()
            .find(|(_, combos)| combos.iter().any(|c| c.matches(key, physical, modifiers)))
            .map(|(command, _)| *command)
    }
    pub fn owner(&self, combo: &KeyCombo) -> Option<Command> {
        self.bindings
            .iter()
            .find(|(_, combos)| combos.contains(combo))
            .map(|(command, _)| *command)
    }
    fn set(&mut self, command: Command, combos: Vec<KeyCombo>) {
        if let Some(entry) = self.bindings.iter_mut().find(|(c, _)| *c == command) {
            entry.1 = combos;
        }
    }
    /// Store only commands whose bindings differ from Lightroom's defaults.
    pub fn overrides(&self) -> BTreeMap<String, Vec<String>> {
        self.bindings
            .iter()
            .filter(|(command, combos)| *combos != defaults(*command))
            .map(|(command, combos)| {
                (
                    info(*command).id.to_owned(),
                    combos.iter().map(KeyCombo::storage).collect(),
                )
            })
            .collect()
    }
}

/// State for the shortcut editor window.
#[derive(Default)]
pub struct Editor {
    pub draft: Option<Keymap>,
    capturing: Option<Command>,
    message: Option<String>,
}

pub enum EditorResult {
    Open,
    Save(BTreeMap<String, Vec<String>>),
    Close,
}

impl Editor {
    pub fn open(&mut self, overrides: &BTreeMap<String, Vec<String>>) {
        self.draft = Some(Keymap::new(overrides));
        self.capturing = None;
        self.message = None;
    }
    pub fn is_open(&self) -> bool {
        self.draft.is_some()
    }
    pub fn show(&mut self, ctx: &egui::Context) -> EditorResult {
        let Some(mut draft) = self.draft.take() else {
            return EditorResult::Close;
        };
        let mut result = EditorResult::Open;
        let mut open = true;
        // While waiting for a key, take the next press before any widget does.
        if let Some(command) = self.capturing {
            let press = ctx.input_mut(|input| {
                let mut found = None;
                input.events.retain(|event| match event {
                    egui::Event::Key {
                        key,
                        physical_key,
                        pressed: true,
                        modifiers,
                        ..
                    } if found.is_none() => {
                        found = Some((*key, *physical_key, *modifiers));
                        false
                    }
                    egui::Event::Text(_) => false,
                    _ => true,
                });
                found
            });
            if let Some((key, physical, modifiers)) = press {
                self.capturing = None;
                if key == Key::Escape && modifiers.is_none() {
                    self.message = None;
                } else if let Some(combo) = KeyCombo::from_press(key, physical, modifiers) {
                    self.message = None;
                    if let Some(previous) = draft.owner(&combo).filter(|c| *c != command) {
                        let remaining: Vec<_> = draft
                            .bindings(previous)
                            .iter()
                            .copied()
                            .filter(|c| *c != combo)
                            .collect();
                        draft.set(previous, remaining);
                        self.message = Some(crate::lang::tf(
                            "shortcuts.moved",
                            &[("key", &combo.label()), ("command", info(previous).title())],
                        ));
                    }
                    let mut combos = draft.bindings(command).to_vec();
                    if !combos.contains(&combo) {
                        combos.push(combo);
                    }
                    draft.set(command, combos);
                }
            }
        }
        egui::Window::new(crate::lang::t("command.help"))
            .id(egui::Id::unique("shortcut-editor"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(574.)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(
                        crate::lang::t("shortcuts.hint"),
                    )
                    .small()
                    .color(crate::theme::pal().muted),
                );
                if let Some(message) = &self.message {
                    ui.label(RichText::new(message).small().color(crate::theme::pal().accent));
                }
                ui.add_space(6.);
                let height = (ctx.content_rect().height() - 220.).clamp(220., 560.);
                egui::ScrollArea::vertical()
                    .max_height(height)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for group in GROUPS {
                            ui.add_space(6.);
                            ui.label(RichText::new(group_title(group)).strong());
                            ui.add_space(2.);
                            for info in COMMANDS.iter().filter(|i| i.group == group) {
                                ui.horizontal(|ui| {
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(250., 22.),
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            ui.set_width(250.);
                                            ui.add(egui::Label::new(info.title()).truncate());
                                        },
                                    );
                                    let mut remove = None;
                                    for combo in draft.bindings(info.command) {
                                        if ui
                                            .small_button(combo.label())
                                            .on_hover_text(crate::lang::t("shortcuts.remove"))
                                            .clicked()
                                        {
                                            remove = Some(*combo);
                                        }
                                    }
                                    if let Some(combo) = remove {
                                        let rest = draft
                                            .bindings(info.command)
                                            .iter()
                                            .copied()
                                            .filter(|c| *c != combo)
                                            .collect();
                                        draft.set(info.command, rest);
                                    }
                                    if self.capturing == Some(info.command) {
                                        ui.label(
                                            RichText::new(crate::lang::t("shortcuts.press"))
                                                .small()
                                                .color(crate::theme::pal().accent),
                                        );
                                    } else if ui
                                        .small_button("+")
                                        .on_hover_text(crate::lang::t("shortcuts.add"))
                                        .clicked()
                                    {
                                        self.capturing = Some(info.command);
                                        self.message = None;
                                    }
                                });
                            }
                        }
                    });
                ui.add_space(8.);
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.add(crate::dialogs::button(crate::lang::t("shortcuts.reset"))).clicked() {
                        draft = Keymap::new(&BTreeMap::new());
                        self.capturing = None;
                        self.message = None;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(crate::dialogs::primary(ui, crate::lang::t("shortcuts.save"))).clicked() {
                            result = EditorResult::Save(draft.overrides());
                        }
                        if ui.add(crate::dialogs::button(crate::lang::t("dialog.cancel"))).clicked() {
                            result = EditorResult::Close;
                        }
                    });
                });
            });
        if !open {
            result = EditorResult::Close;
        }
        match result {
            EditorResult::Open => self.draft = Some(draft),
            _ => self.capturing = None,
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Modifiers = Modifiers::NONE;
    const SHIFT: Modifiers = Modifiers::SHIFT;
    /// What is held for a "[" or "]" on a German keyboard.
    const ALT_GR: Modifiers = if MAC { Modifiers::ALT } else { Modifiers { alt: true, ..Modifiers::CTRL } };

    #[test]
    fn defaults_parse_and_never_collide() {
        let keymap = Keymap::new(&BTreeMap::new());
        let mut seen = std::collections::HashMap::new();
        for info in COMMANDS {
            assert_eq!(defaults(info.command).len(), info.defaults.len(), "{}", info.id);
            for combo in keymap.bindings(info.command) {
                assert_eq!(KeyCombo::parse(&combo.storage()), Some(*combo));
                if let Some(other) = seen.insert(*combo, info.id) {
                    panic!("{} is bound to both {other} and {}", combo.label(), info.id);
                }
            }
        }
        assert!(keymap.overrides().is_empty());
    }

    #[test]
    fn lightroom_keys_reach_their_commands() {
        let keymap = Keymap::new(&BTreeMap::new());
        let find = |key, physical, modifiers| keymap.find(key, physical, modifiers);
        assert_eq!(find(Key::Num3, Some(Key::Num3), NONE), Some(Command::Rate(3)));
        // US Shift+3 is "#"; German Shift+0 is "=". Both are the digit keys.
        assert_eq!(find(Key::Num3, Some(Key::Num3), SHIFT), Some(Command::RateAndNext(3)));
        assert_eq!(find(Key::Equals, Some(Key::Num0), SHIFT), Some(Command::RateAndNext(0)));
        assert_eq!(find(Key::P, None, NONE), Some(Command::Pick));
        assert_eq!(find(Key::P, None, SHIFT), Some(Command::PickAndNext));
        assert_eq!(find(Key::CloseBracket, None, NONE), Some(Command::RateUp));
        assert_eq!(find(Key::CloseBracket, None, CTRL), Some(Command::RotateRight));
        // German: Ctrl+"=" needs Shift; AltGr+9 types "]".
        assert_eq!(find(Key::Equals, Some(Key::Num0), CTRL | SHIFT), Some(Command::ZoomIn));
        assert_eq!(
            find(Key::CloseBracket, Some(Key::Num9), ALT_GR),
            Some(Command::RateUp)
        );
        assert_eq!(find(Key::Z, None, NONE), Some(Command::ToggleZoom));
        assert_eq!(find(Key::Enter, None, CTRL), Some(Command::Play));
        assert_eq!(find(Key::Enter, None, NONE), Some(Command::Loupe));
        // Filter: the search as in Lightroom, the bar, and the on/off switch.
        assert_eq!(find(Key::F, None, CTRL), Some(Command::Filters));
        assert_eq!(find(Key::F, None, CTRL | SHIFT), Some(Command::FilterBar));
        assert_eq!(find(Key::L, None, CTRL), Some(Command::FilterToggle));
        // Selection as in Lightroom's Edit menu.
        assert_eq!(find(Key::A, None, CTRL), Some(Command::SelectAll));
        assert_eq!(find(Key::D, None, CTRL), Some(Command::SelectNone));
        assert_eq!(info(Command::FilterToggle).title(), "Switch the filter off or on");
        assert_eq!(group_title("Filter"), "Filter");
    }

    /// Commands, groups, and keys are named by the language file; the English
    /// file says exactly what the program has built in.
    #[test]
    fn every_command_group_and_key_is_named_in_the_language_file() {
        for info in COMMANDS {
            assert_eq!(
                crate::lang::try_t(&format!("command.{}", info.id)),
                Some(info.label),
                "command.{} in lang/en.toml",
                info.id
            );
        }
        for group in GROUPS {
            let key = format!("command.group.{}", group.to_lowercase().replace(' ', "-"));
            assert_eq!(crate::lang::try_t(&key), Some(group), "{key}");
        }
        for (key, label, on_a_mac) in [
            (Key::ArrowLeft, "Left", "←"),
            (Key::ArrowDown, "Down", "↓"),
            (Key::Escape, "Esc", "esc"),
            (Key::Enter, "Enter", "⏎"),
            (Key::Space, "Space", "Space"),
            (Key::Delete, "Delete", "⌦"),
            (Key::Home, "Home", "fn←"),
            (Key::PageDown, "PageDown", "fn↓"),
            (Key::F11, "F11", "F11"),
            (Key::L, "L", "L"),
        ] {
            assert_eq!(key_label(key), if MAC { on_a_mac } else { label });
        }
        let combo = KeyCombo::parse("Ctrl+Alt+Shift+Left").unwrap();
        assert_eq!(combo.label(), if MAC { "⌥⇧⌘←" } else { "Ctrl+Alt+Shift+Left" });
        assert_eq!(combo.storage(), "Ctrl+Alt+Shift+Left", "stored in English whatever the language");
        assert_eq!(KeyCombo::parse(&combo.storage()), Some(combo));
    }

    #[test]
    fn overrides_round_trip_and_only_store_changes() {
        let mut overrides = BTreeMap::new();
        overrides.insert("rotate-right".to_string(), vec!["R".to_string()]);
        overrides.insert("pick".to_string(), vec![]);
        let keymap = Keymap::new(&overrides);
        assert_eq!(keymap.find(Key::R, None, NONE), Some(Command::RotateRight));
        assert_eq!(keymap.find(Key::P, None, NONE), None);
        assert_eq!(keymap.overrides(), overrides);
        assert_eq!(keymap.label(Command::Pick), None);
        assert_eq!(keymap.hint("Rotate", Command::RotateRight), "Rotate · R");
    }

    #[test]
    fn editor_captures_a_key_and_moves_it_from_its_previous_command() {
        let ctx = egui::Context::default();
        let mut editor = Editor::default();
        editor.open(&BTreeMap::new());
        editor.capturing = Some(Command::RotateRight);
        let mut input = egui::RawInput::default();
        input.events.push(egui::Event::Key {
            key: Key::P,
            physical_key: Some(Key::P),
            pressed: true,
            repeat: false,
            modifiers: NONE,
        });
        let mut result = None;
        let _ = ctx.run_pass(input, |ctx| result = Some(editor.show(ctx)));
        assert!(matches!(result, Some(EditorResult::Open)));
        let draft = editor.draft.as_ref().unwrap();
        assert!(draft.bindings(Command::RotateRight).contains(&KeyCombo::parse("P").unwrap()));
        assert!(draft.bindings(Command::Pick).is_empty());
        assert!(editor.message.as_deref().unwrap().contains("Flag as pick"));
        assert_eq!(draft.overrides().get("pick"), Some(&Vec::<String>::new()));
        assert!(editor.capturing.is_none());
    }

    #[test]
    fn captured_presses_store_layout_independent_keys() {
        assert_eq!(
            KeyCombo::from_press(Key::Exclamationmark, Some(Key::Num1), SHIFT),
            KeyCombo::parse("Shift+1")
        );
        assert_eq!(
            KeyCombo::from_press(Key::OpenBracket, Some(Key::Num8), ALT_GR),
            KeyCombo::parse("OpenBracket")
        );
        assert_eq!(KeyCombo::parse("Ctrl+Shift+O").unwrap().label(), if MAC { "⇧⌘O" } else { "Ctrl+Shift+O" });
        assert_eq!(KeyCombo::parse("Ctrl+CloseBracket").unwrap().label(), if MAC { "⌘]" } else { "Ctrl+]" });
    }

    /// The Control key of a Mac is a key of its own, and no other system
    /// takes it for Ctrl.
    #[test]
    fn a_mac_tells_command_from_control() {
        let keymap = Keymap::new(&BTreeMap::new());
        let with_both = CTRL | Modifiers::CTRL;
        if !MAC {
            assert_eq!(KeyCombo::parse("Control+Ctrl+F"), None);
            assert_eq!(keymap.find(Key::F11, None, NONE), Some(Command::WindowFullscreen));
            assert_eq!(keymap.find(Key::A, None, Modifiers::CTRL), Some(Command::SelectAll));
            return;
        }
        assert_eq!(keymap.find(Key::F, None, with_both), Some(Command::WindowFullscreen));
        assert_eq!(keymap.label(Command::WindowFullscreen).as_deref(), Some("⌃⌘F"));
        assert_eq!(keymap.find(Key::F, None, CTRL), Some(Command::Filters));
        assert_eq!(keymap.find(Key::A, None, Modifiers::CTRL), None);
        let combo = KeyCombo::from_press(Key::K, Some(Key::K), Modifiers::CTRL | SHIFT).unwrap();
        assert_eq!((combo.storage().as_str(), combo.label().as_str()), ("Control+Shift+K", "⌃⇧K"));
        assert_eq!(KeyCombo::parse(&combo.storage()), Some(combo));
        // Option types a character where the keyboard needs it for that, and
        // is a key of a combination everywhere else.
        assert_eq!(keymap.find(Key::OpenBracket, Some(Key::Num5), Modifiers::ALT), Some(Command::RateDown));
        assert_eq!(keymap.find(Key::Num0, Some(Key::Num0), CTRL | Modifiers::ALT), Some(Command::Fill));
        assert_eq!(keymap.find(Key::P, Some(Key::P), Modifiers::ALT), None);
    }
}
