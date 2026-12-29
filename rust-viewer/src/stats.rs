//! The statistics view: charts of the photos the filter shows, each made by
//! the user from a field (and, for some, a second field to measure). Clicking
//! a bar adds the rule for its photos to the filter, so a chart leads
//! straight to the photos behind it.

use super::*;
use crate::charts::{self, Bar, CameraGap, ChartData, ChartKind, ChartSpec, Counted, Cycle, Fallback, Groups, Heat, HeatLayout, Measure, TimeStep};
use crate::filters::{Rule, add_value_rule, field_label, parse_number, takes_list};

const CARD_HEIGHT: f32 = 270.;
const GAP: f32 = 14.;
/// The line under a chart that says what it left out.
const NOTE_HEIGHT: f32 = 20.;
const CROP_WIDTH: f32 = 560.;
const EDITOR_WIDTH: f32 = 440.;
/// The column of the editor's row names.
const EDITOR_LABEL: f32 = 86.;

/// The chart editor, open beside the card it changes.
struct EditorUi {
    index: usize,
    /// Where the card is this frame: it moves as the page scrolls.
    card: Option<Rect>,
    rect: Option<Rect>,
    /// Bring the card into view before anything else.
    reveal: bool,
    /// The edges and the step width as typed; the chart holds the numbers.
    edges: String,
    step: String,
    changed: bool,
}

/// The list of cameras without a 35 mm equivalent, open over the page.
struct CropUi {
    anchor: Pos2,
    cameras: Vec<CameraGap>,
    /// The photos and details the cameras were gathered from.
    gathered: (usize, usize),
    /// What is typed for a camera, kept as typed ("28 mm").
    drafts: HashMap<String, String>,
    rect: Option<Rect>,
    changed: bool,
}

#[derive(Default)]
pub(super) struct StatsUi {
    /// Every photo in the folder, instead of those the filter shows.
    pub whole_folder: bool,
    /// The chart being edited: its place (none for a new chart) and draft.
    editor: Option<EditorUi>,
    crop: Option<CropUi>,
    /// Where each chart's card was drawn in the last frame.
    cards: Vec<Rect>,
    /// For a grid of more years than a card shows: how many years after
    /// the latest the chart at this place starts. Not saved.
    pages: HashMap<usize, usize>,
    cache: Option<(u64, Instant, Vec<Counted>)>,
}

impl PhotoApp {
    pub(super) fn charts(&self) -> Vec<ChartSpec> {
        self.settings.preferences.charts.clone().unwrap_or_else(ChartSpec::defaults)
    }
    fn set_charts(&mut self, charts: Vec<ChartSpec>) {
        self.settings.preferences.charts = Some(charts);
        self.stats.cache = None;
        self.stats.pages.clear();
        self.save_settings();
    }

    /// The charts' numbers, recounted when the photos or charts change, and
    /// at most twice a second while metadata or reviews come in.
    fn chart_data(&mut self, charts: &[ChartSpec]) -> Vec<Counted> {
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
        let data: Vec<Counted> = charts.iter().map(|spec| charts::count(spec, &photos)).collect();
        self.stats.cache = Some((signature, Instant::now(), data.clone()));
        data
    }

    /// A click on a bar: its rules join the filter. A value of a list rule
    /// ("Lens is …") is added to the list; a range or a day replaces the
    /// field's earlier range. A group of numbers brings two rules, "from"
    /// and "below", which together are its range.
    fn apply_chart_rules(&mut self, rules: Vec<Rule>) {
        let mut filter = self.filter.clone();
        filter.enabled = true;
        for (index, rule) in rules.iter().enumerate() {
            if takes_list(&rule.op) {
                add_value_rule(&mut filter, &rule.field, &rule.values[0], &rule.op);
            } else {
                if index == 0 {
                    // The focal length and its 35 mm equivalent are one scale read two
                    // ways: a range on either gives way to the new one.
                    let focal = |field: &str| matches!(field, "focal_length" | "focal_length_35mm");
                    filter.rules.retain(|r| !(r.field == rule.field || (focal(&r.field) && focal(&rule.field))) || takes_list(&r.op));
                }
                filter.rules.push(rule.clone());
            }
        }
        self.stats.whole_folder = false;
        self.set_filter(filter);
        let described = rules.iter().map(Rule::describe).collect::<Vec<_>>().join(", ");
        self.notice(tf("stats.filtered", &[("rule", &described), ("count", &self.count_text())]));
    }

    /// Opens the list of cameras without a 35 mm equivalent below `anchor`.
    pub(super) fn open_crop_factors(&mut self, anchor: Pos2) {
        self.close_stats_panels();
        self.stats.crop = Some(CropUi {
            anchor,
            cameras: Vec::new(),
            gathered: (usize::MAX, usize::MAX),
            drafts: HashMap::new(),
            rect: None,
            changed: false,
        });
    }

