//! The statistics view: charts of the photos the filter shows, each made by
//! the user from a field (and, for some, a second field to measure). Clicking
//! a bar adds the rule for its photos to the filter, so a chart leads
//! straight to the photos behind it.

use super::*;
use crate::charts::{self, Bar, ChartData, ChartKind, ChartSpec, Measure};
use crate::filters::{Rule, add_value_rule, field_label, takes_list};

const CARD_HEIGHT: f32 = 270.;
const GAP: f32 = 14.;

#[derive(Default)]
pub(super) struct StatsUi {
    /// Every photo in the folder, instead of those the filter shows.
    pub whole_folder: bool,
    /// The chart being edited: its place (none for a new chart) and draft.
    editor: Option<(Option<usize>, ChartSpec)>,
    cache: Option<(u64, Instant, Vec<ChartData>)>,
}

impl PhotoApp {
    pub(super) fn charts(&self) -> Vec<ChartSpec> {
        self.settings.preferences.charts.clone().unwrap_or_else(ChartSpec::defaults)
    }
    fn set_charts(&mut self, charts: Vec<ChartSpec>) {
        self.settings.preferences.charts = Some(charts);
        self.stats.cache = None;
        self.save_settings();
    }

    /// The charts' numbers, recounted when the photos or charts change, and
    /// at most twice a second while metadata or reviews come in.
    fn chart_data(&mut self, charts: &[ChartSpec]) -> Vec<ChartData> {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        let paths = if self.stats.whole_folder { &self.paths } else { &self.visible };
        (paths.len(), paths.first(), paths.last(), self.metadata.len(), self.stats.whole_folder).hash(&mut hasher);
        serde_json::to_string(charts).unwrap_or_default().hash(&mut hasher);
        let signature = hasher.finish();
        if let Some((cached, at, data)) = &self.stats.cache {
            if *cached == signature && at.elapsed() < Duration::from_millis(500) {
                return data.clone();
            }
        }
        let photos: Vec<crate::filters::Photo> = paths.iter().map(|p| self.photo(p)).collect();
        let data: Vec<ChartData> = charts.iter().map(|spec| charts::compute(spec, &photos)).collect();
        self.stats.cache = Some((signature, Instant::now(), data.clone()));
        data
    }

    /// A click on a bar: its rule joins the filter. A value of a list rule
    /// ("Lens is …") is added to the list; a range or a day replaces the
    /// field's earlier range.
    fn apply_chart_rule(&mut self, rule: Rule) {
        let mut filter = self.filter.clone();
        filter.enabled = true;
        if takes_list(&rule.op) {
            add_value_rule(&mut filter, &rule.field, &rule.values[0], &rule.op);
        } else {
            filter.rules.retain(|r| r.field != rule.field || takes_list(&r.op));
            filter.rules.push(rule.clone());
        }
        self.stats.whole_folder = false;
        self.set_filter(filter);
        self.notice(tf("stats.filtered", &[("rule", &rule.describe()), ("count", &self.count_text())]));
    }

