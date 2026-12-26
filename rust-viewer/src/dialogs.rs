//! Small editor windows shared by the library and focused photo view.

use crate::lang::{self, t, tf};
use crate::persistence::ViewPreferences;
use crate::theme::pal;
use eframe::egui::{
    self, Align, Align2, Button, Color32, DragValue, Layout, Rect, RichText, Sense, Stroke, StrokeKind, TextStyle, UiBuilder,
    Vec2, Window, pos2, vec2,
};

pub enum Action {
    SavePreferences(ViewPreferences),
    /// Write preferences, shortcuts, and presets to a file.
    ExportSettings,
    /// Read them from a file exported on another computer.
    ImportSettings,
    /// Windows only: elsewhere the system's own settings do it.
    #[cfg(windows)]
    SetupDefaults,
    EditShortcuts,
    OpenLicenses,
    /// Delete what is kept from the photos on disk.
    EmptyStore,
}

#[derive(Default)]
pub struct Dialogs {
    pub show_preferences: bool,
    pub draft_preferences: ViewPreferences,
    /// Languages that can be chosen: (code, name).
    languages: Vec<(String, String)>,
    /// The part of the preferences shown.
    pub section: Section,
    /// What is kept from the photos on disk, in bytes; `None` while it is
    /// being counted. And the most that is kept.
    pub store_bytes: Option<u64>,
    pub store_limit: u64,
}
impl Dialogs {
    pub fn open_preferences(&mut self, preferences: &ViewPreferences) {
        self.draft_preferences = preferences.clone();
        self.languages = crate::lang::available(crate::lang::directory().as_deref());
        self.show_preferences = true;
    }
    pub fn busy(&self) -> bool {
        self.show_preferences
    }
    pub fn show(&mut self, ctx: &egui::Context) -> Vec<Action> {
        let mut actions = Vec::new();
        if self.show_preferences {
            self.preferences(ctx, &mut actions);
        }
        actions
    }