    /// The crop factors changed: everything that reads a 35 mm equivalent
    /// reads it again.
    pub(super) fn crop_factors_changed(&mut self) {
        crate::filters::set_crop_factors(&self.settings.preferences.crop_factors);
        self.stats.cache = None;
        self.facets_dirty = true;
        if self.filter.active() && self.filter.rules.iter().any(|rule| rule.field == "focal_length_35mm") {
            self.apply_filter(None);
        }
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
                    if charts.len() < charts::MAX_CHARTS
                        && bar_chip(ui, "stats-add", Some(IslandIcon::Plus), t("stats.add"), false, false, 140.).clicked()
                    {
                        action = Some(StatsAction::Add);
                    }
                });
            });
            ui.add_space(10.);
            egui::ScrollArea::vertical().id_salt("stats-scroll").auto_shrink([false, false]).show(ui, |ui| {
                let width = ui.available_width();
                let columns = if width >= 1250. { 3 } else if width >= 760. { 2 } else { 1 };
                let card_width = (width - GAP * (columns as f32 - 1.)) / columns as f32;
                self.stats.cards.clear();
                for (row, specs) in charts.chunks(columns).enumerate() {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = GAP;
                        for (column, spec) in specs.iter().enumerate() {
                            let index = row * columns + column;
                            let (rect, _) = ui.allocate_exact_size(egui::vec2(card_width, CARD_HEIGHT), Sense::hover());
                            self.stats.cards.push(rect);
                            // The card being edited tells its editor where it is.
                            let editing = match self.stats.editor.as_mut().filter(|editor| editor.index == index) {
                                Some(editor) => {
                                    editor.card = Some(rect);
                                    if std::mem::take(&mut editor.reveal) {
                                        ui.scroll_to_rect(rect, Some(Align::Center));
                                    }
                                    true
                                }
                                None => false,
                            };
                            if let Some(chosen) = self.chart_card(ui, rect, index, spec, &data[index], editing) {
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
                // A new chart is a card like the others, with its editor open.
                let mut charts = charts;
                charts.push(ChartSpec::new(ChartKind::Bars, "camera"));
                let index = charts.len() - 1;
                self.set_charts(charts);
                self.open_chart_editor(index, true);
            }
            // The pencil of the chart being edited closes its editor.
            Some(StatsAction::Edit(index)) if self.stats.editor.as_ref().is_some_and(|editor| editor.index == index) => {
                self.close_stats_panels();
            }
            Some(StatsAction::Edit(index)) => self.open_chart_editor(index, false),
            Some(StatsAction::Remove(index)) => {
                self.close_stats_panels();
                let mut charts = charts;
                if index < charts.len() {
                    charts.remove(index);
                    self.set_charts(charts);
                }
            }
            Some(StatsAction::Defaults) => {
                self.close_stats_panels();
                self.settings.preferences.charts = None;
                self.stats.cache = None;
                self.save_settings();
            }
            Some(StatsAction::Filter(rules)) => self.apply_chart_rules(rules),
            Some(StatsAction::Recorded(index, recorded)) => {
                let mut charts = charts;
                if let Some(chart) = charts.get_mut(index) {
                    chart.recorded = recorded;
                    self.set_charts(charts);
                }
            }
            Some(StatsAction::CropFactors(anchor)) => self.open_crop_factors(anchor),
            Some(StatsAction::Step(index, every)) => {
                let mut charts = charts;
                if let Some(chart) = charts.get_mut(index) {
                    chart.every = every;
                    self.set_charts(charts);
                }
            }
            Some(StatsAction::Page(index, offset)) => {
                self.stats.pages.insert(index, offset);
            }
            None => {}
        }
        self.chart_editor(ui.ctx());
        self.crop_factor_list(ui.ctx());
    }

    fn chart_card(&self, ui: &mut egui::Ui, rect: Rect, index: usize, spec: &ChartSpec, counted: &Counted, editing: bool) -> Option<StatsAction> {
        let data = &counted.data;
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 8., pal().raised);
        if editing {
            painter.rect_stroke(rect, 8., Stroke::new(1.5_f32, pal().accent), egui::StrokeKind::Inside);
        }
        let inner = rect.shrink2(egui::vec2(14., 12.));
        let mut action = None;
        // The controls first, from the right; the title gets the room they leave.
        let header = Rect::from_min_size(inner.min, egui::vec2(inner.width(), 28.));
        let mut controls = ui.new_child(egui::UiBuilder::new().max_rect(header).layout(egui::Layout::right_to_left(Align::Center)));
        {
            let ui = &mut controls;
            ui.spacing_mut().item_spacing.x = 2.;
            if island_icon(ui, &format!("stats-remove-{index}"), IslandIcon::Trash, t("stats.remove"), true, false).clicked() {
                action = Some(StatsAction::Remove(index));
            }
            if island_icon(ui, &format!("stats-edit-{index}"), IslandIcon::Pencil, t("stats.edit"), true, editing).clicked() {
                action = Some(StatsAction::Edit(index));
            }
            // A focal length chart: on the 35 mm scale, or as the files record it.
            if spec.has_focal_length() {
                ui.add_space(4.);
                // Right to left: the last choice is added first.
                let (equivalent, recorded) = (format!("stats-unit-equivalent-{index}"), format!("stats-unit-recorded-{index}"));
                let segments = [
                    Segment { key: &recorded, icon: None, label: t("stats.unit.recorded"), hint: Some(t("stats.unit.recorded_hint").into()) },
                    Segment { key: &equivalent, icon: None, label: t("stats.unit.equivalent"), hint: Some(t("stats.unit.equivalent_hint").into()) },
                ];
                if let Some(clicked) = segmented(ui, &segments, Some(usize::from(!spec.recorded)), true, pal().well) {
                    action = Some(StatsAction::Recorded(index, clicked == 0));
                }
            }
            // A timeline: its step. Automatic names the step it picked. A
            // narrow card that already has the unit switch leaves the step
            // to the editor, so that the title keeps some room.
            if spec.kind == ChartKind::Timeline && (!spec.has_focal_length() || header.width() >= 520.) {
                ui.add_space(4.);
                let mut every = spec.every;
                if crate::dialogs::dropdown_of(ui, ("stats-step", index), &mut every, &step_choices(spec, counted.step), 112.) {
                    action = Some(StatsAction::Step(index, every));
                }
            }
            // A grid of more years than the card shows: arrows to the rest.
            if let ChartData::Heatmap(heat) = data {
                if heat.grids.len() > heat.page {
                    let last = heat.grids.len() - heat.page;
                    let at = self.stats.pages.get(&index).copied().unwrap_or(0).min(last);
                    ui.add_space(4.);
                    // Right to left: the later years stand on the right.
                    if island_icon(ui, &format!("stats-later-{index}"), IslandIcon::Next, t("stats.later"), at > 0, false).clicked() {
                        action = Some(StatsAction::Page(index, at.saturating_sub(heat.page)));
                    }
                    if island_icon(ui, &format!("stats-earlier-{index}"), IslandIcon::Previous, t("stats.earlier"), at < last, false).clicked() {
                        action = Some(StatsAction::Page(index, (at + heat.page).min(last)));
                    }
                }
            }
        }
        let title = Rect::from_min_max(header.min, egui::pos2((controls.min_rect().left() - 10.).max(header.left()), header.bottom()));
        ui.new_child(egui::UiBuilder::new().max_rect(title).layout(egui::Layout::left_to_right(Align::Center)))
            .add(egui::Label::new(RichText::new(spec.title()).size(13.).strong()).truncate())
            .on_hover_text(spec.title());
        let mut body = Rect::from_min_max(inner.min + egui::vec2(0., 36.), inner.max);
        // What the chart could not draw as asked or put on the 35 mm scale,
        // and the way to fix the latter.
        let equivalents = counted.unknown + counted.by_factor > 0;
        if equivalents || counted.fallback.is_some() {
            let line = Rect::from_min_max(egui::pos2(body.left(), body.bottom() - NOTE_HEIGHT + 4.), body.max);
            body.max.y -= NOTE_HEIGHT;
            let mut parts = Vec::new();
            match counted.fallback {
                Some(Fallback::TooManyValues) => parts.push(t("stats.fallback.too_many").to_owned()),
                Some(Fallback::NoStep) => parts.push(t("stats.fallback.no_step").to_owned()),
                Some(Fallback::StepTooFine) => parts.push(t("stats.fallback.step_fine").to_owned()),
                Some(Fallback::NoEdges) => parts.push(t("stats.fallback.no_edges").to_owned()),
                Some(Fallback::Coarser) => parts.push(tf(
                    "stats.fallback.coarser",
                    &[("chosen", charts::step_by(spec.every)), ("shown", counted.step.map_or("", charts::step_by))],
                )),
                None => {}
            }
            if counted.unknown > 0 {
                parts.push(tf("stats.equivalent.unknown", &[("photos", &tn("filter.photos", counted.unknown))]));
            }
            if counted.by_factor > 0 && counted.unknown > 0 {
                parts.push(tf("stats.equivalent.and_by_factor", &[("count", &lang::count(counted.by_factor))]));
            } else if counted.by_factor > 0 {
                parts.push(tf("stats.equivalent.by_factor", &[("photos", &tn("filter.photos", counted.by_factor))]));
            }
            let link = if !equivalents {
                ""
            } else if counted.unknown > 0 {
                t("stats.equivalent.set")
            } else {
                t("stats.equivalent.change")
            };
            let link_width = ui.painter().layout_no_wrap(link.to_owned(), FontId::proportional(theme::SMALL), pal().accent).size().x;
            let mut note = ui.new_child(egui::UiBuilder::new().max_rect(line).layout(egui::Layout::left_to_right(Align::Center)));
            note.spacing_mut().item_spacing.x = 8.;
            note.allocate_ui_with_layout(
                egui::vec2((line.width() - link_width - 10.).max(40.), line.height()),
                egui::Layout::left_to_right(Align::Center),
                |ui| {
                    let said = parts.join(" · ");
                    ui.add(egui::Label::new(RichText::new(&said).size(theme::SMALL).color(pal().muted)).truncate()).on_hover_text(said)
                },
            );
            if equivalents {
                let response = note.link(RichText::new(link).size(theme::SMALL));
                if response.clicked() {
                    action = Some(StatsAction::CropFactors(response.rect.left_bottom()));
                }
            }
        }
        if data.is_empty() {
            painter.text(body.center(), egui::Align2::CENTER_CENTER, t("stats.empty"), FontId::proportional(12.), pal().muted);
            return action;
        }
        let id = Id::unique(("stats-chart", index));
        let picked = match data {
            ChartData::Across(bars) => across(ui, body, id, bars, spec),
            ChartData::Upright(bars) => upright(ui, body, id, bars, spec),
            ChartData::Heatmap(heat) => heat_grids(ui, body, id, heat, self.stats.pages.get(&index).copied().unwrap_or(0), &spec.field),
            ChartData::Scatter(points) => {
                scatter(ui, body, points, spec);
                None
            }
        };
        action.or(picked.map(StatsAction::Filter))
    }

    /// The cameras whose photos state no 35 mm equivalent, with a crop
    /// factor to set for each. What is typed applies at once: the charts
    /// behind the list redraw, and the filter reads the new values.
    fn crop_factor_list(&mut self, ctx: &Context) {
        let Some(mut crop) = self.stats.crop.take() else {
            return;
        };
        // The folder's cameras, gathered again as details come in.
        let gathered = (self.paths.len(), self.metadata.len());
        if crop.gathered != gathered {
            let photos: Vec<crate::filters::Photo> = self.paths.iter().map(|p| self.photo(p)).collect();
            crop.cameras = charts::cameras_without_equivalent(&photos);
            crop.gathered = gathered;
        }
        let dropdown_open = egui::Popup::is_any_open(ctx);
        let mut done = false;
        let mut changes: Vec<(String, Option<f64>)> = Vec::new();
        let area = egui::Area::new(Id::unique("stats-crop-factors"))
            .order(egui::Order::Foreground)
            .fixed_pos(crop.anchor + egui::vec2(0., 6.))
            .constrain(true)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(CROP_WIDTH);
                    ui.spacing_mut().item_spacing = egui::vec2(8., 6.);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(t("stats.crop.title")).strong());
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            if island_icon(ui, "stats-crop-done", IslandIcon::Check, t("filter.done"), true, false).clicked() {
                                done = true;
                            }
                        });
                    });
                    ui.label(RichText::new(t("stats.crop.intro")).size(theme::SMALL).color(pal().muted));
                    if crop.cameras.is_empty() {
                        ui.label(t("stats.crop.none"));
                        return;
                    }
                    egui::ScrollArea::vertical().id_salt("stats-crop-scroll").max_height(300.).show(ui, |ui| {
                        // Columns of a fixed width: camera, photos, crop factor, what it gives.
                        let cell = |ui: &mut egui::Ui, width: f32, add: &mut dyn FnMut(&mut egui::Ui)| {
                            ui.allocate_ui_with_layout(egui::vec2(width, 24.), egui::Layout::left_to_right(Align::Center), |ui| {
                                ui.set_min_width(width);
                                add(ui);
                            });
                        };
                        for gap in &crop.cameras {
                            let saved = self.settings.preferences.crop_factors.get(&gap.camera).copied();
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 10.;
                                cell(ui, 160., &mut |ui| {
                                    ui.add(egui::Label::new(gap.camera.as_str()).truncate()).on_hover_text(gap.camera.as_str());
                                });
                                cell(ui, 62., &mut |ui| {
                                    ui.label(RichText::new(tn("filter.photos", gap.photos)).size(theme::SMALL).color(pal().muted));
                                });
                                let draft = crop.drafts.entry(gap.camera.clone()).or_insert_with(|| saved.map(factor_text).unwrap_or_default());
                                let field = ui.add(text_field(draft).hint_text(t("stats.crop.hint")).desired_width(104.));
                                if field.changed() {
                                    changes.push((gap.camera.clone(), charts::parse_crop_factor(draft, gap.focal)));
                                }
                                let length = charts::axis_label("focal_length", gap.focal);
                                let result = match saved {
                                    Some(factor) => charts::axis_label("focal_length", (gap.focal * factor).round()),
                                    None => "?".into(),
                                };
                                ui.label(RichText::new(format!("{length} → {result}")).size(theme::SMALL).color(pal().muted));
                                // The sensor size the files state: taken with one click, never by itself.
                                if let Some(sensor) = gap.sensor.filter(|_| saved.is_none()) {
                                    let offer = tf("stats.crop.use", &[("factor", &factor_text(sensor))]);
                                    if ui.link(RichText::new(offer).size(theme::SMALL)).on_hover_text(t("stats.crop.use_hint")).clicked() {
                                        *draft = factor_text(sensor);
                                        changes.push((gap.camera.clone(), Some(sensor)));
                                    }
                                }
                            });
                        }
                    });
                    ui.label(RichText::new(t("stats.crop.sizes")).size(theme::SMALL).color(pal().muted));
                });
            });
        if !changes.is_empty() {
            for (camera, factor) in changes {
                match factor {
                    Some(factor) => self.settings.preferences.crop_factors.insert(camera, factor),
                    None => self.settings.preferences.crop_factors.remove(&camera),
                };
            }
            crop.changed = true;
            self.crop_factors_changed();
        }
        let dismissed = dismissed(ctx, area.response.rect, &mut crop.rect, dropdown_open);
        if done || dismissed {
            if crop.changed {
                self.save_settings();
            }
        } else {
            self.stats.crop = Some(crop);
        }
    }

    /// Opens the editor beside the chart at `index`. `reveal` brings the
    /// card into view first: a chart just added lies below the others.
    pub(super) fn open_chart_editor(&mut self, index: usize, reveal: bool) {
        let Some(spec) = self.charts().get(index).cloned() else {
            return;
        };
        self.close_stats_panels();
        let field = spec.counted_field();
        self.stats.editor = Some(EditorUi {
            index,
            card: None,
            rect: None,
            reveal,
            edges: charts::edges_text(field, &spec.edges),
            step: charts::step_text(field, spec.step),
            changed: false,
        });
    }
    /// Closes the chart editor and the crop factor list, keeping what they changed.
    pub(super) fn close_stats_panels(&mut self) {
        let editor = self.stats.editor.take().is_some_and(|editor| editor.changed);
        let crop = self.stats.crop.take().is_some_and(|crop| crop.changed);
        if editor || crop {
            self.save_settings();
        }
    }

    /// The chart editor: a panel beside the card it changes, like the
    /// filter's rule editor. Every choice applies at once, so the card is
    /// the preview; there is nothing to save or cancel.
    fn chart_editor(&mut self, ctx: &Context) {
        let Some(mut editor) = self.stats.editor.take() else {
            return;
        };
        let mut charts = self.charts();
        let Some(original) = charts.get(editor.index).cloned() else {
            return;
        };
        let mut spec = original.clone();
        // A dropdown open as this frame starts owns this frame's click and Esc.
        let dropdown_open = egui::Popup::is_any_open(ctx);
        let decimal_comma = lang::decimal("1.5").contains(',');
        // The edges the card shows now: where own edges start from, for a
        // field without a scale of its own.
        let shown_edges: Vec<f64> = match self.stats.cache.as_ref().and_then(|cache| cache.2.get(editor.index)).map(|counted| &counted.data) {
            Some(ChartData::Upright(bars)) => {
                let edges: Vec<String> = bars.iter().filter_map(|bar| bar.edge.clone()).collect();
                charts::parse_edges(spec.counted_field(), &edges.join("; "), decimal_comma)
            }
            _ => Vec::new(),
        };
        // The step the card's timeline is drawn at now.
        let drawn_step = self.stats.cache.as_ref().and_then(|cache| cache.2.get(editor.index)).and_then(|counted| counted.step);
        // Beside the card: to its right, else to its left, else under it.
        let screen = ctx.content_rect();
        let outer = EDITOR_WIDTH + 16.;
        let position = match editor.card {
            Some(card) if card.right() + 8. + outer <= screen.right() => egui::pos2(card.right() + 8., card.top()),
            Some(card) if card.left() - 8. - outer >= screen.left() => egui::pos2(card.left() - 8. - outer, card.top()),
            Some(card) => card.left_bottom() + egui::vec2(0., 6.),
            None => screen.center() - egui::vec2(outer / 2., 160.),
        };
        let (mut done, mut remove) = (false, false);
        let area = egui::Area::new(Id::unique("stats-editor"))
            .order(egui::Order::Foreground)
            .fixed_pos(position)
            .constrain(true)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(EDITOR_WIDTH);
                    ui.spacing_mut().item_spacing = egui::vec2(8., 8.);
                    let control = EDITOR_WIDTH - EDITOR_LABEL - 8.;
                    ui.horizontal(|ui| {
                        ui.allocate_ui_with_layout(egui::vec2(EDITOR_WIDTH - 76., 28.), egui::Layout::left_to_right(Align::Center), |ui| {
                            ui.add(egui::Label::new(RichText::new(spec.title()).strong()).truncate());
                        });
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 2.;
                            remove = island_icon(ui, "stats-editor-remove", IslandIcon::Trash, t("stats.remove"), true, false).clicked();
                            done = island_icon(ui, "stats-editor-done", IslandIcon::Check, t("filter.done"), true, false).clicked();
                        });
                    });

                    // Show: the field along the chart.
                    editor_row(ui, t("stats.editor.field"), |ui| {
                        let fields: Vec<(String, String)> = charts::chart_fields().into_iter().map(|field| (field.to_owned(), field_label(field))).collect();
                        if crate::dialogs::dropdown_of(ui, "stats-editor-field", &mut spec.field, &fields, control) {
                            // Groups belong to the field they were made for.
                            spec.groups = Groups::Automatic;
                            editor.edges.clear();
                            editor.step.clear();
                        }
                    });
                    // Unit: a focal length on the 35 mm scale, or as recorded.
                    if spec.has_focal_length() {
                        editor_row(ui, t("stats.editor.unit"), |ui| {
                            let segments = [
                                Segment { key: "stats-editor-equivalent", icon: None, label: t("stats.unit.equivalent"), hint: Some(t("stats.unit.equivalent_hint").into()) },
                                Segment { key: "stats-editor-recorded", icon: None, label: t("stats.unit.recorded"), hint: Some(t("stats.unit.recorded_hint").into()) },
                            ];
                            if let Some(clicked) = editor_switch(ui, &segments, Some(usize::from(spec.recorded))) {
                                spec.recorded = clicked == 1;
                            }
                        });
                    }
                    // As: the ways to draw this field, where there is more than one.
                    let kinds = charts::kinds_for(&spec.field);
                    if kinds.len() > 1 {
                        editor_row(ui, t("stats.editor.kind"), |ui| {
                            let keys: Vec<String> = (0..kinds.len()).map(|i| format!("stats-editor-kind-{i}")).collect();
                            let segments: Vec<Segment> =
                                kinds.iter().zip(&keys).map(|(kind, key)| Segment { key, icon: None, label: charts::kind_label(*kind), hint: None }).collect();
                            if let Some(clicked) = editor_switch(ui, &segments, kinds.iter().position(|kind| *kind == spec.kind)) {
                                spec.kind = kinds[clicked];
                            }
                        });
                    }
                    // Step: what a bar of a timeline covers. The same list as
                    // in the card's header; six steps are too many for a switch.
                    if spec.kind == ChartKind::Timeline {
                        editor_row(ui, t("stats.editor.step"), |ui| {
                            let steps = step_choices(&spec, drawn_step);
                            crate::dialogs::dropdown_of(ui, "stats-editor-step", &mut spec.every, &steps, control);
                        });
                    }
                    // A typical year, week or day.
                    if spec.kind == ChartKind::Typical {
                        editor_row(ui, t("stats.editor.cycle"), |ui| {
                            let choices = [
                                (Cycle::Year, "stats-editor-cycle-year", t("stats.step.year"), t("stats.typical.year_hint")),
                                (Cycle::Week, "stats-editor-cycle-week", t("stats.step.week"), t("stats.typical.week_hint")),
                                (Cycle::Day, "stats-editor-cycle-day", t("stats.step.day"), t("stats.typical.day_hint")),
                            ];
                            choice_switch(ui, &mut spec.cycle, &choices);
                        });
                    }
                    // Layout: what the rows and columns of a heatmap are.
                    if spec.kind == ChartKind::Heatmap {
                        editor_row(ui, t("stats.editor.layout"), |ui| {
                            let choices = [
                                (HeatLayout::YearMonth, "stats-editor-layout-year-month", t("stats.layout.year_month"), t("stats.layout.year_month_hint")),
                                (HeatLayout::Calendar, "stats-editor-layout-calendar", t("stats.layout.calendar"), t("stats.layout.calendar_hint")),
                                (HeatLayout::WeekdayHour, "stats-editor-layout-weekday-hour", t("stats.layout.weekday_hour"), t("stats.layout.weekday_hour_hint")),
                            ];
                            choice_switch(ui, &mut spec.layout, &choices);
                        });
                    }
                    let number_fields = |skip: &str| -> Vec<(String, String)> {
                        charts::number_fields().into_iter().filter(|field| *field != skip).map(|field| (field.to_owned(), field_label(field))).collect()
                    };
                    if spec.kind == ChartKind::Scatter {
                        editor_row(ui, t("stats.editor.against"), |ui| {
                            let fields = number_fields(&spec.field);
                            crate::dialogs::dropdown_of(ui, "stats-editor-against", &mut spec.value_field, &fields, control);
                        });
                    }
                    // Groups: how a chart of numbers forms its bars.
                    if spec.has_groups() {
                        let field = spec.counted_field().to_owned();
                        editor_row(ui, t("stats.editor.groups"), |ui| {
                            let choices = [
                                (Groups::Automatic, "stats-editor-groups-automatic", t("stats.groups.automatic"), t("stats.groups.automatic_hint")),
                                (Groups::Each, "stats-editor-groups-each", t("stats.groups.each"), t("stats.groups.each_hint")),
                                (Groups::Steps, "stats-editor-groups-steps", t("stats.groups.steps"), t("stats.groups.steps_hint")),
                                (Groups::Own, "stats-editor-groups-own", t("stats.groups.own"), t("stats.groups.own_hint")),
                            ];
                            let segments: Vec<Segment> =
                                choices.iter().map(|(_, key, label, hint)| Segment { key, icon: None, label, hint: Some((*hint).into()) }).collect();
                            let chosen = choices.iter().position(|(groups, ..)| *groups == spec.groups);
                            if let Some(clicked) = editor_switch(ui, &segments, chosen) {
                                spec.groups = choices[clicked].0;
                                match spec.groups {
                                    Groups::Own => {
                                        // Own edges start from the ones in use.
                                        if editor.edges.trim().is_empty() {
                                            let scale = charts::scale_edges(&field);
                                            editor.edges = charts::edges_text(&field, if scale.is_empty() { &shown_edges } else { &scale });
                                        }
                                        spec.edges = charts::parse_edges(&field, &editor.edges, decimal_comma);
                                    }
                                    Groups::Steps => spec.step = step_width(&field, &editor.step),
                                    Groups::Automatic | Groups::Each => {}
                                }
                            }
                        });
                        match spec.groups {
                            Groups::Steps => editor_row(ui, "", |ui| {
                                let typed = ui.add(
                                    text_field(&mut editor.step)
                                        .id(Id::unique("stats-editor-step"))
                                        .hint_text(t("stats.groups.step_field"))
                                        .desired_width(control - 8.),
                                );
                                if typed.changed() {
                                    spec.step = step_width(&field, &editor.step);
                                }
                            }),
                            Groups::Own => {
                                editor_row(ui, "", |ui| {
                                    let typed = ui.add(
                                        text_field(&mut editor.edges)
                                            .id(Id::unique("stats-editor-edges"))
                                            .hint_text(t("stats.groups.edges_field"))
                                            .desired_width(control - 8.),
                                    );
                                    if typed.changed() {
                                        spec.edges = charts::parse_edges(&field, &editor.edges, decimal_comma);
                                    }
                                });
                                // Under the field, in a column of the field's width, so that it wraps.
                                ui.horizontal_top(|ui| {
                                    ui.add_space(EDITOR_LABEL + ui.spacing().item_spacing.x);
                                    ui.allocate_ui_with_layout(egui::vec2(control, 10.), egui::Layout::top_down(Align::Min), |ui| {
                                        ui.set_max_width(control);
                                        ui.add(egui::Label::new(RichText::new(t("stats.groups.edges_note")).size(theme::SMALL).color(pal().muted)).wrap());
                                    });
                                });
                            }
                            Groups::Automatic | Groups::Each => {}
                        }
                    }
                    // Bar height: how many photos, or a number field measured per bar.
                    if matches!(spec.kind, ChartKind::Bars | ChartKind::Timeline | ChartKind::Typical) {
                        editor_row(ui, t("stats.editor.measure"), |ui| {
                            let measures: Vec<(Measure, String)> = [Measure::Count, Measure::Average, Measure::Minimum, Measure::Maximum]
                                .into_iter()
                                .map(|measure| (measure, charts::measure_label(measure).to_owned()))
                                .collect();
                            let measured = spec.measure != Measure::Count;
                            let width = if measured { (control - 8.) / 2. } else { control };
                            crate::dialogs::dropdown_of(ui, "stats-editor-measure", &mut spec.measure, &measures, width);
                            if measured {
                                let fields = number_fields("");
                                crate::dialogs::dropdown_of(ui, "stats-editor-measured", &mut spec.value_field, &fields, width);
                            }
                        });
                    }
                    editor_row(ui, t("stats.editor.name"), |ui| {
                        let automatic = ChartSpec { title: String::new(), ..spec.clone() }.title();
                        ui.add(text_field(&mut spec.title).id(Id::unique("stats-editor-name")).hint_text(automatic).desired_width(control - 8.));
                    });
                });
            });
        if remove {
            charts.remove(editor.index);
            self.set_charts(charts);
            return;
        }
        if spec != original {
            spec.normalize();
            charts[editor.index] = spec;
            self.settings.preferences.charts = Some(charts);
            self.stats.cache = None;
            editor.changed = true;
        }
        let dismissed = dismissed(ctx, area.response.rect, &mut editor.rect, dropdown_open);
        if done || dismissed {
            if editor.changed {
                self.save_settings();
            }
        } else {
            self.stats.editor = Some(editor);
        }
    }
    pub(super) fn stats_editor_open(&self) -> bool {
        self.stats.editor.is_some() || self.stats.crop.is_some()
    }
}

