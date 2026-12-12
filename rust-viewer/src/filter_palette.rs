//! The filter search: a search bar in the middle of the window that opens on
//! a shortcut in every view, including the photo view and fullscreen. It
//! shows the filter's rules as tokens, offers fields, values and presets for
//! what is typed, and closes again on Esc.
//!
//! Keys: Up/Down choose, Enter adds, Alt+Enter adds the opposite ("is not").
//! Left/Right walk over the rules, so any one of them can be removed
//! (Backspace/Delete), paused (Space) or edited (Enter) without touching the
//! others. Backspace in the empty box removes the last rule.

use super::filter_bar::{Outcome, rule_chip};
use super::*;
use crate::filters::{Kind, Rule, Suggestion, field_kind, field_label, suggest, suggest_in_field};
use crate::lang::t;
use crate::presets::Entry;

const QUERY_ID: &str = "filter-palette-query";

/// One row the search offers.
enum Item {
    Suggest(Suggestion),
    Preset(Entry),
    /// Switch the filter off or on.
    Toggle,
    Clear,
}

/// A row of the list: the offer on the left, a detail on the right.
fn row(ui: &mut egui::Ui, label: &str, detail: &str, highlighted: bool, accent: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 26.), Sense::click());
    if highlighted {
        ui.painter().rect_filled(rect, 6., pal().accent_tint(34));
    } else if response.hovered() {
        ui.painter().rect_filled(rect, 6., pal().tint(12));
    }
    let detail_galley = ui.painter().layout_no_wrap(detail.to_owned(), FontId::proportional(theme::TINY), pal().muted);
    let mut job = egui::text::LayoutJob::simple_singleline(
        label.to_owned(),
        FontId::proportional(13.),
        if accent { pal().accent } else { pal().text },
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width() - detail_galley.size().x - 34.);
    let label_galley = ui.painter().layout_job(job);
    ui.painter().galley(
        egui::pos2(rect.left() + 10., rect.center().y - label_galley.size().y / 2.),
        label_galley,
        pal().text,
    );
    ui.painter().galley(
        egui::pos2(rect.right() - 10. - detail_galley.size().x, rect.center().y - detail_galley.size().y / 2.),
        detail_galley,
        pal().muted,
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    response
}

impl PhotoApp {
    pub(super) fn open_palette(&mut self) {
        self.close_presets();
        self.fui.editing = None;
        self.fui.palette_open = true;
        self.fui.palette_rect = None;
        self.fui.query.clear();
        self.fui.scope = None;
        self.fui.highlighted = 0;
        self.fui.token = None;
        self.fui.focus_query = true;
        self.ensure_index();
    }
    /// Closing tidies the filter: unfinished rules are dropped.
    pub(super) fn close_palette(&mut self) {
        self.fui.palette_open = false;
        self.fui.palette_rect = None;
        self.fui.query.clear();
        self.fui.scope = None;
        self.fui.token = None;
        self.fui.editing = None;
        self.fui.value_query.clear();
        self.tidy_filter();
    }

