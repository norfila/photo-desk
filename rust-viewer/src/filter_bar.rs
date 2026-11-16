//! The filter bar under the folder view's toolbar, and the editor that opens
//! at a rule's chip. The bar shows the whole filter at a glance: an on/off
//! switch, stars and flags as one-click controls, every other rule as a chip
//! (field, comparison, value), the match count, and the presets. It never
//! takes the keyboard, so rating and navigation shortcuts keep working.

use super::*;
use crate::filters::{
    FLAGS, Facets, Kind, Parts, Photo, Rule, add_value_rule, field_label, flag_label,
    op_label, operand_count, operators, suggest_values, takes_list, value_label,
};
use crate::lang::{self, t, tf, tn};
use crate::presets::{Entry, ImportPlan};

pub(super) const TEXT: Color32 = Color32::from_rgb(220, 224, 231);
const DIM: Color32 = Color32::from_rgb(112, 120, 133);
const EDITOR_WIDTH: f32 = 348.;

/// Everything the filter's interface remembers between frames.
#[derive(Default)]
pub(super) struct FilterUi {
    /// The rule whose editor is open (at its chip, or inside the search).
    pub editing: Option<usize>,
    pub editor_rect: Option<Rect>,
    /// Where each rule's chip was drawn this frame.
    pub chip_rects: Vec<(usize, Rect)>,
    /// Text typed to find a value for an "is" rule.
    pub value_query: String,
    /// The comparison the stars use when no rating rule exists yet.
    pub rating_op: String,
    /// Width of the bar's right-hand group last frame.
    pub right_width: f32,

    pub palette_open: bool,
    pub query: String,
    /// A field chosen in the search whose values are being picked.
    pub scope: Option<String>,
    pub highlighted: usize,
    /// The rule selected with the arrow keys in the search.
    pub token: Option<usize>,
    pub palette_rect: Option<Rect>,
    pub focus_query: bool,

    pub presets_open: bool,
    pub presets_rect: Option<Rect>,
    pub presets_button: Option<Rect>,
    /// The preset the filter was taken from.
    pub active_preset: Option<String>,
    /// "Save as preset": the name being typed.
    pub naming: Option<String>,
    /// Renaming a preset: its key and the name being typed.
    pub renaming: Option<(String, String)>,
    pub focus_name: bool,
    /// Presets read from a file whose names are already taken.
    pub import: Option<ImportPlan>,

    /// A photo that stopped matching when it was rated or flagged. It stays
    /// in view until the selection moves on.
    pub held: Option<PathBuf>,
    /// With no match: (rule, photos shown without that rule).
    pub hints: Vec<(usize, usize)>,
    /// Where the open rule editor's "done" icon is, for verification
    /// screenshots that show a pointer resting on it.
    pub done_icon: Option<Rect>,

    /// Where the painted controls are, for the tests' pointer.
    #[cfg(test)]
    pub star_centers: Vec<Pos2>,
    #[cfg(test)]
    pub flag_centers: Vec<Pos2>,
    #[cfg(test)]
    pub slider_rect: Option<Rect>,
}

/// A square, icon-only toggle: hover and selected backgrounds like the toolbar.
fn icon_toggle(ui: &mut egui::Ui, selected: bool, tint: Color32, paint: impl FnOnce(&egui::Painter, Pos2, Color32)) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(30., 28.), Sense::click());
    if selected || response.hovered() {
        ui.painter().rect_filled(
            rect.shrink(1.),
            6.,
            if selected { tint.gamma_multiply(0.16) } else { Color32::from_white_alpha(14) },
        );
    }
    let color = if selected {
        tint
    } else if response.hovered() {
        Color32::from_rgb(170, 177, 188)
    } else {
        DIM
    };
    paint(ui.painter(), rect.center(), color);
    response
}

pub(super) struct ChipResponse {
    pub rect: Rect,
    /// Field and value: opens the rule's editor.
    pub body: egui::Response,
    /// The comparison: opens the list of comparisons.
    pub op: egui::Response,
    pub close: egui::Response,
}

/// A rule as a chip: field, comparison, value, and a × inside the bubble.
pub(super) fn rule_chip(ui: &mut egui::Ui, key: &str, parts: &Parts, selected: bool, dim: bool) -> ChipResponse {
    let layout = |ui: &egui::Ui, text: &str, color: Color32, width: f32| {
        let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), FontId::proportional(12.), color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(width);
        ui.painter().layout_job(job)
    };
    let (field_color, op_color, value_color) = if dim {
        (DIM, DIM, DIM)
    } else if selected {
        (ACCENT, ACCENT, ACCENT)
    } else {
        (Color32::from_rgb(170, 177, 188), ACCENT, TEXT)
    };
    let field = layout(ui, &parts.field, field_color, 170.);
    let op = layout(ui, &parts.op, op_color, 120.);
    let value = layout(ui, &parts.value, value_color, 230.);
    let gap = 5.;
    let close_width = 22.;
    let value_width = if parts.value.is_empty() { 0. } else { gap + value.size().x };
    let size = egui::vec2(11. + field.size().x + gap + op.size().x + value_width + 4. + close_width, 26.);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let op_left = rect.left() + 11. + field.size().x + gap / 2.;
    let op_right = op_left + op.size().x + gap;
    let close_rect = Rect::from_min_max(egui::pos2(rect.right() - close_width - 2., rect.top()), rect.right_bottom());
    let op_rect = Rect::from_min_max(egui::pos2(op_left, rect.top()), egui::pos2(op_right, rect.bottom()));
    let body_rect = Rect::from_min_max(rect.min, egui::pos2(close_rect.left(), rect.bottom()));
    let body = ui.interact(body_rect, ui.make_persistent_id((key, "body")), Sense::click());
    let op_response = ui.interact(op_rect, ui.make_persistent_id((key, "op")), Sense::click());
    let close = ui.interact(close_rect, ui.make_persistent_id((key, "close")), Sense::click());
    let hovered = body.hovered() || op_response.hovered();
    let fill = if selected {
        Color32::from_rgba_unmultiplied(213, 160, 121, if hovered { 60 } else { 40 })
    } else if hovered {
        Color32::from_white_alpha(26)
    } else {
        Color32::from_white_alpha(14)
    };
    let painter = ui.painter();
    painter.rect_filled(rect, 13., fill);
    if op_response.hovered() {
        painter.rect_filled(op_rect.shrink2(egui::vec2(0., 4.)), 4., Color32::from_white_alpha(26));
    }
    let mut x = rect.left() + 11.;
    let baseline = |height: f32| rect.center().y - height / 2.;
    painter.galley(egui::pos2(x, baseline(field.size().y)), field.clone(), field_color);
    x += field.size().x + gap;
    painter.galley(egui::pos2(x, baseline(op.size().y)), op.clone(), op_color);
    x += op.size().x + gap;
    if !parts.value.is_empty() {
        painter.galley(egui::pos2(x, baseline(value.size().y)), value.clone(), value_color);
        x += value.size().x;
    } else {
        x -= gap;
    }
    if dim {
        // A paused rule is struck through.
        painter.line_segment(
            [egui::pos2(rect.left() + 10., rect.center().y), egui::pos2(x + 1., rect.center().y)],
            Stroke::new(1.0_f32, DIM),
        );
    }
    let mark = egui::pos2(close_rect.center().x - 2., close_rect.center().y);
    if close.hovered() {
        painter.circle_filled(mark, 8., Color32::from_white_alpha(28));
    }
    let stroke = Stroke::new(1.3_f32, if dim { DIM } else { value_color });
    for (a, b) in [((-3., -3.), (3., 3.)), ((-3., 3.), (3., -3.))] {
        painter.line_segment([mark + egui::vec2(a.0, a.1), mark + egui::vec2(b.0, b.1)], stroke);
    }
    ChipResponse {
        rect,
        body,
        op: op_response,
        close: close.on_hover_text(t("filter.remove")),
    }
}

/// The on/off switch at the start of the bar.
fn switch(ui: &mut egui::Ui, on: bool, enabled: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(36., 28.), if enabled { Sense::click() } else { Sense::hover() });
    let track = Rect::from_center_size(rect.center(), egui::vec2(28., 15.));
    let (fill, knob) = if !enabled {
        (Color32::from_white_alpha(10), Color32::from_rgb(80, 85, 94))
    } else if on {
        (Color32::from_rgba_unmultiplied(213, 160, 121, 90), ACCENT)
    } else {
        (Color32::from_white_alpha(if response.hovered() { 34 } else { 22 }), Color32::from_rgb(170, 177, 188))
    };
    ui.painter().rect_filled(track, 7.5, fill);
    let x = if on && enabled { track.right() - 7.5 } else { track.left() + 7.5 };
    ui.painter().circle_filled(egui::pos2(x, track.center().y), 5.5, knob);
    response
}