    fn preferences(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let mut open = true;
        let mut close = false;
        // As large as the window allows, up to a comfortable reading size.
        let content = ctx.content_rect();
        let size = vec2((content.width() - 64.).clamp(560., 800.), (content.height() - 130.).clamp(300., 560.));
        Window::new(t("preferences.title"))
            .id(egui::Id::unique("preferences-dialog"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .fixed_size(size)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                let body = size.y - 50.;
                ui.horizontal_top(|ui| {
                    // The sections; the one shown has a soft fill.
                    ui.allocate_ui_with_layout(vec2(SECTIONS, body), Layout::top_down(Align::Min), |ui| {
                        ui.set_min_size(vec2(SECTIONS, body));
                        ui.spacing_mut().item_spacing.y = 2.;
                        for section in Section::ALL {
                            if section_entry(ui, section.label(), self.section == section).clicked() {
                                self.section = section;
                            }
                        }
                    });
                    let (line, _) = ui.allocate_exact_size(vec2(17., body), Sense::hover());
                    ui.painter().vline(line.center().x, line.y_range(), Stroke::new(1., pal().tint(16)));
                    ui.allocate_ui_with_layout(vec2(ui.available_width(), body), Layout::top_down(Align::Min), |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt(("preferences-page", self.section as usize))
                            .auto_shrink([false, false])
                            .max_height(body)
                            .show(ui, |ui| {
                                // Clear of the scroll bar.
                                ui.set_width(ui.available_width() - 12.);
                                ui.label(RichText::new(self.section.label()).size(18.).strong());
                                if self.section == Section::Overlay {
                                    ui.label(RichText::new(t("overlay.hint")).small().color(pal().muted));
                                }
                                ui.add_space(6.);
                                self.page(ui, actions, &mut close);
                            });
                    });
                });
                ui.separator();
                button_row(ui, |ui| {
                    if ui.add(primary(ui, t("preferences.save"))).clicked() {
                        self.draft_preferences.normalize();
                        actions.push(Action::SavePreferences(self.draft_preferences.clone()));
                        close = true;
                    }
                    if ui.add(button(t("dialog.cancel"))).clicked() {
                        close = true;
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.label(
                            RichText::new(concat!("Photo Desk ", env!("CARGO_PKG_VERSION")))
                                .small()
                                .color(pal().muted),
                        );
                        if ui
                            .link(RichText::new(t("preferences.licenses")).small())
                            .on_hover_text(t("preferences.licenses_hint"))
                            .clicked()
                        {
                            actions.push(Action::OpenLicenses);
                        }
                    });
                });
            });
        self.show_preferences = open && !close;
    }

    /// The settings of the section shown, one row each.
    fn page(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>, close: &mut bool) {
        let draft = &mut self.draft_preferences;
        match self.section {
            Section::General => {
                // Offered once a language file sits in the lang folder.
                if self.languages.len() > 1 {
                    let current = self
                        .languages
                        .iter()
                        .find(|(code, _)| *code == draft.language)
                        .map_or("English", |(_, name)| name.as_str())
                        .to_owned();
                    setting_row(ui, t("preferences.language"), None, CONTROL, |ui| {
                        egui::ComboBox::from_id_salt("interface-language").selected_text(current).width(DROPDOWN).show_ui(ui, |ui| {
                            for (code, name) in &self.languages {
                                ui.selectable_value(&mut draft.language, code.clone(), name);
                            }
                        });
                    });
                }
                // Dates and numbers follow the language unless chosen here.
                let dates = std::iter::once(&crate::lang::AUTO).chain(crate::lang::DATE_FORMATS);
                let dates: Vec<(String, String)> = dates.map(|choice| ((*choice).to_owned(), crate::lang::date_example(choice))).collect();
                setting_row(ui, t("preferences.date_format"), None, CONTROL, |ui| dropdown(ui, "date-format", &mut draft.date_format, &dates));
                let numbers = std::iter::once(&crate::lang::AUTO).chain(crate::lang::NUMBER_FORMATS);
                let numbers: Vec<(String, String)> = numbers.map(|choice| ((*choice).to_owned(), crate::lang::number_example(choice))).collect();
                setting_row(ui, t("preferences.number_format"), None, CONTROL, |ui| dropdown(ui, "number-format", &mut draft.number_format, &numbers));
            }
            Section::Appearance => {
                let appearances = choices(&[("system", "preferences.appearance_system"), ("light", "preferences.appearance_light"), ("dark", "preferences.appearance_dark")]);
                setting_row(ui, t("preferences.appearance"), Some(t("preferences.appearance_hint")), CONTROL, |ui| {
                    dropdown(ui, "appearance", &mut draft.appearance, &appearances)
                });
                let backgrounds = choices(&[("auto", "preferences.background_auto"), ("dark", "preferences.background_dark")]);
                setting_row(ui, t("preferences.background"), None, CONTROL, |ui| dropdown(ui, "photo-background", &mut draft.background, &backgrounds));
                #[cfg(windows)]
                switch_row(ui, t("preferences.merge_title_bar"), Some(t("preferences.merge_title_bar_hint")), &mut draft.merge_title_bar);
                switch_row(ui, t("preferences.show_ribbon"), Some(t("preferences.show_ribbon_hint")), &mut draft.show_ribbon);
            }
            Section::Viewing => {
                let sizings = vec![("fit".to_owned(), t("command.fit").to_owned()), ("fill".to_owned(), t("preferences.sizing_fill").to_owned())];
                setting_row(ui, t("preferences.sizing"), None, CONTROL, |ui| dropdown(ui, "photo-sizing", &mut draft.photo_sizing, &sizings));
                switch_row(ui, t("preferences.start_fullscreen"), None, &mut draft.start_fullscreen);
                switch_row(ui, t("preferences.external_focused"), None, &mut draft.external_focused);
                switch_row(ui, t("preferences.filmstrip_centred"), Some(t("preferences.filmstrip_centred_hint")), &mut draft.filmstrip_centred);
                setting_row(ui, t("preferences.slideshow"), None, CONTROL, |ui| {
                    ui.label(t("preferences.seconds"));
                    ui.add(DragValue::new(&mut draft.slideshow_seconds).range(1..=60));
                });
            }
            Section::Overlay => {
                let overlay = &mut draft.overlay;
                let corners = vec![(false, t("overlay.left").to_owned()), (true, t("overlay.right").to_owned())];
                setting_row(ui, t("overlay.corner"), None, CONTROL, |ui| dropdown(ui, "overlay-corner", &mut overlay.right, &corners));
                let items: Vec<(String, String)> = crate::persistence::OVERLAY_ITEMS
                    .iter()
                    .map(|item| ((*item).to_owned(), t(&format!("overlay.item.{item}")).to_owned()))
                    .collect();
                // Three lines a set, one under the other.
                let lines = vec2(CONTROL.x, 3. * CONTROL.y + 2. * 6.);
                for (set, chosen) in overlay.sets.iter_mut().enumerate() {
                    setting_row(ui, t(["overlay.set1", "overlay.set2"][set]), None, lines, |ui| {
                        ui.with_layout(Layout::top_down(Align::Max), |ui| {
                            ui.spacing_mut().item_spacing.y = 6.;
                            for (line, item) in chosen.iter_mut().enumerate() {
                                dropdown(ui, ("overlay-item", set, line), item, &items);
                            }
                        });
                    });
                }
            }
            Section::Files => {
                switch_row(ui, t("preferences.write_xmp"), Some(t("preferences.write_xmp_hint")), &mut draft.write_xmp);
                setting_row(ui, t("preferences.nearby"), Some(t("preferences.nearby_hint")), CONTROL, |ui| {
                    ui.label(t("preferences.minutes"));
                    ui.add(DragValue::new(&mut draft.nearby_minutes).range(1..=crate::persistence::NEARBY_MINUTES_MOST));
                });
                switch_row(ui, t("preferences.raw_develop"), Some(t("preferences.raw_develop_hint")), &mut draft.raw_develop);
                let size = match self.store_bytes {
                    Some(bytes) => tf("preferences.store_size", &[("size", &lang::size(bytes)), ("limit", &lang::size(self.store_limit))]),
                    None => t("preferences.store_counting").to_owned(),
                };
                setting_row(ui, t("preferences.store"), Some(t("preferences.store_hint")), CONTROL, |ui| {
                    // Right to left: the button at the edge, the size before it.
                    let something = self.store_bytes.is_some_and(|bytes| bytes > 0);
                    if ui.add_enabled(something, button(t("preferences.store_empty"))).clicked() {
                        actions.push(Action::EmptyStore);
                    }
                    ui.label(RichText::new(size).color(pal().muted));
                });
            }
            Section::Keyboard => {
                setting_row(ui, t("preferences.shortcuts_title"), Some(t("preferences.shortcuts_hint")), CONTROL, |ui| {
                    if ui.add(button(t("preferences.change"))).clicked() {
                        actions.push(Action::EditShortcuts);
                    }
                });
            }
            Section::System => {
                #[cfg(windows)]
                setting_row(ui, t("preferences.windows"), Some(t("preferences.windows_hint")), CONTROL, |ui| {
                    if ui.add(button(t("preferences.windows_setup"))).clicked() {
                        actions.push(Action::SetupDefaults);
                    }
                });
                setting_row(ui, t("settings.transfer"), Some(t("settings.transfer_hint")), vec2(250., CONTROL.y), |ui| {
                    if ui.add(button(t("settings.import"))).clicked() {
                        actions.push(Action::ImportSettings);
                        *close = true;
                    }
                    if ui.add(button(t("settings.export"))).clicked() {
                        actions.push(Action::ExportSettings);
                    }
                });
            }
        }
    }
}