/// For the tests that drive the page.
#[cfg(test)]
impl PhotoApp {
    /// The chart whose editor is open, and where the editor's panel is.
    pub(super) fn chart_editor_state(&self) -> Option<(usize, Option<Rect>)> {
        self.stats.editor.as_ref().map(|editor| (editor.index, editor.rect))
    }
    /// Where each chart's card was drawn in the last frame.
    pub(super) fn chart_cards(&self) -> &[Rect] {
        &self.stats.cards
    }
}

enum StatsAction {
    Add,
    Edit(usize),
    Remove(usize),
    Defaults,
    Filter(Vec<Rule>),
    /// A focal length chart counts the recorded value (true) or the 35 mm equivalent.
    Recorded(usize, bool),
    /// Open the list of cameras without a 35 mm equivalent, below this point.
    CropFactors(Pos2),
    /// A timeline takes this step.
    Step(usize, TimeStep),
    /// A grid of years starts this many years after the latest.
    Page(usize, usize),
}

/// The steps of a timeline, in the order they are offered.
const TIME_STEPS: [TimeStep; 6] = [TimeStep::Automatic, TimeStep::Year, TimeStep::Month, TimeStep::Week, TimeStep::Day, TimeStep::Hour];

/// The steps of a timeline as its dropdown lists them. Automatic names
/// the step it picked: "Auto · Month".
fn step_choices(spec: &ChartSpec, drawn: Option<TimeStep>) -> Vec<(TimeStep, String)> {
    TIME_STEPS
        .iter()
        .map(|step| match drawn {
            Some(drawn) if *step == TimeStep::Automatic && spec.every == TimeStep::Automatic => {
                (*step, format!("{} · {}", charts::step_label(*step), charts::step_label(drawn)))
            }
            _ => (*step, charts::step_label(*step).to_owned()),
        })
        .collect()
}