/// A menu row as wide as the menu.
fn menu_row(ui: &mut egui::Ui, label: impl Into<egui::WidgetText>, selected: bool) -> egui::Response {
    ui.add(egui::Button::new(label).selected(selected).min_size(egui::vec2(ui.available_width(), 0.)))
}

impl PhotoApp {
    pub(super) fn photo<'a>(&'a self, path: &'a Path) -> Photo<'a> {
        Photo {
            path,
            rating: self.reviews.rating(path),
            flag: self.reviews.flag(path),
            metadata: self.metadata.get(path),
        }
    }
    /// Change the filter and apply it exactly as it now is.
    pub(super) fn edit_filter(&mut self, edit: impl FnOnce(&mut PhotoFilter)) {
        let mut filter = self.filter.clone();
        edit(&mut filter);
        self.set_filter_live(filter);
    }
    /// Lightroom's Ctrl+L: off shows every photo and keeps the rules.
    pub(super) fn toggle_filter(&mut self) {
        if self.filter.has_rules() {
            self.edit_filter(|filter| filter.enabled = !filter.enabled);
        }
    }
    pub(super) fn clear_filter(&mut self) {
        self.fui.editing = None;
        self.fui.token = None;
        self.fui.active_preset = None;
        self.set_filter(PhotoFilter::default());
    }
    pub(super) fn remove_rule(&mut self, index: usize) {
        if index >= self.filter.rules.len() {
            return;
        }
        let shift = |selected: &mut Option<usize>| {
            *selected = match *selected {
                Some(i) if i == index => None,
                Some(i) if i > index => Some(i - 1),
                other => other,
            };
        };
        shift(&mut self.fui.editing);
        shift(&mut self.fui.token);
        self.edit_filter(|filter| {
            filter.rules.remove(index);
        });
    }
    /// Add a rule and switch the filter on. A value for a field that already
    /// has an "is" rule joins it; a rating rule replaces the one there is.
    /// Returns the rule's place in the filter.
    pub(super) fn add_rule(&mut self, rule: Rule) -> usize {
        let mut filter = self.filter.clone();
        filter.enabled = true;
        let index = if rule.field == "rating" {
            match filter.rules.iter().position(|r| r.field == "rating") {
                Some(index) => {
                    filter.rules[index] = rule;
                    index
                }
                None => {
                    filter.rules.push(rule);
                    filter.rules.len() - 1
                }
            }
        } else if takes_list(&rule.op) && rule.values.len() == 1 {
            add_value_rule(&mut filter, &rule.field, &rule.values[0], &rule.op);
            filter
                .find(&rule.field, &[rule.op.as_str()])
                .unwrap_or(filter.rules.len().saturating_sub(1))
        } else {
            filter.rules.push(rule);
            filter.rules.len() - 1
        };
        self.set_filter_live(filter);
        index
    }
    /// Drop unfinished rules once nothing is being edited.
    pub(super) fn tidy_filter(&mut self) {
        let tidy = self.filter.normalized();
        if tidy != self.filter {
            self.set_filter(tidy);
        }
    }
    pub(super) fn start_editing(&mut self, index: usize) {
        self.fui.editing = Some(index);
        self.fui.value_query.clear();
        self.ensure_index();
    }
    pub(super) fn finish_editing(&mut self) {
        self.fui.editing = None;
        self.fui.editor_rect = None;
        self.fui.value_query.clear();
        if !self.fui.palette_open {
            self.fui.token = None;
            self.tidy_filter();
        }
    }
    /// From Photo information: filter by (or exclude) a value of this photo.
    /// The view stays as it is; a note says what the filter now shows.
    pub(super) fn filter_by_metadata(&mut self, field: &str, value: &str, op: &str) {
        let mut filter = self.filter.clone();
        filter.enabled = true;
        add_value_rule(&mut filter, field, value, op);
        self.set_filter(filter);
        self.notice(format!("{} · {}", self.filter.summary(), self.count_text()));
    }
    /// "37 of 412", or "412 photos" while nothing is filtered out.
    pub(super) fn count_text(&self) -> String {
        if self.filter.active() {
            tf(
                "filter.count",
                &[("shown", &lang::count(self.visible.len())), ("total", &lang::count(self.paths.len()))],
            )
        } else {
            tn("filter.photos", self.paths.len())
        }
    }
    /// Suggestions follow metadata indexing without rebuilding every frame.
    pub(super) fn refresh_facets(&mut self) {
        let indexing = self.meta_done < self.meta_total;
        if self.facets_dirty && (!indexing || self.facets_built.elapsed() > Duration::from_millis(600)) {
            let facets = Facets::build(self.paths.iter().map(|path| self.photo(path)));
            self.facets = facets;
            self.facets_dirty = false;
            self.facets_built = Instant::now();
        }
    }
    /// With no match, how many photos each rule alone is holding back.
    pub(super) fn refresh_hints(&mut self) {
        self.fui.hints.clear();
        if !self.visible.is_empty() || !self.filter.active() || self.meta_done < self.meta_total {
            return;
        }
        let today = crate::filters::today();
        for index in 0..self.filter.rules.len() {
            if !self.filter.rules[index].applies() {
                continue;
            }
            let mut without = self.filter.clone();
            without.rules[index].paused = true;
            let count = self.paths.iter().filter(|path| without.matches(&self.photo(path), &today)).count();
            if count > 0 {
                self.fui.hints.push((index, count));
            }
        }
    }

    // -----------------------------------------------------------------------
    // The bar