    pub(super) fn stats_canvas(&mut self, ui: &mut egui::Ui, area: Rect) {
        self.ensure_index();
        let charts = self.charts();
        let data = self.chart_data(&charts);
        let mut action: Option<StatsAction> = None;
        ui.scope_builder(egui::UiBuilder::new().max_rect(area.shrink2(egui::vec2(18., 14.))), |ui| {
            // The header: what is counted, and the way to add a chart.
            ui.horizontal(|ui| {
                ui.label(RichText::new(t("stats.heading")).size(18.).strong());
                if self.meta_done < self.meta_total {
                    ui.label(
                        RichText::new(tf(
                            "filter.reading",
                            &[("done", &lang::count(self.meta_done)), ("total", &lang::count(self.meta_total))],
                        ))
                        .size(theme::SMALL)
                        .color(pal().muted),
                    );
                }
                ui.add_space(12.);
                // Which photos are counted: a choice only while a filter
                // holds photos back; otherwise both would be the same.
                if self.filter.active() {
                    ui.label(RichText::new(t("stats.scope.title")).size(12.).color(pal().muted));
                    let filtered = format!("{} · {}", t("stats.scope.filtered"), lang::count(self.visible.len()));
                    let all = format!("{} · {}", t("stats.scope.all"), lang::count(self.paths.len()));
                    let segments = [
                        Segment { key: "stats-scope-filtered", icon: None, label: &filtered, hint: Some(self.filter.summary()) },
                        Segment { key: "stats-scope-all", icon: None, label: &all, hint: None },
                    ];
                    let chosen = usize::from(self.stats.whole_folder);
                    if let Some(clicked) = segmented(ui, &segments, Some(chosen), true, pal().raised) {
                        self.stats.whole_folder = clicked == 1;
                    }
                } else {
                    ui.label(RichText::new(tn("filter.photos", self.paths.len())).size(12.).color(pal().muted));
                }
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    if self.settings.preferences.charts.is_some()
                        && island_text(ui, "stats-defaults", t("stats.defaults"), 120., false).clicked()
                    {
                        action = Some(StatsAction::Defaults);
                    }
                    if bar_chip(ui, "stats-add", Some(IslandIcon::Plus), t("stats.add"), false, false, 140.).clicked() {
                        action = Some(StatsAction::Add);
                    }
                });
            });
            ui.add_space(10.);
            egui::ScrollArea::vertical().id_salt("stats-scroll").auto_shrink([false, false]).show(ui, |ui| {
                let width = ui.available_width();
                let columns = if width >= 1250. { 3 } else if width >= 760. { 2 } else { 1 };
                let card_width = (width - GAP * (columns as f32 - 1.)) / columns as f32;
                for (row, specs) in charts.chunks(columns).enumerate() {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = GAP;
                        for (column, spec) in specs.iter().enumerate() {
                            let index = row * columns + column;
                            let (rect, _) = ui.allocate_exact_size(egui::vec2(card_width, CARD_HEIGHT), Sense::hover());
                            if let Some(chosen) = self.chart_card(ui, rect, index, spec, &data[index]) {
                                action = Some(chosen);
                            }
                        }
                    });
                    ui.add_space(GAP);
                }
                if charts.is_empty() {
                    ui.label(RichText::new(t("stats.none")).color(pal().muted));
                }
            });
        });
        match action {
            Some(StatsAction::Add) => {
                self.stats.editor = Some((None, ChartSpec::new(ChartKind::Bars, "camera")));
            }
            Some(StatsAction::Edit(index)) => {
                self.stats.editor = charts.get(index).cloned().map(|spec| (Some(index), spec));
            }
            Some(StatsAction::Remove(index)) => {
                let mut charts = charts;
                if index < charts.len() {
                    charts.remove(index);
                    self.set_charts(charts);
                }
            }
            Some(StatsAction::Defaults) => {
                self.settings.preferences.charts = None;
                self.stats.cache = None;
                self.save_settings();
            }
            Some(StatsAction::Filter(rule)) => self.apply_chart_rule(rule),
            None => {}
        }
        self.chart_editor(ui.ctx());
    }

    fn chart_card(&self, ui: &mut egui::Ui, rect: Rect, index: usize, spec: &ChartSpec, data: &ChartData) -> Option<StatsAction> {
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 8., pal().raised);
        let inner = rect.shrink2(egui::vec2(14., 12.));
        let mut action = None;
        let mut header = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(Rect::from_min_size(inner.min, egui::vec2(inner.width(), 28.)))
                .layout(egui::Layout::left_to_right(Align::Center)),
        );
        header.add(egui::Label::new(RichText::new(spec.title()).size(13.).strong()).truncate());
        header.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 2.;
            if island_icon(ui, &format!("stats-remove-{index}"), IslandIcon::Trash, t("stats.remove"), true, false).clicked() {
                action = Some(StatsAction::Remove(index));
            }
            if island_icon(ui, &format!("stats-edit-{index}"), IslandIcon::Pencil, t("stats.edit"), true, false).clicked() {
                action = Some(StatsAction::Edit(index));
            }
        });
        let body = Rect::from_min_max(inner.min + egui::vec2(0., 36.), inner.max);
        if data.is_empty() {
            painter.text(body.center(), egui::Align2::CENTER_CENTER, t("stats.empty"), FontId::proportional(12.), pal().muted);
            return action;
        }
        let id = Id::unique(("stats-chart", index));
        let picked = match data {
            ChartData::Across(bars) => across(ui, body, id, bars, spec),
            ChartData::Upright(bars) => upright(ui, body, id, bars, spec),
            ChartData::Heatmap(cells) => {
                heatmap(ui, body, id, cells);
                None
            }
            ChartData::Scatter(points) => {
                scatter(ui, body, points, spec);
                None
            }
        };
        action.or(picked.map(StatsAction::Filter))
    }

    /// The chart editor: which field, drawn how, and measured how.
    fn chart_editor(&mut self, ctx: &Context) {
        let Some((index, mut draft)) = self.stats.editor.take() else {
            return;
        };
        let mut open = true;
        let mut done = None;
        egui::Window::new(if index.is_some() { t("stats.editor.edit") } else { t("stats.editor.new") })
            .id(Id::unique("stats-editor"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0., 0.))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.set_width(380.);
                egui::Grid::new("stats-editor-grid").num_columns(2).spacing([14., 10.]).show(ui, |ui| {
                    ui.label(t("stats.editor.field"));
                    let before = draft.field.clone();
                    egui::ComboBox::from_id_salt("stats-field")
                        .selected_text(field_label(&draft.field))
                        .width(220.)
                        .height(420.)
                        .show_ui(ui, |ui| {
                            for field in charts::chart_fields() {
                                ui.selectable_value(&mut draft.field, field.to_owned(), field_label(field));
                            }
                        });
                    if draft.field != before && !charts::kinds_for(&draft.field).contains(&draft.kind) {
                        draft.kind = charts::kinds_for(&draft.field).first().copied().unwrap_or_default();
                    }
                    ui.end_row();

                    ui.label(t("stats.editor.kind"));
                    ui.horizontal(|ui| {
                        for kind in charts::kinds_for(&draft.field) {
                            ui.selectable_value(&mut draft.kind, *kind, charts::kind_label(*kind));
                        }
                    });
                    ui.end_row();

                    let numbers = charts::number_fields();
                    let number_combo = |ui: &mut egui::Ui, salt: &str, value: &mut String, skip: &str| {
                        if !numbers.contains(&value.as_str()) || value == skip {
                            *value = numbers.iter().find(|f| **f != skip).map(|f| (*f).to_owned()).unwrap_or_default();
                        }
                        egui::ComboBox::from_id_salt(salt).selected_text(field_label(value)).width(220.).show_ui(ui, |ui| {
                            for field in numbers.iter().filter(|f| **f != skip) {
                                ui.selectable_value(value, (*field).to_owned(), field_label(field));
                            }
                        });
                    };
                    match draft.kind {
                        ChartKind::Scatter => {
                            ui.label(t("stats.editor.against"));
                            let skip = draft.field.clone();
                            number_combo(ui, "stats-against", &mut draft.value_field, &skip);
                            ui.end_row();
                        }
                        ChartKind::Bars | ChartKind::Timeline => {
                            ui.label(t("stats.editor.measure"));
                            ui.horizontal(|ui| {
                                egui::ComboBox::from_id_salt("stats-measure")
                                    .selected_text(charts::measure_label(draft.measure))
                                    .width(110.)
                                    .show_ui(ui, |ui| {
                                        for measure in [Measure::Count, Measure::Average, Measure::Minimum, Measure::Maximum] {
                                            ui.selectable_value(&mut draft.measure, measure, charts::measure_label(measure));
                                        }
                                    });
                                if draft.measure != Measure::Count {
                                    number_combo(ui, "stats-measure-field", &mut draft.value_field, "");
                                }
                            });
                            ui.end_row();
                        }
                        ChartKind::Heatmap => {}
                    }
                    ui.label(t("stats.editor.name"));
                    let automatic = ChartSpec { title: String::new(), ..draft.clone() }.title();
                    ui.add(text_field(&mut draft.title).hint_text(automatic).desired_width(220.));
                    ui.end_row();
                });
                ui.add_space(10.);
                ui.horizontal(|ui| {
                    if ui.add_enabled(draft.is_valid(), crate::dialogs::primary(ui, t("stats.editor.save"))).clicked() {
                        done = Some(true);
                    }
                    if ui.add(crate::dialogs::button(t("stats.editor.cancel"))).clicked() {
                        done = Some(false);
                    }
                });
            });
        let escape = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        match done {
            Some(true) => {
                if draft.measure == Measure::Count && draft.kind != ChartKind::Scatter {
                    draft.value_field.clear();
                }
                let mut charts = self.charts();
                match index {
                    Some(i) if i < charts.len() => charts[i] = draft,
                    _ => charts.push(draft),
                }
                self.set_charts(charts);
            }
            Some(false) => {}
            None if open && !escape => self.stats.editor = Some((index, draft)),
            None => {}
        }
    }
    pub(super) fn stats_editor_open(&self) -> bool {
        self.stats.editor.is_some()
    }
}