/// The parts of the preferences, in the order listed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Section {
    #[default]
    General,
    Appearance,
    Viewing,
    Overlay,
    Files,
    Keyboard,
    System,
}
impl Section {
    pub const ALL: [Self; 7] = [Self::General, Self::Appearance, Self::Viewing, Self::Overlay, Self::Files, Self::Keyboard, Self::System];
    fn label(self) -> &'static str {
        t(match self {
            Self::General => "preferences.section_general",
            Self::Appearance => "preferences.section_appearance",
            Self::Viewing => "preferences.section_viewing",
            Self::Overlay => "overlay.title",
            Self::Files => "preferences.section_files",
            Self::Keyboard => "preferences.section_keyboard",
            Self::System => "preferences.section_system",
        })
    }
}

/// Width of the list of sections.
const SECTIONS: f32 = 172.;
/// Room for a setting's control at the right of its row.
const CONTROL: Vec2 = vec2(236., 30.);
/// Every dropdown in the preferences is this wide.
const DROPDOWN: f32 = 220.;

/// An entry in a list of sections; the one shown has a soft fill.
pub(crate) fn section_entry(ui: &mut egui::Ui, label: &str, selected: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 32.), Sense::click());
    let fill = if selected {
        pal().tint(26)
    } else if response.hovered() {
        pal().tint(14)
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, 8., fill);
    if response.has_focus() {
        ui.painter().rect_stroke(rect, 8., Stroke::new(1., pal().accent), StrokeKind::Inside);
    }
    let font = TextStyle::Body.resolve(ui.style());
    let color = if selected { pal().text } else { pal().text_soft };
    ui.painter().text(rect.left_center() + vec2(12., 0.), Align2::LEFT_CENTER, label, font, color);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, selected, label));
    response
}