    pub(super) fn filter_bar(&mut self, ctx: &Context) {
        self.fui.chip_rects.clear();
        egui::TopBottomPanel::top("filter-bar")
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgb(27, 29, 33))
                    .inner_margin(egui::Margin::symmetric(10, 6)),
            )
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(4., 4.);
                ui.horizontal_top(|ui| {
                    let right = self.fui.right_width.clamp(120., 420.);
                    let left = (ui.available_width() - right - 12.).max(240.);
                    ui.allocate_ui_with_layout(
                        egui::vec2(left, 28.),
                        egui::Layout::left_to_right(Align::Center).with_main_wrap(true),
                        |ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(4., 4.);
                            self.bar_switch(ui);
                            self.bar_rating(ui);
                            island_separator(ui);
                            self.bar_flags(ui);
                            island_separator(ui);
                            self.bar_chips(ui);
                            let add = bar_chip(ui, "filter-add", Some(IslandIcon::Plus), t("filter.add"), false, self.fui.palette_open, 120.)
                                .on_hover_text(self.hint(t("filter.add_hint"), Command::Filters));
                            if add.clicked() {
                                self.open_palette();
                            }
                            // Next to Add, so building and recalling a filter
                            // stay within one reach of the pointer.
                            self.bar_presets(ui);
                        },
                    );
                    let used = ui
                        .with_layout(egui::Layout::right_to_left(Align::Min), |ui| {
                            let before = ui.available_width();
                            self.bar_right(ui);
                            before - ui.available_width()
                        })
                        .inner;
                    if (used - self.fui.right_width).abs() > 0.5 {
                        self.fui.right_width = used;
                        ui.ctx().request_repaint();
                    }
                });
            });
    }

    fn bar_switch(&mut self, ui: &mut egui::Ui) {
        let has_rules = self.filter.has_rules();
        let label = if !has_rules {
            t("filter.switch.none")
        } else if self.filter.enabled {
            t("filter.switch.on")
        } else {
            t("filter.switch.off")
        };
        let response = switch(ui, self.filter.enabled, has_rules).on_hover_text(self.hint(label, Command::FilterToggle));
        response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, has_rules, self.filter.enabled, label));
        if response.clicked() {
            self.toggle_filter();
        }
    }

    /// The comparison and the stars. They show and change the rating rule.
    fn bar_rating(&mut self, ui: &mut egui::Ui) {
        let index = self.filter.rules.iter().position(|r| r.field == "rating");
        let rule = index.map(|i| self.filter.rules[i].clone());
        let default_op = if self.fui.rating_op.is_empty() { "ge".to_owned() } else { self.fui.rating_op.clone() };
        let stars = rule
            .as_ref()
            .and_then(|r| r.values.first())
            .and_then(|v| v.trim().parse::<u8>().ok());
        let unrated = rule.as_ref().is_some_and(|r| r.op == "eq") && stars == Some(0);
        let op = match &rule {
            Some(rule) if !unrated => rule.op.clone(),
            _ => default_op,
        };
        let lit = self.filter.enabled && rule.as_ref().is_some_and(Rule::applies);
        let label = if unrated { t("rating.unrated") } else { op_label(&op) };
        let response = bar_chip(ui, "filter-rating-op", None, label, true, lit, 96.).on_hover_text(t("rating.compare"));
        let id = Id::new("filter-rating-menu");
        if response.clicked() {
            ui.memory_mut(|m| m.toggle_popup(id));
        }
        let mut chosen: Option<&str> = None;
        let mut choose_unrated = false;
        egui::popup_below_widget(ui, id, &response, egui::PopupCloseBehavior::CloseOnClick, |ui| {
            popup_style(ui);
            ui.set_min_width(170.);
            for choice in operators("rating") {
                let words = t(&format!("rating.op.{choice}"));
                if menu_row(ui, format!("{}   {words}", op_label(choice)), !unrated && op == *choice).clicked() {
                    chosen = Some(choice);
                }
            }
            ui.separator();
            if menu_row(ui, t("rating.unrated"), unrated).clicked() {
                choose_unrated = true;
            }
        });
        let mut hovered = None;
        let mut clicked = None;
        let mut centers = Vec::new();
        // The spacing is changed in place: a nested scope would get the rest
        // of the wrapping row and push everything after it off the row's line.
        let spacing = std::mem::replace(&mut ui.spacing_mut().item_spacing.x, 0.);
        for star in 1..=5u8 {
            let (rect, response) = ui.allocate_exact_size(egui::vec2(20., 28.), Sense::click());
            let response = response.on_hover_text(tn("rating.stars", star as usize));
            if response.hovered() {
                hovered = Some(star);
            }
            if response.clicked() {
                clicked = Some(star);
            }
            centers.push(rect.center());
        }
        ui.spacing_mut().item_spacing.x = spacing;
        let shown = if unrated { None } else { stars.filter(|_| rule.is_some()) };
        #[cfg(test)]
        {
            self.fui.star_centers = centers.clone();
        }
        for (i, center) in centers.into_iter().enumerate() {
            let star = i as u8 + 1;
            let color = match hovered {
                Some(hover) if star <= hover => ACCENT.gamma_multiply(0.75),
                _ if shown.is_some_and(|s| star <= s) => {
                    if lit { ACCENT } else { ACCENT.gamma_multiply(0.4) }
                }
                _ => Color32::from_rgb(70, 76, 87),
            };
            paint_star(ui.painter(), center, 7.5, color);
        }
        let set = |app: &mut Self, new: Option<Rule>| match (index, new) {
            (Some(index), None) => app.remove_rule(index),
            (_, Some(rule)) => {
                app.add_rule(rule);
            }
            _ => {}
        };
        if let Some(choice) = chosen {
            self.fui.rating_op = choice.to_owned();
            if rule.is_some() {
                let value = shown.unwrap_or(3).to_string();
                set(self, Some(Rule::new("rating", choice, vec![value])));
            }
        } else if choose_unrated {
            set(self, (!unrated).then(|| Rule::new("rating", "eq", vec!["0".into()])));
        } else if let Some(star) = clicked {
            // Clicking the star that is set removes the rule.
            let same = shown == Some(star) && lit;
            set(self, (!same).then(|| Rule::new("rating", &op, vec![star.to_string()])));
        }
    }

    /// Picked, unflagged, rejected: they show and change the "flag is" rule.
    fn bar_flags(&mut self, ui: &mut egui::Ui) {
        let index = self.filter.find("flag", &["is"]);
        let lit = self.filter.enabled && index.is_some_and(|i| self.filter.rules[i].applies());
        let mut toggled = None;
        #[cfg(test)]
        self.fui.flag_centers.clear();
        let spacing = std::mem::replace(&mut ui.spacing_mut().item_spacing.x, 1.);
        for flag in FLAGS {
            let tint = match *flag {
                "pick" => PICK_COLOR,
                "reject" => REJECT_COLOR,
                _ => TEXT,
            };
            let chosen = index.is_some_and(|i| self.filter.rules[i].values.iter().any(|v| v == flag));
            let tint = if lit { tint } else { tint.gamma_multiply(0.45) };
            let response = icon_toggle(ui, chosen, tint, |painter, center, color| {
                paint_flag(painter, center, flag, 14., color)
            })
            .on_hover_text(flag_label(flag));
            #[cfg(test)]
            self.fui.flag_centers.push(response.rect.center());
            response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, chosen, flag_label(flag)));
            if response.clicked() {
                toggled = Some((*flag, chosen));
            }
        }
        ui.spacing_mut().item_spacing.x = spacing;
        let Some((flag, chosen)) = toggled else {
            return;
        };
        match index {
            Some(index) if chosen && lit => {
                if self.filter.rules[index].values.len() <= 1 {
                    self.remove_rule(index);
                } else {
                    self.edit_filter(|filter| filter.rules[index].values.retain(|v| v != flag));
                }
            }
            _ => {
                self.add_rule(Rule::new("flag", "is", vec![flag.into()]));
            }
        }
    }

    /// Every rule that the stars and flags do not already show.
    fn bar_chips(&mut self, ui: &mut egui::Ui) {
        let rating = self.filter.rules.iter().position(|r| r.field == "rating");
        let flags = self.filter.find("flag", &["is"]);
        let chips: Vec<(usize, Parts, bool, String)> = self
            .filter
            .rules
            .iter()
            .enumerate()
            .filter(|(index, _)| Some(*index) != rating && Some(*index) != flags)
            .map(|(index, rule)| (index, rule.parts(), rule.paused, rule.describe()))
            .collect();
        let off = !self.filter.enabled;
        for (index, parts, paused, description) in chips {
            let editing = self.fui.editing == Some(index) && !self.fui.palette_open;
            let chip = rule_chip(ui, &format!("filter-rule-{index}"), &parts, editing, paused || off);
            self.fui.chip_rects.push((index, chip.rect));
            let body = chip.body.on_hover_text(if paused {
                tf("rule.paused", &[("rule", &description)])
            } else {
                description
            });
            if body.clicked() {
                if editing {
                    self.finish_editing();
                } else {
                    self.start_editing(index);
                }
            }
            let menu = Id::new(("filter-rule-op-menu", index));
            if chip.op.clicked() {
                ui.memory_mut(|m| m.toggle_popup(menu));
            }
            let mut chosen = None;
            egui::popup_below_widget(ui, menu, &chip.op, egui::PopupCloseBehavior::CloseOnClick, |ui| {
                popup_style(ui);
                ui.set_min_width(150.);
                let (field, current) = (&self.filter.rules[index].field, &self.filter.rules[index].op);
                for op in operators(field) {
                    if menu_row(ui, op_label(op), current == op).clicked() {
                        chosen = Some(*op);
                    }
                }
            });
            if let Some(op) = chosen {
                self.set_rule_op(index, op);
            }
            let mut action = None;
            for response in [&body, &chip.op] {
                response.context_menu(|ui| {
                    if ui.button(if paused { t("rule.resume") } else { t("rule.pause") }).clicked() {
                        action = Some(false);
                        ui.close_menu();
                    }
                    if ui.button(t("filter.remove")).clicked() {
                        action = Some(true);
                        ui.close_menu();
                    }
                });
            }
            if chip.close.clicked() || action == Some(true) {
                self.remove_rule(index);
                return;
            }
            if action == Some(false) {
                self.edit_filter(|filter| filter.rules[index].paused = !paused);
            }
        }
    }

    /// Change a rule's comparison, keeping the values that still make sense.
    /// A rule left without a value opens for editing.
    pub(super) fn set_rule_op(&mut self, index: usize, op: &str) {
        let Some(mut rule) = self.filter.rules.get(index).cloned() else {
            return;
        };
        if rule.op == op {
            return;
        }
        let days = |text: &str| text.trim().parse::<u32>().is_ok();
        let was_days = rule.op == "last_days";
        rule.op = op.to_owned();
        match operand_count(op) {
            0 => rule.values.clear(),
            2 => {
                if was_days {
                    rule.values.clear();
                }
                rule.values.resize(2, String::new());
            }
            _ if op == "last_days" => {
                if !rule.values.first().is_some_and(|v| days(v)) {
                    rule.values = vec!["30".into()];
                }
                rule.values.truncate(1);
            }
            _ => {
                if was_days {
                    rule.values.clear();
                }
                rule.values.retain(|v| !v.trim().is_empty());
                if !takes_list(op) {
                    rule.values.truncate(1);
                }
            }
        }
        let complete = rule.is_complete();
        self.edit_filter(|filter| filter.rules[index] = rule);
        if !complete && self.fui.editing != Some(index) {
            self.start_editing(index);
        }
    }

    fn bar_presets(&mut self, ui: &mut egui::Ui) {
        let current = self.current_preset();
        let label = match &current {
            Some((entry, modified)) => {
                if *modified {
                    format!("{} •", entry.name)
                } else {
                    entry.name.clone()
                }
            }
            None => t("preset.title").to_owned(),
        };
        let response = bar_chip(ui, "filter-presets", None, &label, true, self.fui.presets_open, 150.)
            .on_hover_text(match &current {
                Some((entry, true)) => tf("preset.modified_hint", &[("name", &entry.name)]),
                _ => t("preset.hint").to_owned(),
            });
        self.fui.presets_button = Some(response.rect);
        if response.clicked() {
            if self.fui.presets_open {
                self.close_presets();
            } else {
                self.fui.presets_open = true;
            }
        }
    }

    fn bar_right(&mut self, ui: &mut egui::Ui) {
        if !self.filter.rules.is_empty()
            && island_text(ui, "filter-clear", t("filter.clear"), 48., false)
                .on_hover_text(t("filter.clear_hint"))
                .clicked()
        {
            self.clear_filter();
        }
        // No count here: the toolbar's "12 / 37" already says how many
        // photos the filter shows, and its tooltip says of how many.
    }

    // -----------------------------------------------------------------------
    // The editor at a chip

    /// The editor for the rule being changed, below its chip. A click
    /// elsewhere or Esc closes it.
    pub(super) fn rule_editor_popup(&mut self, ctx: &Context) {
        let Some(index) = self.fui.editing.filter(|_| !self.fui.palette_open) else {
            self.fui.editor_rect = None;
            return;
        };
        if index >= self.filter.rules.len() {
            self.finish_editing();
            return;
        }
        // A dropdown open as this frame starts owns this frame's click and Esc.
        let dropdown_open = ctx.memory(|m| m.any_popup_open());
        let chip = self.fui.chip_rects.iter().find(|(i, _)| *i == index).map(|(_, rect)| *rect);
        let anchor = chip.map_or(egui::pos2(12., 92.), |rect| egui::pos2(rect.left(), rect.bottom() + 6.));
        let mut outcome = Outcome::Open;
        let area = egui::Area::new(Id::new("rule-editor"))
            .order(egui::Order::Foreground)
            .fixed_pos(anchor)
            .constrain(true)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(EDITOR_WIDTH);
                    ui.spacing_mut().item_spacing = egui::vec2(6., 6.);
                    outcome = self.rule_editor(ui, index);
                });
            });
        let panel = area.response.rect;
        // A click can change the editor's size as it lands; it is still
        // inside if it was inside the editor as it was last frame.
        let before = self.fui.editor_rect.replace(panel);
        let clicked_outside = ctx.input(|i| i.pointer.any_click())
            && ctx.input(|i| i.pointer.interact_pos()).is_some_and(|p| {
                !panel.contains(p) && !before.is_some_and(|r| r.contains(p)) && !chip.is_some_and(|r| r.contains(p))
            });
        let escape = !dropdown_open && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        match outcome {
            Outcome::Removed => {
                self.fui.editing = None;
                self.remove_rule(index);
                self.finish_editing();
            }
            Outcome::Done => self.finish_editing(),
            Outcome::Open if !dropdown_open && (clicked_outside || escape) && self.fui.editing == Some(index) => {
                self.finish_editing()
            }
            Outcome::Open => {}
        }
    }

    /// One rule's editor: its comparison, its values, and what the folder
    /// offers for them. Changes apply as they are made.
    pub(super) fn rule_editor(&mut self, ui: &mut egui::Ui, index: usize) -> Outcome {
        let Some(original) = self.filter.rules.get(index).cloned() else {
            return Outcome::Done;
        };
        self.refresh_facets();
        let mut rule = original.clone();
        let kind = rule.kind();
        let mut outcome = Outcome::Open;
        let mut new_op = None;
        ui.horizontal(|ui| {
            ui.label(RichText::new(field_label(&rule.field)).strong());
            if kind != Kind::Rating {
                egui::ComboBox::from_id_salt(("filter-rule-op", index))
                    .selected_text(op_label(&rule.op))
                    .width(140.)
                    .height(400.)
                    .show_ui(ui, |ui| {
                        for op in operators(&rule.field) {
                            if ui.selectable_label(rule.op == *op, op_label(op)).clicked() {
                                new_op = Some(*op);
                            }
                        }
                    });
            }
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if island_icon(ui, &format!("filter-rule-remove-{index}"), IslandIcon::Trash, t("filter.remove"), true, false)
                    .clicked()
                {
                    outcome = Outcome::Removed;
                }
                let pause = if rule.paused { t("rule.resume") } else { t("rule.pause") };
                if island_icon(ui, &format!("filter-rule-pause-{index}"), IslandIcon::Play(rule.paused), pause, true, rule.paused)
                    .clicked()
                {
                    rule.paused = !rule.paused;
                }
                let done = island_icon(ui, &format!("filter-rule-done-{index}"), IslandIcon::Check, t("filter.done"), true, false);
                self.fui.done_icon = Some(done.rect);
                if done.clicked() {
                    outcome = Outcome::Done;
                }
            });
        });
        if let Some(op) = new_op {
            self.set_rule_op(index, op);
            return outcome;
        }
        match operand_count(&rule.op) {
            2 => rule.values.resize(2, String::new()),
            1 if rule.values.is_empty() && !takes_list(&rule.op) => rule.values.push(String::new()),
            _ => {}
        }
        let width = ui.available_width();
        match (kind, rule.op.as_str()) {
            (Kind::Rating, _) => self.rating_values(ui, &mut rule),
            (Kind::Location, "within") => {
                ui.label(RichText::new(t("map.rule_hint")).size(11.).color(MUTED));
                if ui.button(t("map.show_area")).clicked() {
                    let area = crate::filters::Area::from_values(&rule.values);
                    self.open_map(area);
                    outcome = Outcome::Done;
                }
            }
            (Kind::Location, _) => {}
            (Kind::Choice, _) => self.choice_values(ui, &mut rule),
            (_, "set" | "empty") => {}
            (Kind::Text, "is" | "is_not") => self.list_values(ui, index, &mut rule, width),
            (Kind::Text, _) => {
                ui.add(
                    egui::TextEdit::singleline(&mut rule.values[0])
                        .id(Id::new("filter-rule-text"))
                        .hint_text(t("rule.text_hint"))
                        .desired_width(f32::INFINITY),
                );
            }
            (Kind::Number, op) => {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut rule.values[0])
                            .id(Id::new("filter-rule-number"))
                            .hint_text(if op == "between" { t("rule.from_hint") } else { number_hint(&rule.field) })
                            .desired_width(90.),
                    );
                    if op == "between" {
                        ui.label("–");
                        ui.add(
                            egui::TextEdit::singleline(&mut rule.values[1])
                                .id(Id::new("filter-rule-number-to"))
                                .hint_text(t("rule.to_hint"))
                                .desired_width(90.),
                        );
                    }
                });
                let numbers = self.facets.numbers(&rule.field);
                if numbers.len() > 1 {
                    let _slider = range_slider(ui, &numbers, &mut rule);
                    #[cfg(test)]
                    {
                        self.fui.slider_rect = Some(_slider);
                    }
                } else if self.meta_done < self.meta_total {
                    ui.label(RichText::new(t("filter.reading_short")).size(11.).color(MUTED));
                }
            }
            (Kind::Date, "last_days") => {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut rule.values[0])
                            .id(Id::new("filter-rule-days"))
                            .hint_text("30")
                            .desired_width(60.),
                    );
                    ui.label(t("date.days"));
                });
            }
            (Kind::Date, op) => {
                ui.horizontal(|ui| {
                    date_box(ui, "filter-rule-date", &mut rule.values[0]);
                    if op == "between" {
                        ui.label("–");
                        date_box(ui, "filter-rule-date-to", &mut rule.values[1]);
                    }
                });
            }
        }
        if kind == Kind::Date {
            date_presets(ui, &mut rule);
            if !matches!(rule.op.as_str(), "set" | "empty") {
                let days: Vec<(String, usize)> = self.facets.values(&rule.field).to_vec();
                if !days.is_empty() {
                    calendar(ui, &days, &mut rule);
                } else if self.meta_done < self.meta_total {
                    ui.label(RichText::new(t("filter.reading_short")).size(11.).color(MUTED));
                }
            }
        }
        if rule != original && outcome != Outcome::Removed {
            self.edit_filter(|filter| {
                filter.enabled = true;
                filter.rules[index] = rule;
            });
        }
        outcome
    }

    fn rating_values(&mut self, ui: &mut egui::Ui, rule: &mut Rule) {
        let stars = rule.values.first().and_then(|v| v.trim().parse::<u8>().ok());
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("filter-rule-rating-op")
                .selected_text(op_label(&rule.op))
                .width(54.)
                .show_ui(ui, |ui| {
                    for op in operators("rating") {
                        ui.selectable_value(&mut rule.op, (*op).to_owned(), format!("{}   {}", op_label(op), t(&format!("rating.op.{op}"))));
                    }
                });
            let mut clicked = None;
            let mut centers = Vec::new();
            let spacing = std::mem::replace(&mut ui.spacing_mut().item_spacing.x, 0.);
            for star in 1..=5u8 {
                let (rect, response) = ui.allocate_exact_size(egui::vec2(22., 26.), Sense::click());
                if response.on_hover_text(tn("rating.stars", star as usize)).clicked() {
                    clicked = Some(star);
                }
                centers.push(rect.center());
            }
            ui.spacing_mut().item_spacing.x = spacing;
            for (i, center) in centers.into_iter().enumerate() {
                let lit = stars.is_some_and(|s| i as u8 + 1 <= s);
                paint_star(ui.painter(), center, 8., if lit { ACCENT } else { Color32::from_rgb(70, 76, 87) });
            }
            if let Some(star) = clicked {
                rule.values = vec![star.to_string()];
            }
            let unrated = rule.op == "eq" && stars == Some(0);
            if ui.selectable_label(unrated, t("rating.unrated")).clicked() {
                rule.op = "eq".into();
                rule.values = vec!["0".into()];
            }
        });
    }

    /// Flags and file types: the choices the folder has, with their counts.
    fn choice_values(&mut self, ui: &mut egui::Ui, rule: &mut Rule) {
        let mut options: Vec<(String, usize)> = if rule.field == "flag" {
            FLAGS.iter().map(|flag| ((*flag).to_owned(), self.facets.count("flag", flag))).collect()
        } else {
            self.facets.values(&rule.field).to_vec()
        };
        // Keep choices from a preset visible even if no photo has them.
        for value in &rule.values {
            if !value.trim().is_empty() && !options.iter().any(|(option, _)| option == value) {
                options.push((value.clone(), 0));
            }
        }
        ui.horizontal_wrapped(|ui| {
            for (value, count) in options {
                let selected = rule.values.iter().any(|v| *v == value);
                let label = format!("{} · {}", value_label(&rule.field, &value), lang::count(count));
                if ui.selectable_label(selected, label).clicked() {
                    if selected {
                        rule.values.retain(|v| *v != value);
                    } else {
                        rule.values.push(value);
                    }
                }
            }
        });
    }

    /// "is" / "is not": the chosen values, a box to find more, and what the
    /// folder offers.
    fn list_values(&mut self, ui: &mut egui::Ui, index: usize, rule: &mut Rule, width: f32) {
        let mut drop = None;
        ui.horizontal_wrapped(|ui| {
            for (i, value) in rule.values.iter().enumerate() {
                if value.trim().is_empty() {
                    continue;
                }
                let (_, close) = chip_with_close(ui, &format!("filter-rule-value-{index}-{i}"), value, 24., 240., false);
                if close.clicked() {
                    drop = Some(i);
                }
            }
        });
        if let Some(i) = drop {
            rule.values.remove(i);
        }
        let response = ui.add(
            egui::TextEdit::singleline(&mut self.fui.value_query)
                .id(Id::new("filter-rule-value"))
                .hint_text(t("rule.value_hint"))
                .desired_width(f32::INFINITY),
        );
        if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            let typed = self.fui.value_query.trim().to_owned();
            if !typed.is_empty() && !rule.values.iter().any(|v| v.eq_ignore_ascii_case(&typed)) {
                rule.values.push(typed);
            }
            self.fui.value_query.clear();
            response.request_focus();
        }
        let offered: Vec<(String, usize)> = suggest_values(&self.facets, &rule.field, &self.fui.value_query, 9)
            .into_iter()
            .filter(|(value, _)| !rule.values.iter().any(|v| v.eq_ignore_ascii_case(value)))
            .take(6)
            .collect();
        ui.scope(|ui| {
            ui.style_mut().visuals.button_frame = false;
            ui.spacing_mut().item_spacing.y = 2.;
            for (value, count) in offered {
                if ui
                    .add(egui::Button::new(&value).shortcut_text(lang::count(count)).min_size(egui::vec2(width, 0.)))
                    .clicked()
                {
                    rule.values.push(value);
                    self.fui.value_query.clear();
                }
            }
        });
    }

    // -----------------------------------------------------------------------
    // Presets

    /// The preset the filter comes from, and whether it was changed since.
    pub(super) fn current_preset(&self) -> Option<(Entry, bool)> {
        if !self.filter.has_rules() {
            return None;
        }
        let criteria = self.filter.criteria();
        if let Some(entry) = self.fui.active_preset.as_ref().and_then(|key| self.settings.presets.entry(key)) {
            let modified = entry.criteria.rules != criteria.rules;
            return Some((entry, modified));
        }
        self.settings.presets.matching(&criteria).map(|entry| (entry, false))
    }
    pub(super) fn apply_preset(&mut self, key: &str) {
        let Some(entry) = self.settings.presets.entry(key) else {
            return;
        };
        self.fui.editing = None;
        self.fui.token = None;
        self.fui.active_preset = Some(entry.key);
        self.set_filter(entry.criteria);
    }
    pub(super) fn close_presets(&mut self) {
        self.fui.presets_open = false;
        self.fui.presets_rect = None;
        self.fui.naming = None;
        self.fui.renaming = None;
    }
    /// Change the stored presets; a failure is reported and changes nothing.
    fn change_presets<T>(&mut self, change: impl FnOnce(&mut crate::presets::Presets) -> std::io::Result<T>) -> Option<T> {
        match self.settings.change_presets(change) {
            Ok(value) => Some(value),
            Err(error) => {
                self.notice(error.to_string());
                None
            }
        }
    }

    /// The presets menu below its button: apply, save, update, rename,
    /// remove, import and export.
    pub(super) fn presets_menu(&mut self, ctx: &Context) {
        if !self.fui.presets_open {
            return;
        }
        let Some(button) = self.fui.presets_button else {
            self.close_presets();
            return;
        };
        let entries = self.settings.presets.entries();
        let current = self.current_preset();
        let mut action = None;
        let area = egui::Area::new(Id::new("filter-presets-menu"))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::LEFT_TOP)
            .fixed_pos(egui::pos2(button.left(), button.bottom() + 6.))
            .constrain(true)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    popup_style(ui);
                    ui.set_width(300.);
                    action = self.presets_contents(ui, &entries, current.as_ref());
                });
            });
        let panel = area.response.rect;
        let before = self.fui.presets_rect.replace(panel);
        let clicked_outside = ctx.input(|i| i.pointer.any_click())
            && ctx.input(|i| i.pointer.interact_pos()).is_some_and(|p| {
                !panel.contains(p) && !before.is_some_and(|r| r.contains(p)) && !button.contains(p)
            });
        let escape = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if let Some(action) = action {
            self.preset_action(action);
        } else if escape && (self.fui.naming.is_some() || self.fui.renaming.is_some()) {
            self.fui.naming = None;
            self.fui.renaming = None;
        } else if clicked_outside || escape {
            self.close_presets();
        }
    }

    fn presets_contents(&mut self, ui: &mut egui::Ui, entries: &[Entry], current: Option<&(Entry, bool)>) -> Option<PresetAction> {
        let mut action = None;
        let name_box = |ui: &mut egui::Ui, text: &mut String, focus: &mut bool, id: &str| {
            let response = ui.add(
                egui::TextEdit::singleline(text)
                    .id(Id::new(id))
                    .hint_text(t("preset.name_hint"))
                    .char_limit(80)
                    .desired_width(ui.available_width() - 74.),
            );
            if std::mem::take(focus) {
                response.request_focus();
            }
            response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
        };
        if entries.is_empty() {
            ui.label(RichText::new(t("preset.none")).size(11.).color(MUTED));
        }
        for entry in entries {
            if let Some((key, text)) = self.fui.renaming.as_mut().filter(|(key, _)| *key == entry.key) {
                let mut confirmed = false;
                ui.horizontal(|ui| {
                    confirmed = name_box(ui, text, &mut self.fui.focus_name, "preset-rename");
                    confirmed |= ui.button(t("preset.rename_confirm")).clicked();
                });
                if confirmed && !text.trim().is_empty() {
                    action = Some(PresetAction::Rename(key.clone(), text.trim().to_owned()));
                }
                continue;
            }
            // One row: the name on the left applies the preset; rename and
            // remove sit at fixed places on the right.
            let active = current.filter(|(active, _)| active.key == entry.key);
            let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 28.), Sense::hover());
            let remove_rect = Rect::from_min_size(egui::pos2(rect.right() - 28., rect.top()), egui::vec2(28., 28.));
            let rename_rect = remove_rect.translate(egui::vec2(-30., 0.));
            let name_rect = Rect::from_min_max(rect.min, egui::pos2(rename_rect.left() - 4., rect.bottom()));
            let row = ui.interact(name_rect, Id::new(("preset-row", &entry.key)), Sense::click());
            if row.hovered() {
                ui.painter().rect_filled(name_rect, 6., Color32::from_white_alpha(14));
            }
            let label = match active {
                Some((_, true)) => format!("{}  ·  {}", entry.name, t("preset.modified")),
                _ => entry.name.clone(),
            };
            let color = if active.is_some() { ACCENT } else { TEXT };
            let mut job = egui::text::LayoutJob::simple_singleline(label, FontId::proportional(13.), color);
            job.wrap = egui::text::TextWrapping::truncate_at_width(name_rect.width() - 16.);
            let galley = ui.painter().layout_job(job);
            ui.painter().galley(
                egui::pos2(name_rect.left() + 2., name_rect.center().y - galley.size().y / 2.),
                galley,
                color,
            );
            row.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &entry.name));
            if row.on_hover_text(entry.criteria.summary()).clicked() {
                action = Some(PresetAction::Apply(entry.key.clone()));
            }
            let icon = |ui: &mut egui::Ui, rect: Rect, name: &str, icon: IslandIcon, tooltip: &str| {
                let response = ui.interact(rect, Id::new((name, &entry.key)), Sense::click());
                if response.hovered() {
                    round_fill(ui.painter(), rect, Color32::from_white_alpha(18));
                }
                paint_icon(
                    ui.painter(),
                    rect.center(),
                    icon,
                    if response.hovered() { TEXT } else { Color32::from_rgb(143, 150, 161) },
                );
                response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tooltip));
                response.on_hover_text(tooltip).clicked()
            };
            if icon(ui, rename_rect, "preset-rename", IslandIcon::Pencil, t("preset.rename")) {
                self.fui.naming = None;
                self.fui.renaming = Some((entry.key.clone(), entry.name.clone()));
                self.fui.focus_name = true;
            }
            if icon(ui, remove_rect, "preset-remove", IslandIcon::Trash, t("preset.remove")) {
                action = Some(PresetAction::Remove(entry.key.clone()));
            }
        }
        ui.separator();
        if let Some((entry, true)) = current {
            if menu_row(ui, tf("preset.update", &[("name", &entry.name)]), false).clicked() {
                action = Some(PresetAction::Update(entry.key.clone()));
            }
            if menu_row(ui, tf("preset.revert", &[("name", &entry.name)]), false).clicked() {
                action = Some(PresetAction::Apply(entry.key.clone()));
            }
        }
        if self.filter.has_rules() {
            if let Some(name) = self.fui.naming.as_mut() {
                let mut confirmed = false;
                ui.horizontal(|ui| {
                    confirmed = name_box(ui, name, &mut self.fui.focus_name, "preset-new");
                    confirmed |= ui.button(t("preset.save_confirm")).clicked();
                });
                if confirmed && !name.trim().is_empty() {
                    action = Some(PresetAction::Save(name.trim().to_owned()));
                }
            } else if menu_row(ui, t("preset.save"), false).clicked() {
                self.fui.renaming = None;
                self.fui.naming = Some(String::new());
                self.fui.focus_name = true;
            }
            ui.separator();
        }
        if menu_row(ui, t("preset.import"), false).clicked() {
            action = Some(PresetAction::Import);
        }
        if menu_row(ui, t("preset.export"), false).clicked() {
            action = Some(PresetAction::Export);
        }
        if self.settings.presets.customized() && menu_row(ui, t("preset.restore"), false).clicked() {
            action = Some(PresetAction::Restore);
        }
        action
    }

    fn preset_action(&mut self, action: PresetAction) {
        match action {
            PresetAction::Apply(key) => {
                self.apply_preset(&key);
                self.close_presets();
            }
            PresetAction::Save(name) => {
                let criteria = self.filter.clone();
                if let Some(key) = self.change_presets(|presets| presets.save_new(&name, &criteria)) {
                    self.fui.active_preset = Some(key);
                    self.fui.naming = None;
                }
            }
            PresetAction::Update(key) => {
                let criteria = self.filter.clone();
                if let Some(key) = self.change_presets(|presets| presets.update(&key, &criteria)) {
                    self.fui.active_preset = Some(key);
                }
            }
            PresetAction::Rename(key, name) => {
                let was_active = self.fui.active_preset.as_deref() == Some(key.as_str());
                if let Some(new_key) = self.change_presets(|presets| presets.rename(&key, &name)) {
                    if was_active {
                        self.fui.active_preset = Some(new_key);
                    }
                    self.fui.renaming = None;
                }
            }
            PresetAction::Remove(key) => {
                if self.change_presets(|presets| Ok(presets.remove(&key))).is_some()
                    && self.fui.active_preset.as_deref() == Some(key.as_str())
                {
                    self.fui.active_preset = None;
                }
            }
            PresetAction::Restore => {
                self.change_presets(|presets| Ok(presets.restore_defaults()));
            }
            PresetAction::Import => {
                self.close_presets();
                self.import_file(false);
            }
            PresetAction::Export => {
                self.close_presets();
                self.export_file(false);
            }
        }
    }

    /// Write the presets (or all settings) to a file the user chooses.
    pub(super) fn export_file(&mut self, settings: bool) {
        let (title, name, value) = if settings {
            (t("settings.export_title"), "photo-viewer-settings.json", self.settings.export_value())
        } else {
            (t("preset.export_title"), "photo-viewer-presets.json", self.settings.presets.export_value())
        };
        let path = match platform::save_json_path(title, name) {
            Ok(Some(path)) => path,
            Ok(None) => return,
            Err(error) => return self.notice(error),
        };
        let written = serde_json::to_vec_pretty(&value)
            .map_err(std::io::Error::other)
            .and_then(|bytes| library::atomic_write(&path, &bytes));
        match written {
            Ok(()) => self.notice(if settings { t("settings.exported") } else { t("preset.exported") }),
            Err(error) => self.notice(error.to_string()),
        }
    }
    /// Read presets (or all settings) from a file the user chooses.
    pub(super) fn import_file(&mut self, settings: bool) {
        let title = if settings { t("settings.import_title") } else { t("preset.import_title") };
        let path = match platform::open_json_path(title) {
            Ok(Some(path)) => path,
            Ok(None) => return,
            Err(error) => return self.notice(error),
        };
        match std::fs::read(&path) {
            Ok(bytes) => self.import_bytes(&bytes, settings),
            Err(error) => self.notice(error.to_string()),
        }
    }
    pub(super) fn import_bytes(&mut self, bytes: &[u8], settings: bool) {
        let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(bytes) else {
            return self.notice(if settings { t("settings.error.file") } else { t("preset.error.file") });
        };
        if settings {
            // What is replaced stays recoverable beside the settings file.
            let backup = self.settings.path.with_file_name("settings.before-import.json");
            if self.settings.path.exists() {
                let _ = std::fs::copy(&self.settings.path, backup);
            }
            if let Err(error) = self.settings.import_preferences(&value) {
                return self.notice(error);
            }
            self.preferences_changed();
        }
        let incoming = match crate::presets::read_import(&value) {
            Ok(incoming) => incoming,
            Err(error) => return self.notice(error),
        };
        let plan = self.settings.presets.plan_import(incoming);
        if plan.conflicts.is_empty() {
            self.finish_import(plan, false, settings);
        } else {
            self.fui.import = Some(plan);
        }
    }
    fn finish_import(&mut self, plan: ImportPlan, replace: bool, settings: bool) {
        if let Some(added) = self.change_presets(|presets| presets.apply_import(&plan, replace)) {
            self.notice(if settings {
                t("settings.imported").to_owned()
            } else {
                tn("preset.imported", added)
            });
        }
    }
    /// Asks what to do with imported presets whose names are taken.
    pub(super) fn import_dialog(&mut self, ctx: &Context) {
        let Some(plan) = self.fui.import.clone() else {
            return;
        };
        let mut choice = None;
        let mut open = true;
        egui::Window::new(t("preset.import_title"))
            .id(Id::new("preset-import-dialog"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(420.)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(tn("preset.import_conflict", plan.conflicts.len()));
                ui.add_space(4.);
                let names: Vec<&str> = plan.conflicts.iter().map(|(name, _)| name.as_str()).collect();
                ui.label(RichText::new(names.join(", ")).color(MUTED));
                ui.add_space(10.);
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), 32.),
                    egui::Layout::right_to_left(Align::Center),
                    |ui| {
                        if ui.button(t("preset.import_keep")).clicked() {
                            choice = Some(false);
                        }
                        if ui.button(t("preset.import_replace")).clicked() {
                            choice = Some(true);
                        }
                    },
                );
            });
        if let Some(replace) = choice {
            self.fui.import = None;
            self.finish_import(plan, replace, false);
        } else if !open {
            self.fui.import = None;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    Open,
    Done,
    Removed,
}