enum StatsAction {
    Add,
    Edit(usize),
    Remove(usize),
    Defaults,
    Filter(Rule),
}

/// A bar's value as written beside it: photos, or the measured field.
fn value_text(bar: &Bar, spec: &ChartSpec) -> String {
    match spec.measure {
        Measure::Count => lang::count(bar.count),
        _ => charts::axis_label(&spec.value_field, bar.value),
    }
}
fn tooltip(bar: &Bar, spec: &ChartSpec) -> String {
    let mut text = format!("{}\n{}", bar.label, tn("filter.photos", bar.count));
    if spec.measure != Measure::Count {
        text = format!("{text} · {}: {}", charts::measure_label(spec.measure), value_text(bar, spec));
    }
    if bar.rule.is_some() {
        text = format!("{text}\n{}", t("stats.click_to_filter"));
    }
    text
}

/// Category bars across: the label on the left, the bar, and its value.
fn across(ui: &mut egui::Ui, rect: Rect, id: Id, bars: &[Bar], spec: &ChartSpec) -> Option<Rule> {
    let max = bars.iter().map(|b| b.value).fold(0., f64::max).max(1e-9);
    let row = (rect.height() / bars.len().max(1) as f32).min(22.);
    let label_width = (rect.width() * 0.38).min(200.);
    let value_width = 54.;
    let mut picked = None;
    let painter = ui.painter_at(rect);
    for (i, bar) in bars.iter().enumerate() {
        let row_rect = Rect::from_min_size(rect.min + egui::vec2(0., i as f32 * row), egui::vec2(rect.width(), row));
        let response = ui.interact(row_rect, id.with(i), if bar.rule.is_some() { Sense::click() } else { Sense::hover() });
        if response.hovered() {
            painter.rect_filled(row_rect, 3., pal().tint(10));
        }
        let mut job = egui::text::LayoutJob::simple_singleline(bar.label.clone(), FontId::proportional(11.5), pal().text);
        job.wrap = egui::text::TextWrapping::truncate_at_width(label_width - 8.);
        let galley = painter.layout_job(job);
        painter.galley(egui::pos2(row_rect.left(), row_rect.center().y - galley.size().y / 2.), galley, pal().text);
        let room = rect.width() - label_width - value_width;
        let length = (room * (bar.value / max) as f32).max(if bar.count > 0 { 2. } else { 0. });
        let bar_rect = Rect::from_min_size(
            egui::pos2(rect.left() + label_width, row_rect.center().y - row * 0.32),
            egui::vec2(length, row * 0.64),
        );
        painter.rect_filled(bar_rect, 2., if response.hovered() { pal().accent } else { pal().chart_bar });
        painter.text(
            egui::pos2(bar_rect.right() + 6., row_rect.center().y),
            egui::Align2::LEFT_CENTER,
            value_text(bar, spec),
            FontId::proportional(theme::TINY),
            pal().muted,
        );
        let response = response.on_hover_text(tooltip(bar, spec));
        if response.clicked() {
            picked = bar.rule.clone();
        }
    }
    picked
}