/// One setting: its name and what it does on the left, its control at the
/// right in `control` (width and height), a thin line below. Where the page
/// is too narrow for both, the control goes under the text.
pub(crate) fn setting_row(ui: &mut egui::Ui, title: &str, hint: Option<&str>, control: Vec2, add: impl FnOnce(&mut egui::Ui)) {
    row(ui, title, hint, control, Sense::hover(), add);
}

/// [`setting_row`], answering to `sense` over the whole row.
fn row(ui: &mut egui::Ui, title: &str, hint: Option<&str>, control: Vec2, sense: Sense, add: impl FnOnce(&mut egui::Ui)) -> egui::Response {
    const PAD: f32 = 12.;
    const GAP: f32 = 24.;
    let width = ui.available_width();
    let stacked = width - control.x - GAP < 200.;
    let text_width = if stacked { width } else { width - control.x - GAP };
    let title = ui.painter().layout(title.to_owned(), TextStyle::Body.resolve(ui.style()), pal().text, text_width);
    let hint = hint.map(|hint| ui.painter().layout(hint.to_owned(), TextStyle::Small.resolve(ui.style()), pal().muted, text_width));
    let text_height = title.size().y + hint.as_ref().map_or(0., |hint| 3. + hint.size().y);
    let height = if stacked { text_height + 8. + control.y } else { text_height.max(control.y) };
    let (rect, response) = ui.allocate_exact_size(vec2(width, height + 2. * PAD), sense);
    let inner = rect.shrink2(vec2(0., PAD));
    let text_top = if stacked { inner.top() } else { inner.center().y - text_height / 2. };
    let below_title = text_top + title.size().y + 3.;
    ui.painter().galley(pos2(inner.left(), text_top), title, pal().text);
    if let Some(hint) = hint {
        ui.painter().galley(pos2(inner.left(), below_title), hint, pal().muted);
    }
    let (place, layout) = if stacked {
        let top = inner.top() + text_height + 8.;
        (Rect::from_min_size(pos2(inner.left(), top), control), Layout::left_to_right(Align::Center))
    } else {
        (Rect::from_min_max(pos2(inner.right() - control.x, inner.top()), inner.right_bottom()), Layout::right_to_left(Align::Center))
    };
    ui.scope_builder(UiBuilder::new().max_rect(place).layout(layout), add);
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1., pal().tint(14)));
    response
}