/// A segmented switch over `choices` (value, key, label, hint, the hint
/// empty for none) that sets `value` to the one clicked.
fn choice_switch<T: Copy + PartialEq>(ui: &mut egui::Ui, value: &mut T, choices: &[(T, &str, &str, &str)]) {
    let segments: Vec<Segment> =
        choices.iter().map(|(_, key, label, hint)| Segment { key, icon: None, label, hint: (!hint.is_empty()).then(|| (*hint).to_owned()) }).collect();
    if let Some(clicked) = editor_switch(ui, &segments, choices.iter().position(|(choice, ..)| choice == value)) {
        *value = choices[clicked].0;
    }
}
/// A segmented switch in a row of the chart editor. Its choices stand closer
/// together where the letters of the system are too wide for the row, which
/// would make the panel wider, and on Windows still does.
fn editor_switch(ui: &mut egui::Ui, segments: &[Segment], chosen: Option<usize>) -> Option<usize> {
    if cfg!(not(windows)) {
        let chips: f32 = segments.iter().map(|segment| chip_width(ui, segment.label, false, false, 160.)).sum();
        // The switch has two points at its ends, and egui two gaps after a choice.
        let gap = (ui.available_width() - 4. - chips) / (2 * segments.len()) as f32;
        let usual = ui.spacing().item_spacing.x;
        ui.spacing_mut().item_spacing.x = gap.floor().max(2.).min(usual);
    }
    segmented(ui, segments, chosen, true, pal().well)
}