/// Bars along an ordered axis (numbers, time), with a few labels under them.
fn upright(ui: &mut egui::Ui, rect: Rect, id: Id, bars: &[Bar], spec: &ChartSpec) -> Option<Rule> {
    let max = bars.iter().map(|b| b.value).filter(|v| v.is_finite()).fold(0., f64::max).max(1e-9);
    let plot = Rect::from_min_max(rect.min + egui::vec2(0., 14.), rect.max - egui::vec2(0., 20.));
    let painter = ui.painter_at(rect);
    let width = plot.width() / bars.len().max(1) as f32;
    let gap = if width > 6. { (width * 0.18).min(6.) } else { 0. };
    // The scale: the top line and its value.
    painter.line_segment([plot.left_top(), plot.right_top()], Stroke::new(1.0_f32, pal().tint(14)));
    let top = match spec.measure {
        Measure::Count => lang::count(max.round() as usize),
        _ => charts::axis_label(&spec.value_field, max),
    };
    painter.text(plot.left_top() - egui::vec2(0., 2.), egui::Align2::LEFT_BOTTOM, top, FontId::proportional(theme::TINY), pal().muted);
    let mut picked = None;
    for (i, bar) in bars.iter().enumerate() {
        let column = Rect::from_min_size(egui::pos2(plot.left() + i as f32 * width, plot.top()), egui::vec2(width, plot.height()));
        let response = ui.interact(column, id.with(i), if bar.rule.is_some() { Sense::click() } else { Sense::hover() });
        let height = (plot.height() * (bar.value / max) as f32).max(if bar.count > 0 { 1.5 } else { 0. });
        let shape = Rect::from_min_max(
            egui::pos2(column.left() + gap / 2., plot.bottom() - height),
            egui::pos2(column.right() - gap / 2., plot.bottom()),
        );
        if response.hovered() {
            painter.rect_filled(column, 2., pal().tint(8));
        }
        painter.rect_filled(shape, 1.5, if response.hovered() { pal().accent } else { pal().chart_bar });
        let response = response.on_hover_text(tooltip(bar, spec));
        if response.clicked() {
            picked = bar.rule.clone();
        }
    }
    // As many labels as fit, evenly spread, always including the first.
    let fit = ((plot.width() / 78.).floor() as usize).max(1);
    let step = bars.len().div_ceil(fit).max(1);
    for (i, bar) in bars.iter().enumerate().step_by(step) {
        let x = plot.left() + (i as f32 + 0.5) * width;
        let mut job = egui::text::LayoutJob::simple_singleline(bar.label.clone(), FontId::proportional(theme::TINY), pal().muted);
        job.wrap = egui::text::TextWrapping::truncate_at_width(width * step as f32 - 4.);
        let galley = painter.layout_job(job);
        let left = (x - galley.size().x / 2.).clamp(plot.left(), plot.right() - galley.size().x);
        painter.galley(egui::pos2(left, plot.bottom() + 5.), galley, pal().muted);
    }
    picked
}