enum PresetAction {
    Apply(String),
    Save(String),
    Update(String),
    Rename(String, String),
    Remove(String),
    Restore,
    Import,
    Export,
}

fn number_hint(field: &str) -> &'static str {
    match field {
        "exposure" => "1/250",
        "aperture" => "2.8",
        "iso" => "800",
        "focal_length" | "focal_length_35mm" => "50",
        "exposure_compensation" => "-0.7",
        _ => t("rule.number_hint"),
    }
}

/// A date box. It shows a complete date the way the language writes dates
/// and stores it as `YYYY-MM-DD`; dates typed either way are understood.
fn date_box(ui: &mut egui::Ui, id: &str, value: &mut String) {
    let mut text = crate::filters::normalize_date(value).map_or_else(|| value.clone(), |date| lang::date(&date));
    let response = ui.add(
        egui::TextEdit::singleline(&mut text)
            .id(Id::new(id))
            .hint_text(lang::date_hint())
            .desired_width(110.),
    );
    if response.changed() {
        *value = crate::filters::normalize_date(&text).unwrap_or(text);
    }
}

fn date_presets(ui: &mut egui::Ui, rule: &mut Rule) {
    let today = crate::filters::today();
    let year = today[..4].to_owned();
    let last_year = (year.parse::<i32>().unwrap_or(2000) - 1).to_string();
    ui.horizontal_wrapped(|ui| {
        for (label, op, values) in [
            (t("date.today"), "last_days", vec!["1".to_owned()]),
            (t("date.last7"), "last_days", vec!["7".to_owned()]),
            (t("date.last30"), "last_days", vec!["30".to_owned()]),
            (t("date.this_year"), "between", vec![format!("{year}-01-01"), format!("{year}-12-31")]),
            (t("date.last_year"), "between", vec![format!("{last_year}-01-01"), format!("{last_year}-12-31")]),
        ] {
            let selected = rule.op == op && rule.values == values;
            if ui.selectable_label(selected, label).clicked() {
                rule.op = op.into();
                rule.values = values;
            }
        }
    });
}