/// Whether a click elsewhere or Esc closes a panel this frame, as they
/// close the filter's rule editor. `last` is the panel's rect of the frame
/// before, none in its first frame: the click that opened the panel is
/// still down then, and a click can change the panel's size as it lands.
/// A dropdown open as the frame started owns the click and Esc.
fn dismissed(ctx: &Context, panel: Rect, last: &mut Option<Rect>, dropdown_open: bool) -> bool {
    let before = last.replace(panel);
    let clicked_outside = ctx.input(|i| i.pointer.any_click())
        && ctx.input(|i| i.pointer.interact_pos()).is_some_and(|p| !panel.contains(p) && !before.is_some_and(|r| r.contains(p)));
    let escape = !dropdown_open && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    escape || (clicked_outside && before.is_some() && !dropdown_open)
}

/// One row of the chart editor: its name in a column of its own, then its controls.
fn editor_row(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(egui::vec2(EDITOR_LABEL, 28.), egui::Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_width(EDITOR_LABEL);
            ui.label(RichText::new(label).color(pal().muted));
        });
        add(ui);
    });
}

/// The width of a step as typed: a number above zero, else none (0).
fn step_width(field: &str, text: &str) -> f64 {
    parse_number(field, text).filter(|step| step.is_finite() && *step > 0.).unwrap_or(0.)
}