/// Weekday rows (Monday first) by hour columns, darker where more photos
/// were taken.
fn heatmap(ui: &mut egui::Ui, rect: Rect, id: Id, cells: &[[usize; 24]; 7]) {
    let painter = ui.painter_at(rect);
    let days = charts::weekday_names();
    let max = cells.iter().flatten().copied().max().unwrap_or(0).max(1);
    let grid = Rect::from_min_max(rect.min + egui::vec2(28., 0.), rect.max - egui::vec2(0., 16.));
    let cell = egui::vec2(grid.width() / 24., grid.height() / 7.);
    for (day, row) in cells.iter().enumerate() {
        painter.text(
            egui::pos2(rect.left(), grid.top() + (day as f32 + 0.5) * cell.y),
            egui::Align2::LEFT_CENTER,
            days.get(day).copied().unwrap_or_default(),
            FontId::proportional(theme::TINY),
            pal().muted,
        );
        for (hour, count) in row.iter().enumerate() {
            let at = Rect::from_min_size(grid.min + egui::vec2(hour as f32 * cell.x, day as f32 * cell.y), cell).shrink(1.);
            let strength = (*count as f32 / max as f32).sqrt();
            let fill = if *count == 0 {
                pal().tint(6)
            } else {
                pal().accent_tint((40. + 215. * strength) as u8)
            };
            painter.rect_filled(at, 2., fill);
            let response = ui.interact(at, id.with((day, hour)), Sense::hover());
            if response.hovered() {
                painter.rect_stroke(at, 2., Stroke::new(1.0_f32, pal().text_strong), egui::StrokeKind::Inside);
            }
            response.on_hover_text(format!(
                "{} {hour:02}:00–{:02}:00\n{}",
                days.get(day).copied().unwrap_or_default(),
                (hour + 1) % 24,
                tn("filter.photos", *count)
            ));
        }
    }
    for hour in [0, 6, 12, 18] {
        painter.text(
            egui::pos2(grid.left() + hour as f32 * cell.x, grid.bottom() + 3.),
            egui::Align2::LEFT_TOP,
            format!("{hour:02}:00"),
            FontId::proportional(theme::TINY),
            pal().muted,
        );
    }
}