/// The days a date rule selects, as (first, last); an open end is blank.
fn selected_days(rule: &Rule) -> Option<(String, String)> {
    let date = |index: usize| {
        rule.values
            .get(index)
            .and_then(|v| crate::filters::normalize_date(v))
    };
    match rule.op.as_str() {
        "on" => date(0).map(|day| (day.clone(), day)),
        "between" => match (date(0), date(1)) {
            (None, None) => None,
            (low, high) => Some((low.unwrap_or_default(), high.unwrap_or_default())),
        },
        "before" => date(0).map(|day| (String::new(), crate::filters::shift_date(&day, -1))),
        "after" => date(0).map(|day| (crate::filters::shift_date(&day, 1), String::new())),
        "last_days" => {
            let days = rule.values.first()?.trim().parse::<i64>().ok().filter(|d| *d > 0)?;
            let today = crate::filters::today();
            Some((crate::filters::shift_date(&today, 1 - days), today))
        }
        _ => None,
    }
}

/// Choose days from the dates the folder has: years, then the months of the
/// chosen year, then the days of the chosen month, each with its photo
/// count. Shift+click extends the selection to a range.
fn calendar(ui: &mut egui::Ui, days: &[(String, usize)], rule: &mut Rule) {
    use crate::filters::days_in_month;
    let selected = selected_days(rule);
    let inside = |first: &str, last: &str| {
        selected.as_ref().is_some_and(|(low, high)| {
            (low.is_empty() || low.as_str() <= first) && (high.is_empty() || last <= high.as_str())
        })
    };
    // The year or month a narrower selection lies in is marked as well.
    let around = |first: &str, last: &str| {
        selected.as_ref().is_some_and(|(low, high)| {
            low.len() == 10 && high.len() == 10 && first <= low.as_str() && high.as_str() <= last
        })
    };
    let count = |prefix: &str| days.iter().filter(|(day, _)| day.starts_with(prefix)).map(|(_, c)| c).sum::<usize>();
    let mut years: Vec<&str> = days.iter().map(|(day, _)| &day[..4]).collect();
    years.sort_unstable();
    years.dedup();
    // The range a click selects: alone, or extending what is selected.
    let shift = ui.input(|i| i.modifiers.shift);
    let mut choose: Option<(String, String)> = None;
    let mut pick = |first: String, last: String| {
        choose = Some(match &selected {
            Some((low, high)) if shift && !low.is_empty() && !high.is_empty() => {
                (low.clone().min(first), high.clone().max(last))
            }
            _ => (first, last),
        });
    };
    ui.add_space(2.);
    ui.horizontal_wrapped(|ui| {
        for year in &years {
            let (first, last) = (format!("{year}-01-01"), format!("{year}-12-31"));
            let label = format!("{year} · {}", lang::count(count(year)));
            if ui.selectable_label(inside(&first, &last) || around(&first, &last), label).clicked() {
                pick(first, last);
            }
        }
    });
    // Months appear once the selection lies within one year; days once it
    // lies within one month.
    let within = |length: usize| {
        selected
            .as_ref()
            .filter(|(low, high)| low.len() == 10 && high.len() == 10 && low[..length] == high[..length])
            .map(|(low, _)| low[..length].to_owned())
    };
    let year = within(4).or_else(|| (years.len() == 1).then(|| years[0].to_owned()));
    let Some(year) = year else {
        if let Some((first, last)) = choose {
            set_days(rule, first, last);
        }
        return;
    };
    let year_number = year.parse::<u32>().unwrap_or(2000);
    let month_names: Vec<&str> = t("calendar.months").split_whitespace().collect();
    // Twelve months on one line; those without photos are dimmed.
    let month_width = ui.available_width().min(EDITOR_WIDTH) / 12.;
    let (months_rect, _) = ui.allocate_exact_size(egui::vec2(month_width * 12., 24.), Sense::hover());
    for month in 1..=12u32 {
        let prefix = format!("{year}-{month:02}");
        let photos = count(&prefix);
        let (first, last) = (format!("{prefix}-01"), format!("{prefix}-{:02}", days_in_month(year_number, month)));
        let name = month_names.get(month as usize - 1).copied().unwrap_or("?");
        let cell = Rect::from_min_size(
            months_rect.min + egui::vec2((month - 1) as f32 * month_width, 0.),
            egui::vec2(month_width, 24.),
        )
        .shrink(1.);
        let response = ui.interact(cell, Id::new(("calendar-month", &prefix)), if photos > 0 { Sense::click() } else { Sense::hover() });
        let chosen = photos > 0 && (inside(&first, &last) || around(&first, &last));
        if chosen {
            ui.painter().rect_filled(cell, 4., Color32::from_rgba_unmultiplied(213, 160, 121, 70));
        } else if response.hovered() && photos > 0 {
            ui.painter().rect_filled(cell, 4., Color32::from_white_alpha(22));
        }
        ui.painter().text(
            cell.center(),
            egui::Align2::CENTER_CENTER,
            name,
            FontId::proportional(11.5),
            if photos == 0 {
                Color32::from_rgb(78, 84, 95)
            } else if chosen {
                ACCENT
            } else {
                TEXT
            },
        );
        if photos > 0 && response.on_hover_text(tn("filter.photos", photos)).clicked() {
            pick(first, last);
        }
    }
    let months_with_photos: Vec<String> = (1..=12u32)
        .map(|month| format!("{year}-{month:02}"))
        .filter(|prefix| count(prefix) > 0)
        .collect();
    let month = within(7).or_else(|| (months_with_photos.len() == 1).then(|| months_with_photos[0].clone()));
    if let Some(month) = month {
        let month_number = month[5..7].parse::<u32>().unwrap_or(1);
        let offset = crate::filters::weekday(&format!("{month}-01")) as usize;
        let cell = egui::vec2(ui.available_width().min(EDITOR_WIDTH) / 7., 24.);
        let rows = (offset + days_in_month(year_number, month_number) as usize).div_ceil(7);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(cell.x * 7., 18. + rows as f32 * cell.y), Sense::hover());
        for (column, name) in t("calendar.weekdays").split_whitespace().take(7).enumerate() {
            ui.painter().text(
                rect.min + egui::vec2((column as f32 + 0.5) * cell.x, 8.),
                egui::Align2::CENTER_CENTER,
                name,
                FontId::proportional(10.),
                DIM,
            );
        }
        for day in 1..=days_in_month(year_number, month_number) {
            let date = format!("{month}-{day:02}");
            let slot = offset + day as usize - 1;
            let cell_rect = Rect::from_min_size(
                rect.min + egui::vec2((slot % 7) as f32 * cell.x, 18. + (slot / 7) as f32 * cell.y),
                cell,
            )
            .shrink(1.);
            let photos = days.iter().find(|(d, _)| *d == date).map_or(0, |(_, c)| *c);
            let response = ui.interact(cell_rect, Id::new(("calendar-day", &date)), if photos > 0 { Sense::click() } else { Sense::hover() });
            let chosen = inside(&date, &date);
            if chosen {
                ui.painter().rect_filled(cell_rect, 4., Color32::from_rgba_unmultiplied(213, 160, 121, if photos > 0 { 70 } else { 24 }));
            } else if response.hovered() && photos > 0 {
                ui.painter().rect_filled(cell_rect, 4., Color32::from_white_alpha(22));
            }
            ui.painter().text(
                cell_rect.center(),
                egui::Align2::CENTER_CENTER,
                day.to_string(),
                FontId::proportional(11.5),
                if photos == 0 {
                    Color32::from_rgb(78, 84, 95)
                } else if chosen {
                    ACCENT
                } else {
                    TEXT
                },
            );
            if photos > 0 && response.on_hover_text(tn("filter.photos", photos)).clicked() {
                pick(date.clone(), date);
            }
        }
    }
    if let Some((first, last)) = choose {
        set_days(rule, first, last);
    }
}
fn set_days(rule: &mut Rule, first: String, last: String) {
    if first == last {
        rule.op = "on".into();
        rule.values = vec![first];
    } else {
        rule.op = "between".into();
        rule.values = vec![first, last];
    }
}