/// A crop factor as it is written: "1.5", "5.62", with the decimal mark in use.
fn factor_text(factor: f64) -> String {
    let text = format!("{factor:.2}");
    lang::decimal(text.trim_end_matches('0').trim_end_matches('.'))
}

/// A bar's value as written beside it: photos, or the measured field.
fn value_text(bar: &Bar, spec: &ChartSpec) -> String {
    match spec.measure {
        Measure::Count => lang::count(bar.count),
        _ => charts::axis_label(&spec.value_field, bar.value),
    }
}
fn tooltip(bar: &Bar, spec: &ChartSpec) -> String {
    let mut text = format!("{}\n{}", bar.detail.as_deref().unwrap_or(&bar.label), tn("filter.photos", bar.count));
    if spec.measure != Measure::Count {
        text = format!("{text} · {}: {}", charts::measure_label(spec.measure), value_text(bar, spec));
    }
    if !bar.rules.is_empty() {
        text = format!("{text}\n{}", t("stats.click_to_filter"));
    }
    text
}

/// Category bars across: the label on the left, the bar, and its value.
fn across(ui: &mut egui::Ui, rect: Rect, id: Id, bars: &[Bar], spec: &ChartSpec) -> Option<Vec<Rule>> {
    let max = bars.iter().map(|b| b.value).fold(0., f64::max).max(1e-9);
    let row = (rect.height() / bars.len().max(1) as f32).min(22.);
    let label_width = (rect.width() * 0.38).min(200.);
    let value_width = 54.;
    let mut picked = None;
    let painter = ui.painter_at(rect);
    for (i, bar) in bars.iter().enumerate() {
        let row_rect = Rect::from_min_size(rect.min + egui::vec2(0., i as f32 * row), egui::vec2(rect.width(), row));
        let response = ui.interact(row_rect, id.with(i), if bar.rules.is_empty() { Sense::hover() } else { Sense::click() });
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
            picked = Some(bar.rules.clone());
        }
    }
    picked
}