/// A setting that is on or off. As with a checkbox, a click anywhere on
/// the row switches it, not only on the switch.
fn switch_row(ui: &mut egui::Ui, title: &str, hint: Option<&str>, value: &mut bool) {
    let mut switched = false;
    let on = *value;
    let response = row(ui, title, hint, CONTROL, Sense::click(), |ui| {
        switched = switch(ui, on, true).clicked();
    });
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, title));
    if switched || response.clicked() {
        *value = !*value;
    }
}

/// The app's on/off switch: a pill with a round knob, in the accent colour
/// when on.
pub(crate) fn switch(ui: &mut egui::Ui, on: bool, enabled: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(36., 28.), if enabled { Sense::click() } else { Sense::hover() });
    let track = Rect::from_center_size(rect.center(), vec2(28., 15.));
    let (fill, knob) = if !enabled {
        (pal().tint(10), pal().disabled)
    } else if on {
        (pal().accent_tint(90), pal().accent)
    } else {
        (pal().tint(if response.hovered() { 34 } else { 22 }), pal().text_soft)
    };
    ui.painter().rect_filled(track, 7.5, fill);
    let x = if on && enabled { track.right() - 7.5 } else { track.left() + 7.5 };
    ui.painter().circle_filled(pos2(x, track.center().y), 5.5, knob);
    if response.has_focus() {
        ui.painter().rect_stroke(track.expand(2.), 9.5, Stroke::new(1., pal().accent), StrokeKind::Outside);
    }
    response
}

/// A dropdown of `choices` (value, label), `width` wide; one whose value
/// is not among them shows the first. The app's one dropdown: the
/// preferences and the chart editor use it. Returns whether the value
/// changed.
pub(crate) fn dropdown_of<T: PartialEq + Clone>(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    value: &mut T,
    choices: &[(T, String)],
    width: f32,
) -> bool {
    let shown = choices.iter().find(|(choice, _)| choice == value).or(choices.first()).map_or("", |(_, label)| label.as_str());
    let mut changed = false;
    egui::ComboBox::from_id_salt(id).selected_text(shown).width(width).height(420.).show_ui(ui, |ui| {
        for (choice, label) in choices {
            changed |= ui.selectable_value(value, choice.clone(), label.as_str()).changed();
        }
    });
    changed
}
/// The dropdown at the width of a preferences row.
fn dropdown<T: PartialEq + Clone>(ui: &mut egui::Ui, id: impl std::hash::Hash + std::fmt::Debug, value: &mut T, choices: &[(T, String)]) {
    dropdown_of(ui, id, value, choices, DROPDOWN);
}

/// Choices whose labels are text keys.
fn choices(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs.iter().map(|(value, key)| ((*value).to_owned(), t(key).to_owned())).collect()
}

/// Dialog buttons, right-aligned on one row of their own height. A plain
/// right-to-left layout would take all the remaining height and center the
/// buttons in it, leaving the dialog mostly empty.
pub(crate) fn button_row(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), 32.0),
        Layout::right_to_left(Align::Center),
        add,
    );
}

pub(crate) fn button(label: &str) -> Button<'_> {
    Button::new(label).min_size(egui::vec2(82.0, 30.0))
}
pub(crate) fn primary<'a>(ui: &egui::Ui, label: &'a str) -> Button<'a> {
    // The accent itself is 4.49:1 on this fill in the light set; `lit` is
    // the text colour of every lit control.
    Button::new(RichText::new(label).color(crate::theme::pal().lit))
        .fill(ui.visuals().selection.bg_fill)
        .min_size(egui::vec2(108.0, 30.0))
}