/// One dot per photo; ISO and shutter speeds on a logarithmic scale.
fn scatter(ui: &mut egui::Ui, rect: Rect, points: &[(f64, f64)], spec: &ChartSpec) {
    let painter = ui.painter_at(rect);
    let plot = Rect::from_min_max(rect.min + egui::vec2(52., 4.), rect.max - egui::vec2(6., 20.));
    painter.rect_stroke(plot, 0., Stroke::new(1.0_f32, pal().tint(14)), egui::StrokeKind::Inside);
    let axis = |field: &str, values: &mut dyn Iterator<Item = f64>| {
        let values: Vec<f64> = values.collect();
        let log = matches!(field, "iso" | "exposure") && values.iter().all(|v| *v > 0.);
        let map = move |v: f64| if log { v.ln() } else { v };
        let low = values.iter().copied().map(map).fold(f64::INFINITY, f64::min);
        let high = values.iter().copied().map(map).fold(f64::NEG_INFINITY, f64::max);
        let (low_raw, high_raw) = (
            values.iter().copied().fold(f64::INFINITY, f64::min),
            values.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        );
        let span = if high > low { high - low } else { 1. };
        (move |v: f64| ((map(v) - low) / span) as f32, low_raw, high_raw)
    };
    let (x_of, x_low, x_high) = axis(&spec.field, &mut points.iter().map(|p| p.0));
    let (y_of, y_low, y_high) = axis(&spec.value_field, &mut points.iter().map(|p| p.1));
    for (x, y) in points {
        let at = egui::pos2(plot.left() + x_of(*x) * plot.width(), plot.bottom() - y_of(*y) * plot.height());
        painter.circle_filled(at, 2.6, pal().accent_tint(150));
    }
    let small = FontId::proportional(theme::TINY);
    painter.text(egui::pos2(plot.left(), plot.bottom() + 4.), egui::Align2::LEFT_TOP, charts::axis_label(&spec.field, x_low), small.clone(), pal().muted);
    painter.text(egui::pos2(plot.right(), plot.bottom() + 4.), egui::Align2::RIGHT_TOP, charts::axis_label(&spec.field, x_high), small.clone(), pal().muted);
    painter.text(egui::pos2(plot.left() - 6., plot.bottom()), egui::Align2::RIGHT_BOTTOM, charts::axis_label(&spec.value_field, y_low), small.clone(), pal().muted);
    painter.text(egui::pos2(plot.left() - 6., plot.top()), egui::Align2::RIGHT_TOP, charts::axis_label(&spec.value_field, y_high), small, pal().muted);
    let _ = ui;
}