/// Bars along an ordered axis (numbers, time), with a few labels under them.
fn upright(ui: &mut egui::Ui, rect: Rect, id: Id, bars: &[Bar], spec: &ChartSpec) -> Option<Vec<Rule>> {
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
        let response = ui.interact(column, id.with(i), if bar.rules.is_empty() { Sense::hover() } else { Sense::click() });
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
            picked = Some(bar.rules.clone());
        }
    }
    // As many labels as fit, evenly spread, always including the first:
    // every bar's while the longest has room under its bar.
    let font = FontId::proportional(theme::TINY);
    let longest = bars.iter().map(|bar| painter.layout_no_wrap(bar.label.clone(), font.clone(), pal().muted).size().x).fold(0., f32::max);
    let fit = ((plot.width() / (longest + 14.)).floor() as usize).max(1);
    let step = bars.len().div_ceil(fit).max(1);
    // Groups of numbers that do not all fit their label ("135–200") show
    // the edges between the bars instead, as a histogram does: 135, 200.
    if step > 1 && bars.iter().any(|bar| bar.edge.is_some()) {
        let galleys: Vec<(usize, std::sync::Arc<egui::Galley>)> = bars
            .iter()
            .enumerate()
            .filter_map(|(i, bar)| Some((i, painter.layout_no_wrap(bar.edge.clone()?, font.clone(), pal().muted))))
            .collect();
        let longest = galleys.iter().map(|(_, galley)| galley.size().x).fold(0., f32::max);
        let step = (((longest + 6.) / width).ceil() as usize).max(1);
        for (i, galley) in galleys.into_iter().step_by(step) {
            let x = plot.left() + i as f32 * width;
            let left = (x - galley.size().x / 2.).clamp(plot.left(), plot.right() - galley.size().x);
            painter.galley(egui::pos2(left, plot.bottom() + 5.), galley, pal().muted);
        }
        return picked;
    }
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

