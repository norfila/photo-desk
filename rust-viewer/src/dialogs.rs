//! Small editor windows shared by the library and focused photo view.

use crate::lang::t;
use crate::persistence::ViewPreferences;
use eframe::egui::{
    self, Align, Button, DragValue, Grid, Layout, RichText, Vec2, Window,
};

pub enum Action {
    SavePreferences(ViewPreferences),
    /// Write preferences, shortcuts, and presets to a file.
    ExportSettings,
    /// Read them from a file exported on another computer.
    ImportSettings,
    SetupDefaults,
    EditShortcuts,
    OpenLicenses,
}

#[derive(Default)]
pub struct Dialogs {
    pub show_preferences: bool,
    pub draft_preferences: ViewPreferences,
    /// Languages that can be chosen: (code, name).
    languages: Vec<(String, String)>,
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
        Window::new(t("preferences.title"))
            .id(egui::Id::unique("preferences-dialog"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(504.0)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                // The choices scroll in a small window; the buttons below stay in reach.
                let height = (ctx.content_rect().height() - 150.0).max(220.0);
                egui::ScrollArea::vertical()
                    .max_height(height)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                    ui.add_space(3.0);
                    ui.label(RichText::new(t("preferences.opening")).strong());
                    ui.label(
                        RichText::new(t("preferences.opening_hint"))
                            .small()
                            .color(crate::theme::pal().muted),
                    );
                    ui.add_space(13.0);
                    ui.checkbox(
                        &mut self.draft_preferences.external_focused,
                        t("preferences.external_focused"),
                    );
                    ui.add_space(4.0);
                    ui.checkbox(
                        &mut self.draft_preferences.show_ribbon,
                        t("preferences.show_ribbon"),
                    );
                    ui.add_space(4.0);
                    ui.checkbox(
                        &mut self.draft_preferences.start_fullscreen,
                        t("preferences.start_fullscreen"),
                    );
                    ui.add_space(10.0);
                    Grid::new("preferences-grid")
                        .num_columns(2)
                        .spacing([22.0, 14.0])
                        .show(ui, |ui| {
                            ui.label(t("preferences.sizing"));
                            egui::ComboBox::from_id_salt("photo-sizing")
                                .selected_text(if self.draft_preferences.photo_sizing == "fit" {
                                    t("command.fit")
                                } else {
                                    t("preferences.sizing_fill")
                                })
                                .width(220.0)
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(
                                        &mut self.draft_preferences.photo_sizing,
                                        "fit".into(),
                                        t("command.fit"),
                                    );
                                    ui.selectable_value(
                                        &mut self.draft_preferences.photo_sizing,
                                        "fill".into(),
                                        t("preferences.sizing_fill"),
                                    );
                                });
                            ui.end_row();
                            ui.label(t("preferences.appearance"));
                            let appearances = [
                                ("system", t("preferences.appearance_system")),
                                ("light", t("preferences.appearance_light")),
                                ("dark", t("preferences.appearance_dark")),
                            ];
                            egui::ComboBox::from_id_salt("appearance")
                                .selected_text(
                                    appearances
                                        .iter()
                                        .find(|(value, _)| *value == self.draft_preferences.appearance)
                                        .map_or(appearances[0].1, |(_, label)| *label),
                                )
                                .width(220.0)
                                .show_ui(ui, |ui| {
                                    for (value, label) in appearances {
                                        ui.selectable_value(
                                            &mut self.draft_preferences.appearance,
                                            value.into(),
                                            label,
                                        );
                                    }
                                });
                            ui.end_row();
                            ui.label(t("preferences.background"));
                            egui::ComboBox::from_id_salt("photo-background")
                                .selected_text(match self.draft_preferences.background.as_str() {
                                    "#08090a" => t("preferences.background_black"),
                                    "#303030" => t("preferences.background_gray"),
                                    _ => t("preferences.background_charcoal"),
                                })
                                .width(220.0)
                                .show_ui(ui, |ui| {
                                    for (color, label) in [
                                        ("#121416", t("preferences.background_charcoal")),
                                        ("#08090a", t("preferences.background_black")),
                                        ("#303030", t("preferences.background_gray")),
                                    ] {
                                        ui.selectable_value(
                                            &mut self.draft_preferences.background,
                                            color.into(),
                                            label,
                                        );
                                    }
                                });
                            ui.end_row();
                            ui.label(t("preferences.slideshow"));
                            ui.horizontal(|ui| {
                                ui.add(
                                    DragValue::new(&mut self.draft_preferences.slideshow_seconds)
                                        .range(1..=60),
                                );
                                ui.label(t("preferences.seconds"));
                            });
                            ui.end_row();
                            // Offered once a language file sits in the lang folder.
                            if self.languages.len() > 1 {
                                ui.label(t("preferences.language"));
                                let current = self
                                    .languages
                                    .iter()
                                    .find(|(code, _)| *code == self.draft_preferences.language)
                                    .map_or("English", |(_, name)| name.as_str());
                                egui::ComboBox::from_id_salt("interface-language")
                                    .selected_text(current)
                                    .width(220.0)
                                    .show_ui(ui, |ui| {
                                        for (code, name) in &self.languages {
                                            ui.selectable_value(
                                                &mut self.draft_preferences.language,
                                                code.clone(),
                                                name,
                                            );
                                        }
                                    });
                                ui.end_row();
                            }
                            // Dates and numbers follow the language unless chosen here.
                            ui.label(t("preferences.date_format"));
                            egui::ComboBox::from_id_salt("date-format")
                                .selected_text(crate::lang::date_example(&self.draft_preferences.date_format))
                                .width(220.0)
                                .show_ui(ui, |ui| {
                                    for choice in std::iter::once(&crate::lang::AUTO).chain(crate::lang::DATE_FORMATS) {
                                        ui.selectable_value(
                                            &mut self.draft_preferences.date_format,
                                            (*choice).to_owned(),
                                            crate::lang::date_example(choice),
                                        );
                                    }
                                });
                            ui.end_row();
                            ui.label(t("preferences.number_format"));
                            egui::ComboBox::from_id_salt("number-format")
                                .selected_text(crate::lang::number_example(&self.draft_preferences.number_format))
                                .width(220.0)
                                .show_ui(ui, |ui| {
                                    for choice in std::iter::once(&crate::lang::AUTO).chain(crate::lang::NUMBER_FORMATS) {
                                        ui.selectable_value(
                                            &mut self.draft_preferences.number_format,
                                            (*choice).to_owned(),
                                            crate::lang::number_example(choice),
                                        );
                                    }
                                });
                            ui.end_row();
                        });
                    ui.add_space(15.0);
                    ui.separator();
                    ui.add_space(8.0);
                    ui.label(RichText::new(t("preferences.files")).strong());
                    ui.add_space(4.0);
                    ui.checkbox(
                        &mut self.draft_preferences.write_xmp,
                        t("preferences.write_xmp"),
                    );
                    ui.label(
                        RichText::new(
                            t("preferences.write_xmp_hint"),
                        )
                        .small()
                        .color(crate::theme::pal().muted),
                    );
                    ui.add_space(6.0);
                    ui.checkbox(
                        &mut self.draft_preferences.raw_develop,
                        t("preferences.raw_develop"),
                    );
                    ui.label(
                        RichText::new(
                            t("preferences.raw_develop_hint"),
                        )
                        .small()
                        .color(crate::theme::pal().muted),
                    );
                    ui.add_space(10.0);
                    if ui.add(button(t("preferences.shortcuts"))).clicked() {
                        actions.push(Action::EditShortcuts);
                    }
                    ui.add_space(15.0);
                    ui.separator();
                    ui.add_space(8.0);
                    ui.label(RichText::new(t("preferences.windows")).strong());
                    ui.label(
                        RichText::new(t("preferences.windows_hint"))
                            .small()
                            .color(crate::theme::pal().muted),
                    );
                    if ui.add(button(t("preferences.windows_setup"))).clicked() {
                        actions.push(Action::SetupDefaults);
                    }
                    ui.add_space(13.0);
                    ui.separator();
                    ui.add_space(8.0);
                    ui.label(RichText::new(t("settings.transfer")).strong());
                    ui.label(
                        RichText::new(t("settings.transfer_hint"))
                            .small()
                            .color(crate::theme::pal().muted),
                    );
                    ui.horizontal(|ui| {
                        if ui.add(button(t("settings.export"))).clicked() {
                            actions.push(Action::ExportSettings);
                        }
                        if ui.add(button(t("settings.import"))).clicked() {
                            actions.push(Action::ImportSettings);
                            close = true;
                        }
                    });
                    });
                ui.add_space(13.0);
                ui.separator();
                ui.add_space(4.0);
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
                            RichText::new(concat!("Photo viewer ", env!("CARGO_PKG_VERSION")))
                                .small()
                                .color(crate::theme::pal().muted),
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
}

/// Dialog buttons, right-aligned on one row of their own height. A plain
/// right-to-left layout would take all the remaining height and center the
/// buttons in it, leaving the dialog mostly empty.
fn button_row(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), 32.0),
        Layout::right_to_left(Align::Center),
        add,
    );
}

fn button(label: &str) -> Button<'_> {
    Button::new(label).min_size(egui::vec2(82.0, 30.0))
}
fn primary<'a>(ui: &egui::Ui, label: &'a str) -> Button<'a> {
    Button::new(RichText::new(label).color(ui.visuals().selection.stroke.color))
        .fill(ui.visuals().selection.bg_fill)
        .min_size(egui::vec2(108.0, 30.0))
}