/// A slider over the values a number field has in this folder, with a bar
/// per value showing how many photos have it. "between" has two handles; the
/// other comparisons one. Handles snap to the values that exist.
fn range_slider(ui: &mut egui::Ui, numbers: &[(f64, String, usize)], rule: &mut Rule) -> Rect {
    let last = numbers.len() - 1;
    let value = |index: usize| {
        rule.values
            .get(index)
            .and_then(|v| crate::filters::parse_number(&rule.field, v))
    };
    // The first value not below `v`, and the last value not above it.
    let at_least = |v: f64| numbers.iter().position(|(n, _, _)| *n >= v * (1. - 1e-9)).unwrap_or(last);
    let at_most = |v: f64| numbers.iter().rposition(|(n, _, _)| *n <= v * (1. + 1e-9)).unwrap_or(0);
    let between = rule.op == "between";
    let (mut low, mut high) = match rule.op.as_str() {
        "between" => (value(0).map_or(0, at_least), value(1).map_or(last, at_most)),
        "ge" | "gt" => (value(0).map_or(0, at_least), last),
        "le" | "lt" => (0, value(0).map_or(last, at_most)),
        _ => {
            let index = value(0).map_or(0, at_least);
            (index, index)
        }
    };
    high = high.max(low);
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 62.), Sense::click_and_drag());
    let track = Rect::from_min_max(egui::pos2(rect.left() + 8., rect.top()), egui::pos2(rect.right() - 8., rect.bottom()));
    let x_of = |index: usize| track.left() + track.width() * index as f32 / last as f32;
    let index_at = |x: f32| (((x - track.left()) / track.width()).clamp(0., 1.) * last as f32).round() as usize;
    // Which handle a press moves: the nearer one, remembered while dragging.
    let handle_id = response.id.with("handle");
    let pointer = response.interact_pointer_pos();
    let mut changed = false;
    if let Some(position) = pointer.filter(|_| response.is_pointer_button_down_on() || response.clicked()) {
        let index = index_at(position.x);
        let moving_high = if !between {
            matches!(rule.op.as_str(), "le" | "lt")
        } else if response.drag_started() || response.clicked() || ui.data(|d| d.get_temp::<bool>(handle_id)).is_none() {
            let nearer_high = (position.x - x_of(high)).abs() < (position.x - x_of(low)).abs()
                || (low == high && position.x > x_of(high));
            ui.data_mut(|d| d.insert_temp(handle_id, nearer_high));
            nearer_high
        } else {
            ui.data(|d| d.get_temp::<bool>(handle_id)).unwrap_or(false)
        };
        let (new_low, new_high) = if !between {
            if moving_high { (0, index) } else if matches!(rule.op.as_str(), "ge" | "gt") { (index, last) } else { (index, index) }
        } else if moving_high {
            (low, index.max(low))
        } else {
            (index.min(high), high)
        };
        changed = (new_low, new_high) != (low, high);
        (low, high) = (new_low, new_high);
    }
    if !response.is_pointer_button_down_on() {
        ui.data_mut(|d| d.remove::<bool>(handle_id));
    }
    if changed {
        if between {
            // A handle at the end of the scale leaves that side open.
            rule.values = vec![
                if low == 0 { String::new() } else { numbers[low].1.clone() },
                if high == last { String::new() } else { numbers[high].1.clone() },
            ];
            if low == 0 && high == last {
                rule.values = vec![numbers[low].1.clone(), numbers[high].1.clone()];
            }
        } else {
            let index = if matches!(rule.op.as_str(), "le" | "lt") { high } else { low };
            rule.values = vec![numbers[index].1.clone()];
        }
    }
    // Bars: one per value, or per group of values when there are many.
    let painter = ui.painter();
    let bars_bottom = rect.top() + 34.;
    let groups = numbers.len().min(72);
    let per_group = numbers.len() as f32 / groups as f32;
    let tallest = (0..groups)
        .map(|g| group_count(numbers, g, per_group))
        .max()
        .unwrap_or(1)
        .max(1) as f32;
    let bar_width = (track.width() / groups as f32 - 1.5).clamp(1.5, 14.);
    let excluded = rule.op == "ne";
    for group in 0..groups {
        let start = (group as f32 * per_group) as usize;
        let end = (((group + 1) as f32 * per_group) as usize).max(start + 1).min(numbers.len());
        let middle = (start + end - 1) as f32 / 2.;
        let x = track.left() + track.width() * middle / last as f32;
        let count = group_count(numbers, group, per_group) as f32;
        let height = 3. + 29. * (count / tallest).sqrt();
        let selected = (start <= high && end > low) != excluded;
        painter.rect_filled(
            Rect::from_min_max(egui::pos2(x - bar_width / 2., bars_bottom - height), egui::pos2(x + bar_width / 2., bars_bottom)),
            1.,
            if selected { ACCENT.gamma_multiply(0.85) } else { Color32::from_rgb(64, 69, 79) },
        );
    }
    let line_y = bars_bottom + 8.;
    painter.line_segment(
        [egui::pos2(track.left(), line_y), egui::pos2(track.right(), line_y)],
        Stroke::new(2.0_f32, Color32::from_rgb(64, 69, 79)),
    );
    if !excluded {
        painter.line_segment([egui::pos2(x_of(low), line_y), egui::pos2(x_of(high), line_y)], Stroke::new(2.0_f32, ACCENT));
    }
    let handles: &[usize] = match rule.op.as_str() {
        "between" => &[low, high],
        "le" | "lt" => &[high],
        _ => &[low],
    };
    for index in handles {
        painter.circle_filled(egui::pos2(x_of(*index), line_y), 6., ACCENT);
        painter.circle_stroke(egui::pos2(x_of(*index), line_y), 6., Stroke::new(1.5_f32, Color32::from_rgb(27, 29, 33)));
    }
    let label = |index: usize, align: egui::Align2, x: f32| {
        painter.text(egui::pos2(x, rect.bottom() - 6.), align, lang::decimal(&numbers[index].1), FontId::proportional(10.5), DIM);
    };
    label(0, egui::Align2::LEFT_CENTER, rect.left() + 2.);
    label(last, egui::Align2::RIGHT_CENTER, rect.right() - 2.);
    track
}
fn group_count(numbers: &[(f64, String, usize)], group: usize, per_group: f32) -> usize {
    let start = (group as f32 * per_group) as usize;
    let end = (((group + 1) as f32 * per_group) as usize).max(start + 1).min(numbers.len());
    numbers[start..end].iter().map(|(_, _, count)| count).sum()
}