/// Grids of cells, darker where more photos were taken: weekday rows by
/// hour columns, a row of months per year, or a calendar strip per year.
/// Of several grids (the latest year first) the card shows `heat.page` at
/// once, from the grid `offset` on. A cell that a filter rule can say is
/// clicked to filter to its photos.
fn heat_grids(ui: &mut egui::Ui, rect: Rect, id: Id, heat: &Heat, offset: usize, field: &str) -> Option<Vec<Rule>> {
    /// The line of column names under a grid.
    const NAMES: f32 = 18.;
    let painter = ui.painter_at(rect);
    let font = FontId::proportional(theme::TINY);
    let start = offset.min(heat.grids.len().saturating_sub(heat.page));
    let shown = &heat.grids[start..(start + heat.page).min(heat.grids.len())];
    if shown.is_empty() {
        return None;
    }
    let most = heat.most().max(1);
    // Room on the left for the longest row name or grid title.
    let named = shown.iter().flat_map(|grid| grid.rows.iter().chain(std::iter::once(&grid.title)));
    let margin = named.map(|name| painter.layout_no_wrap(name.clone(), font.clone(), pal().muted).size().x).fold(0., f32::max);
    let margin = if margin > 0. { margin + 8. } else { 0. };
    // Column names once, under the last grid, where all grids share them
    // (the months of a row per year); else under each (a calendar's
    // months fall on different weeks every year).
    let shared = shown.windows(2).all(|pair| pair[0].columns == pair[1].columns);
    let lines = if shared { 1 } else { shown.len() };
    // Grids of several rows stand a little apart.
    let gap = if shown.len() > 1 && shown.iter().any(|grid| grid.rows.len() > 1) { 6. } else { 0. };
    let rows: usize = shown.iter().map(|grid| grid.rows.len()).sum();
    let columns = shown.iter().map(|grid| grid.columns.len()).max().unwrap_or(1).max(1);
    let height = ((rect.height() - NAMES * lines as f32 - gap * (shown.len() - 1) as f32) / rows.max(1) as f32).min(28.);
    let cell = egui::vec2((rect.width() - margin) / columns as f32, height);
    let inset = if cell.x < 8. || cell.y < 8. { 0.5 } else { 1. };
    let left = rect.left() + margin;
    let mut picked = None;
    let mut top = rect.top();
    for (g, grid) in shown.iter().enumerate() {
        let tall = grid.rows.len() as f32 * cell.y;
        if !grid.title.is_empty() {
            painter.text(egui::pos2(rect.left(), top + tall / 2.), egui::Align2::LEFT_CENTER, &grid.title, font.clone(), pal().muted);
        }
        for (r, row) in grid.cells.iter().enumerate() {
            if let Some(name) = grid.rows.get(r).filter(|name| !name.is_empty()) {
                painter.text(egui::pos2(rect.left(), top + (r as f32 + 0.5) * cell.y), egui::Align2::LEFT_CENTER, name, font.clone(), pal().muted);
            }
            for (c, slot) in row.iter().enumerate() {
                let Some(found) = slot else {
                    continue;
                };
                let at = Rect::from_min_size(egui::pos2(left + c as f32 * cell.x, top + r as f32 * cell.y), cell).shrink(inset);
                let strength = (found.count as f32 / most as f32).sqrt();
                let fill = if found.count == 0 { pal().tint(6) } else { pal().accent_tint((40. + 215. * strength) as u8) };
                painter.rect_filled(at, 2., fill);
                // An empty cell has no photos to filter to.
                let rules = if found.count > 0 { found.span.rules(field) } else { Vec::new() };
                let response = ui.interact(at, id.with((start + g, r, c)), if rules.is_empty() { Sense::hover() } else { Sense::click() });
                if !response.hovered() {
                    continue;
                }
                painter.rect_stroke(at, 2., Stroke::new(1.0_f32, pal().text_strong), egui::StrokeKind::Inside);
                let mut said = format!("{}\n{}", found.span.text(), tn("filter.photos", found.count));
                if !rules.is_empty() {
                    said = format!("{said}\n{}", t("stats.click_to_filter"));
                }
                if response.on_hover_text(said).clicked() {
                    picked = Some(rules);
                }
            }
        }
        top += tall;
        if !shared || g + 1 == shown.len() {
            // Names under every column are centred; a few among many
            // (06:00, a month over its first week) start at their column.
            let all = grid.columns.iter().all(|name| !name.is_empty());
            for (c, name) in grid.columns.iter().enumerate().filter(|(_, name)| !name.is_empty()) {
                let (x, align) = if all { (left + (c as f32 + 0.5) * cell.x, egui::Align2::CENTER_TOP) } else { (left + c as f32 * cell.x, egui::Align2::LEFT_TOP) };
                painter.text(egui::pos2(x, top + 3.), align, name, font.clone(), pal().muted);
            }
            top += NAMES;
        }
        top += gap;
    }
    picked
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