    fn palette_items(&self) -> Vec<Item> {
        let query = self.fui.query.trim().to_lowercase();
        if let Some(scope) = &self.fui.scope {
            return suggest_in_field(&self.facets, scope, &query, 9)
                .into_iter()
                .map(Item::Suggest)
                .collect();
        }
        let presets = self.settings.presets.entries();
        let mut items = Vec::new();
        if query.is_empty() {
            items.extend(presets.into_iter().take(6).map(Item::Preset));
            items.extend(suggest(&self.facets, "", 8).into_iter().map(Item::Suggest));
            if self.filter.has_rules() {
                items.push(Item::Toggle);
                items.push(Item::Clear);
            }
            return items;
        }
        // Values and fields first, then presets by name. Searching the file
        // names is the last resort, so a preset's name still finds the preset.
        let mut suggestions = suggest(&self.facets, &query, 7);
        let file_names = suggestions.pop();
        items.extend(suggestions.into_iter().map(Item::Suggest));
        items.extend(
            presets
                .into_iter()
                .filter(|entry| entry.name.to_lowercase().contains(&query))
                .take(3)
                .map(Item::Preset),
        );
        items.extend(file_names.map(Item::Suggest));
        if self.filter.has_rules() {
            if self.toggle_label().to_lowercase().contains(&query) {
                items.push(Item::Toggle);
            }
            if t("filter.clear_all").to_lowercase().contains(&query) {
                items.push(Item::Clear);
            }
        }
        items
    }
    fn toggle_label(&self) -> &'static str {
        if self.filter.enabled { t("filter.turn_off") } else { t("filter.turn_on") }
    }
    fn item_texts(&self, item: &Item) -> (String, String) {
        match item {
            Item::Suggest(Suggestion::Field { field }) => (
                format!("{} …", field_label(field)),
                match field_kind(field) {
                    Kind::Text => t("palette.kind.text"),
                    Kind::Number => t("palette.kind.number"),
                    Kind::Date => t("palette.kind.date"),
                    Kind::Rating => t("palette.kind.rating"),
                    Kind::Choice => t("palette.kind.choice"),
                    Kind::Location => t("palette.kind.location"),
                }
                .to_owned(),
            ),
            Item::Suggest(Suggestion::Rule { rule, count }) => {
                // Within a chosen field, its values need no field name.
                let label = match (&self.fui.scope, rule.op.as_str()) {
                    (Some(_), "is" | "eq" | "on") => rule.parts().value.trim_matches(['“', '”']).to_owned(),
                    _ => rule.describe(),
                };
                (label, count.map(crate::lang::count).unwrap_or_default())
            }
            Item::Preset(entry) => (entry.name.clone(), t("palette.preset").to_owned()),
            Item::Toggle => (
                self.toggle_label().to_owned(),
                self.keymap.label(Command::FilterToggle).unwrap_or_default(),
            ),
            Item::Clear => (t("filter.clear_all").to_owned(), String::new()),
        }
    }

    fn apply_item(&mut self, item: Item, exclude: bool) {
        match item {
            Item::Suggest(Suggestion::Field { field }) => {
                self.fui.query.clear();
                self.fui.highlighted = 0;
                match field_kind(&field) {
                    // Values to pick from, right here.
                    Kind::Text | Kind::Choice => self.fui.scope = Some(field),
                    // Numbers, dates and stars need a comparison: open the rule.
                    kind => {
                        let existing = (field == "rating")
                            .then(|| self.filter.rules.iter().position(|r| r.field == "rating"))
                            .flatten();
                        let index = existing.unwrap_or_else(|| {
                            let rule = match kind {
                                Kind::Date => Rule::new(&field, "between", vec![String::new(), String::new()]),
                                // Photos with a position; the map narrows it to an area.
                                Kind::Location => Rule::new(&field, "set", vec![]),
                                _ => Rule::new(&field, "ge", vec![String::new()]),
                            };
                            self.edit_filter(|filter| filter.rules.push(rule));
                            self.filter.rules.len() - 1
                        });
                        self.fui.token = Some(index);
                        self.start_editing(index);
                    }
                }
            }
            Item::Suggest(Suggestion::Rule { rule, .. }) => {
                let rule = if exclude { rule.negated().unwrap_or(rule) } else { rule };
                self.add_rule(rule);
                self.fui.query.clear();
                self.fui.scope = None;
                self.fui.highlighted = 0;
                self.fui.focus_query = true;
            }
            Item::Preset(entry) => {
                self.apply_preset(&entry.key);
                self.close_palette();
            }
            Item::Toggle => {
                self.toggle_filter();
                self.close_palette();
            }
            Item::Clear => {
                self.clear_filter();
                self.close_palette();
            }
        }
    }

    /// The keys of the search, taken before its text box sees them.
    /// Returns the row to apply and whether to add its opposite.
    fn palette_keys(&mut self, ctx: &Context, rows: usize) -> Option<(usize, bool)> {
        use egui::{Key, Modifiers};
        let pressed = |key: Key| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        // Held-down Backspace clears the text; it must not go on to remove rules.
        let fresh_press = |key: Key| {
            ctx.input(|i| {
                i.events.iter().any(|event| {
                    matches!(event, egui::Event::Key { key: k, pressed: true, repeat: false, .. } if *k == key)
                })
            })
        };
        let rules = self.filter.rules.len();
        if pressed(Key::Escape) {
            if self.fui.token.is_some() {
                self.fui.token = None;
            } else if self.fui.scope.is_some() {
                self.fui.scope = None;
                self.fui.query.clear();
            } else {
                self.close_palette();
            }
            return None;
        }
        if let Some(token) = self.fui.token.filter(|token| *token < rules) {
            if pressed(Key::ArrowLeft) {
                self.fui.token = Some(token.saturating_sub(1));
            } else if pressed(Key::ArrowRight) {
                self.fui.token = (token + 1 < rules).then_some(token + 1);
            } else if pressed(Key::ArrowUp) || pressed(Key::ArrowDown) {
                self.fui.token = None;
            } else if pressed(Key::Backspace) || pressed(Key::Delete) {
                self.remove_rule(token);
                let left = self.filter.rules.len();
                self.fui.token = (left > 0).then(|| token.min(left - 1));
            } else if pressed(Key::Space) {
                ctx.input_mut(|i| i.events.retain(|event| !matches!(event, egui::Event::Text(text) if text == " ")));
                self.edit_filter(|filter| filter.rules[token].paused = !filter.rules[token].paused);
            } else if pressed(Key::Enter) {
                self.start_editing(token);
            }
            return None;
        }
        self.fui.token = None;
        if pressed(Key::ArrowDown) {
            self.fui.highlighted = (self.fui.highlighted + 1).min(rows.saturating_sub(1));
        } else if pressed(Key::ArrowUp) {
            self.fui.highlighted = self.fui.highlighted.saturating_sub(1);
        } else if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::Enter)) {
            return Some((self.fui.highlighted, true));
        } else if pressed(Key::Enter) {
            return Some((self.fui.highlighted, false));
        }
        // Left of the text are the rules: the cursor walks into them.
        let at_start = self.fui.query.is_empty()
            || egui::TextEdit::load_state(ctx, Id::unique(QUERY_ID))
                .and_then(|state| state.cursor.char_range())
                .is_some_and(|range| range.primary.index.0 == 0 && range.secondary.index.0 == 0);
        if at_start && rules > 0 && self.fui.scope.is_none() && pressed(Key::ArrowLeft) {
            self.fui.token = Some(rules - 1);
        } else if self.fui.query.is_empty() && fresh_press(Key::Backspace) && pressed(Key::Backspace) {
            if self.fui.scope.is_some() {
                self.fui.scope = None;
            } else if rules > 0 {
                self.remove_rule(rules - 1);
            }
        }
        None
    }

    pub(super) fn palette(&mut self, ctx: &Context) {
        if !self.fui.palette_open {
            return;
        }
        self.refresh_facets();
        // A dropdown open as this frame starts owns this frame's click and keys.
        let dropdown_open = egui::Popup::is_any_open(ctx);
        let first_frame = self.fui.palette_rect.is_none();
        let items = self.palette_items();
        self.fui.highlighted = self.fui.highlighted.min(items.len().saturating_sub(1));
        let mut apply = None;
        if !dropdown_open {
            if self.fui.editing.is_none() {
                apply = self.palette_keys(ctx, items.len());
            } else if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                self.fui.editing = None;
                self.fui.focus_query = true;
            }
        }
        if !self.fui.palette_open {
            return;
        }
        let screen = ctx.content_rect();
        let width = (screen.width() - 48.).min(580.);
        let area = egui::Area::new(Id::unique("filter-palette"))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::CENTER_TOP)
            .fixed_pos(egui::pos2(screen.center().x, screen.top() + (screen.height() * 0.13).max(56.)))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .corner_radius(10)
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width(width);
                        ui.spacing_mut().item_spacing = egui::vec2(6., 5.);
                        self.palette_contents(ui, &items, &mut apply);
                    });
            });
        let panel = area.response.rect;
        // A click can change the list as it lands; it is still inside if it
        // was inside the search as it was last frame.
        let before = self.fui.palette_rect.replace(panel);
        let clicked_outside = !first_frame
            && ctx.input(|i| i.pointer.any_click())
            && ctx
                .input(|i| i.pointer.interact_pos())
                .is_some_and(|p| !panel.contains(p) && !before.is_some_and(|r| r.contains(p)));
        if let Some((index, exclude)) = apply {
            if let Some(item) = items.into_iter().nth(index) {
                self.apply_item(item, exclude);
            }
        } else if clicked_outside && !dropdown_open {
            self.close_palette();
        }
    }

    fn palette_contents(&mut self, ui: &mut egui::Ui, items: &[Item], apply: &mut Option<(usize, bool)>) {
        // The filter's rules, in order. The selected one has the keys.
        if !self.filter.rules.is_empty() {
            let chips: Vec<_> = self
                .filter
                .rules
                .iter()
                .map(|rule| (rule.parts(), rule.paused))
                .collect();
            let off = !self.filter.enabled;
            let mut select = None;
            let mut remove = None;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(4., 4.);
                for (index, (parts, paused)) in chips.iter().enumerate() {
                    let chip = rule_chip(ui, &format!("palette-rule-{index}"), parts, self.fui.token == Some(index), *paused || off);
                    if chip.body.clicked() || chip.op.clicked() {
                        select = Some(index);
                    }
                    if chip.close.clicked() {
                        remove = Some(index);
                    }
                }
            });
            if let Some(index) = remove {
                self.fui.editing = None;
                self.remove_rule(index);
                self.fui.token = None;
                self.fui.focus_query = true;
            } else if let Some(index) = select {
                if self.fui.editing == Some(index) {
                    self.fui.editing = None;
                    self.fui.focus_query = true;
                } else {
                    self.fui.token = Some(index);
                    self.start_editing(index);
                }
            }
        }
        let scope = self.fui.scope.clone();
        let count = self.count_text();
        let response = ui
            .horizontal(|ui| {
                if let Some(field) = &scope {
                    let (body, close) = chip_with_close(ui, "palette-scope", &field_label(field), 26., 170., true);
                    if body.on_hover_text(t("palette.scope_leave")).clicked() || close.clicked() {
                        self.fui.scope = None;
                        self.fui.focus_query = true;
                    }
                }
                let count_galley = ui.painter().layout_no_wrap(count.clone(), FontId::proportional(theme::TINY), pal().muted);
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.fui.query)
                        .id(Id::unique(QUERY_ID))
                        .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(6, 6)))
                        .font(FontId::proportional(15.))
                        .hint_text(if scope.is_some() { t("palette.hint_scope") } else { t("palette.hint") })
                        .desired_width(ui.available_width() - count_galley.size().x - 16.),
                );
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(count).size(theme::SMALL).color(pal().muted));
                });
                response
            })
            .inner;
        if response.changed() {
            self.fui.token = None;
            self.fui.highlighted = 0;
        }
        // The box keeps the keyboard unless a rule's editor has it.
        let wants_focus = std::mem::take(&mut self.fui.focus_query)
            || (self.fui.editing.is_none() && ui.memory(|m| m.focused()).is_none());
        if wants_focus && self.fui.editing.is_none() {
            response.request_focus();
        }
        ui.separator();
        if let Some(index) = self.fui.editing {
            match self.rule_editor(ui, index) {
                Outcome::Open => {}
                Outcome::Done => {
                    self.fui.editing = None;
                    self.fui.focus_query = true;
                }
                Outcome::Removed => {
                    self.fui.editing = None;
                    self.remove_rule(index);
                    self.fui.token = None;
                    self.fui.focus_query = true;
                }
            }
            return;
        }
        if items.is_empty() {
            ui.label(RichText::new(t("palette.nothing")).size(theme::SMALL).color(pal().muted));
            return;
        }
        let moved = ui.input(|i| i.pointer.delta() != Vec2::ZERO);
        let alt = ui.input(|i| i.modifiers.alt);
        ui.spacing_mut().item_spacing.y = 1.;
        for (index, item) in items.iter().enumerate() {
            let (label, detail) = self.item_texts(item);
            let highlighted = self.fui.token.is_none() && index == self.fui.highlighted;
            let response = row(ui, &label, &detail, highlighted, matches!(item, Item::Preset(_)));
            if response.hovered() && moved {
                self.fui.highlighted = index;
            }
            if response.clicked() {
                *apply = Some((index, alt));
            }
        }
    }
}
