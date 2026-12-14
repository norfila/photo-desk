//! The statistics view's charts: what a chart shows (a `ChartSpec`, saved
//! with the preferences and independent of the interface language) and the
//! numbers it draws, counted over the photos the filter shows.
//!
//! Every bar knows the filter rule that selects its photos, so clicking a bar
//! narrows the folder to it.

use crate::filters::{
    Equivalent, Kind, Photo, Rule, equivalent_focal, field_kind, field_label, flag_label, format_key, format_label,
    metadata_value, number_text, parse_number, text_values, value_label,
};
use crate::lang::{self, t, tf};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

mod time;
pub use time::Heat;
#[cfg(test)]
use time::{Cell, Span};

/// How a chart draws its field.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChartKind {
    /// One bar per value (text, choices, ratings) or per number or range.
    #[default]
    Bars,
    /// Photos over time, at a step (`ChartSpec::every`).
    Timeline,
    /// A typical year, week or day (`ChartSpec::cycle`): the photos of all
    /// years summed by month, by weekday or by hour.
    Typical,
    /// A grid of cells (`ChartSpec::layout`): weekday × hour, a row of
    /// months per year, or a calendar.
    Heatmap,
    /// One dot per photo, a number field against another.
    Scatter,
}

/// What each bar measures.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Measure {
    #[default]
    Count,
    Average,
    Minimum,
    Maximum,
}

/// How a chart of numbers forms its bars.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Groups {
    /// By the field's own scale (`scale`), or a bar each for a few values
    /// and round steps for many.
    #[default]
    Automatic,
    /// A bar for each value.
    Each,
    /// Steps of one width (`ChartSpec::step`).
    Steps,
    /// Between edges of the user's own (`ChartSpec::edges`).
    Own,
}

/// The step of a timeline.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimeStep {
    /// Hours, days, months or years, as the dates span.
    #[default]
    Automatic,
    Year,
    Month,
    /// Monday to Sunday.
    Week,
    Day,
    Hour,
}

/// What a typical chart sums over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cycle {
    /// The months of the year.
    #[default]
    Year,
    /// The days of the week.
    Week,
    /// The hours of the day.
    Day,
}

/// How a heatmap lays out its cells.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HeatLayout {
    /// Weekday rows by hour columns: when photos are taken.
    #[default]
    WeekdayHour,
    /// A row per year, a column per month.
    YearMonth,
    /// A strip per year, a cell per day, weeks as columns.
    Calendar,
}

/// As many charts as a page keeps.
pub const MAX_CHARTS: usize = 32;
/// More bars than this say nothing: a choice of groups that would give
/// more is replaced by the automatic groups, and the card says so.
const MAX_BARS: usize = 120;
const MAX_EDGES: usize = 40;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChartSpec {
    pub kind: ChartKind,
    /// The field along the chart: a value per bar, the dates of a timeline,
    /// or the horizontal axis of a scatter chart.
    pub field: String,
    pub measure: Measure,
    /// The number field measured (average, minimum, maximum), or the
    /// vertical axis of a scatter chart.
    pub value_field: String,
    /// A name of the user's own; the chart is named after its fields otherwise.
    pub title: String,
    /// Focal lengths as the files record them. Otherwise a chart of the
    /// focal length counts the 35 mm equivalent, so that cameras with
    /// different sensors stand on one scale.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub recorded: bool,
    /// How a bar chart of numbers is grouped.
    #[serde(skip_serializing_if = "is_automatic")]
    pub groups: Groups,
    /// The width of a step, for `Groups::Steps`: in the field's unit
    /// (mm, seconds), 0 while none is given.
    #[serde(skip_serializing_if = "is_zero")]
    pub step: f64,
    /// The edges between the groups, for `Groups::Own`, in ascending order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub edges: Vec<f64>,
    /// The step of a timeline.
    #[serde(skip_serializing_if = "is_default")]
    pub every: TimeStep,
    /// What a typical chart sums over.
    #[serde(skip_serializing_if = "is_default")]
    pub cycle: Cycle,
    /// How a heatmap lays out its cells.
    #[serde(skip_serializing_if = "is_default")]
    pub layout: HeatLayout,
}
fn is_automatic(groups: &Groups) -> bool {
    *groups == Groups::Automatic
}
fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}
fn is_zero(value: &f64) -> bool {
    *value == 0.
}

/// The field a chart of `field` reads: the focal length is counted as its
/// 35 mm equivalent unless the chart asks for the recorded one.
fn counted(field: &str, recorded: bool) -> &str {
    if field == "focal_length" && !recorded { "focal_length_35mm" } else { field }
}

impl ChartSpec {
    pub fn new(kind: ChartKind, field: &str) -> Self {
        Self { kind, field: field.into(), ..Self::default() }
    }
    /// The charts a new user starts with.
    pub fn defaults() -> Vec<Self> {
        vec![
            Self::new(ChartKind::Timeline, "captured_at"),
            Self::new(ChartKind::Bars, "lens"),
            Self::new(ChartKind::Bars, "focal_length"),
            Self::new(ChartKind::Bars, "rating"),
            Self::new(ChartKind::Bars, "iso"),
            Self::new(ChartKind::Heatmap, "captured_at"),
        ]
    }
    /// The field along the chart, as it is counted and filtered.
    pub fn counted_field(&self) -> &str {
        counted(&self.field, self.recorded)
    }
    /// The measured field (or a scatter chart's vertical axis), likewise.
    pub fn counted_value_field(&self) -> &str {
        counted(&self.value_field, self.recorded)
    }
    /// Whether the chart reads its second field: a measure, or a scatter
    /// chart's vertical axis.
    fn reads_value_field(&self) -> bool {
        self.kind == ChartKind::Scatter || (self.measure != Measure::Count && self.kind != ChartKind::Heatmap)
    }
    /// Whether the chart draws focal lengths as 35 mm equivalent.
    pub fn uses_equivalent(&self) -> bool {
        self.counted_field() == "focal_length_35mm" || (self.reads_value_field() && self.counted_value_field() == "focal_length_35mm")
    }
    /// Whether the chart is about the focal length, which can be counted
    /// as 35 mm equivalent or as recorded.
    pub fn has_focal_length(&self) -> bool {
        self.field == "focal_length" || (self.reads_value_field() && self.value_field == "focal_length")
    }
    pub fn title(&self) -> String {
        if !self.title.trim().is_empty() {
            return self.title.trim().to_owned();
        }
        let field = field_label(&self.field);
        match (self.kind, self.measure) {
            (ChartKind::Scatter, _) => tf(
                "stats.chart.scatter",
                &[("x", &field), ("y", &field_label(&self.value_field))],
            ),
            (ChartKind::Heatmap, _) => match self.layout {
                HeatLayout::WeekdayHour => t("stats.chart.heatmap").into(),
                HeatLayout::YearMonth => t("stats.chart.year_month").into(),
                HeatLayout::Calendar => t("stats.chart.calendar").into(),
            },
            (ChartKind::Timeline, Measure::Count) => t("stats.chart.timeline").into(),
            (ChartKind::Typical, Measure::Count) => match self.cycle {
                Cycle::Year => t("stats.typical.year").into(),
                Cycle::Week => t("stats.typical.week").into(),
                Cycle::Day => t("stats.typical.day").into(),
            },
            (_, Measure::Count) => field,
            (kind, measure) => {
                // "Average ISO by Lens", "Average ISO by month of the year".
                let by = match (kind, self.cycle) {
                    (ChartKind::Typical, Cycle::Year) => t("stats.typical.year_by").to_owned(),
                    (ChartKind::Typical, Cycle::Week) => t("stats.typical.week_by").to_owned(),
                    (ChartKind::Typical, Cycle::Day) => t("stats.typical.day_by").to_owned(),
                    _ => field,
                };
                tf("stats.chart.measure", &[("measure", measure_label(measure)), ("value", &field_label(&self.value_field)), ("field", &by)])
            }
        }
    }
    /// A spec whose fields fit its kind: what the editor may produce.
    /// Whether the chart is bars over a number field, which can be grouped.
    pub fn has_groups(&self) -> bool {
        self.kind == ChartKind::Bars && field_kind(&self.field) == Kind::Number
    }
    /// Makes the parts of a chart fit each other after any of them changed
    /// (in the editor, or in a settings file from elsewhere): a way to draw
    /// that the field allows, a number field to measure, and no settings
    /// left over that the chart does not use.
    pub fn normalize(&mut self) {
        let kinds = kinds_for(&self.field);
        if !kinds.contains(&self.kind) {
            self.kind = kinds.first().copied().unwrap_or_default();
        }
        if self.reads_value_field() {
            let numbers = number_fields();
            let taken = if self.kind == ChartKind::Scatter { self.field.as_str() } else { "" };
            if !numbers.contains(&self.value_field.as_str()) || self.value_field == taken {
                self.value_field = numbers.iter().find(|field| **field != taken).map(|field| (*field).to_owned()).unwrap_or_default();
            }
        } else {
            self.value_field.clear();
        }
        if !self.has_focal_length() {
            self.recorded = false;
        }
        if !self.has_groups() {
            self.groups = Groups::Automatic;
        }
        if self.groups != Groups::Steps || !(self.step.is_finite() && self.step > 0.) {
            self.step = 0.;
        }
        if self.kind != ChartKind::Timeline {
            self.every = TimeStep::Automatic;
        }
        if self.kind != ChartKind::Typical {
            self.cycle = Cycle::default();
        }
        if self.kind != ChartKind::Heatmap {
            self.layout = HeatLayout::default();
        }
        if self.groups == Groups::Own {
            self.edges.retain(|edge| edge.is_finite());
            self.edges.sort_by(f64::total_cmp);
            self.edges.dedup();
            self.edges.truncate(MAX_EDGES);
        } else {
            self.edges.clear();
        }
    }
    pub fn is_valid(&self) -> bool {
        let kind = field_kind(&self.field);
        let number = |field: &str| field_kind(field) == Kind::Number;
        let measured = self.measure == Measure::Count || number(&self.value_field);
        match self.kind {
            ChartKind::Bars => kind != Kind::Location && kind != Kind::Date && measured,
            ChartKind::Timeline | ChartKind::Typical => kind == Kind::Date && measured,
            ChartKind::Heatmap => kind == Kind::Date,
            ChartKind::Scatter => number(&self.field) && number(&self.value_field),
        }
    }
}

pub fn step_label(step: TimeStep) -> &'static str {
    match step {
        TimeStep::Automatic => t("stats.step.automatic"),
        TimeStep::Year => t("stats.step.year"),
        TimeStep::Month => t("stats.step.month"),
        TimeStep::Week => t("stats.step.week"),
        TimeStep::Day => t("stats.step.day"),
        TimeStep::Hour => t("stats.step.hour"),
    }
}
/// A step in a sentence: "by week".
pub fn step_by(step: TimeStep) -> &'static str {
    match step {
        TimeStep::Automatic => t("stats.step.automatic"),
        TimeStep::Year => t("stats.by.year"),
        TimeStep::Month => t("stats.by.month"),
        TimeStep::Week => t("stats.by.week"),
        TimeStep::Day => t("stats.by.day"),
        TimeStep::Hour => t("stats.by.hour"),
    }
}

pub fn measure_label(measure: Measure) -> &'static str {
    match measure {
        Measure::Count => t("stats.measure.count"),
        Measure::Average => t("stats.measure.average"),
        Measure::Minimum => t("stats.measure.minimum"),
        Measure::Maximum => t("stats.measure.maximum"),
    }
}

/// The chart kinds that suit a field.
pub fn kinds_for(field: &str) -> &'static [ChartKind] {
    match field_kind(field) {
        Kind::Date => &[ChartKind::Timeline, ChartKind::Typical, ChartKind::Heatmap],
        Kind::Number => &[ChartKind::Bars, ChartKind::Scatter],
        Kind::Location => &[],
        _ => &[ChartKind::Bars],
    }
}
pub fn kind_label(kind: ChartKind) -> &'static str {
    match kind {
        ChartKind::Bars => t("stats.kind.bars"),
        ChartKind::Timeline => t("stats.kind.timeline"),
        ChartKind::Typical => t("stats.kind.typical"),
        ChartKind::Heatmap => t("stats.kind.heatmap"),
        ChartKind::Scatter => t("stats.kind.scatter"),
    }
}

/// One bar: its label, its height, how many photos it stands for, and the
/// rules that together select them (none where no rule can say it, e.g. an
/// hour). A group of numbers takes two: from its lower edge, and below its
/// upper one.
#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    pub label: String,
    pub value: f64,
    pub count: usize,
    pub rules: Vec<Rule>,
    /// The bar in words, where the label is short: "24 mm up to 35 mm".
    pub detail: Option<String>,
    /// For a group of numbers, the edge it starts at ("24"): what the axis
    /// shows between the bars where the groups' own labels have no room.
    pub edge: Option<String>,
}
impl Bar {
    fn new(label: String, tally: &Tally, measure: Measure, rules: Vec<Rule>) -> Self {
        Self { label, value: tally.value(measure), count: tally.count, rules, detail: None, edge: None }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ChartData {
    /// Category bars, drawn across (long labels read best beside the bar).
    Across(Vec<Bar>),
    /// Bars along an ordered axis: numbers and time, drawn upright.
    Upright(Vec<Bar>),
    /// Grids of cells: weekday × hour, months per year, or a calendar.
    Heatmap(Heat),
    /// x, y pairs.
    Scatter(Vec<(f64, f64)>),
}
impl ChartData {
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Across(bars) | Self::Upright(bars) => bars.iter().all(|b| b.count == 0),
            Self::Heatmap(heat) => heat.is_empty(),
            Self::Scatter(points) => points.is_empty(),
        }
    }
}

/// Most categories a bar chart lists; the rest are summed into "Other".
const MOST_BARS: usize = 12;
/// Up to this many distinct numbers, each gets its own bar (50 mm, f/2.8);
/// more are grouped.
const DISTINCT_NUMBERS: usize = 16;

/// Where the groups of a number chart start, for the fields photographers
/// have a scale for: focal length classes, full stops of ISO and aperture,
/// every second stop of the shutter speed.
fn scale(field: &str) -> Option<&'static [f64]> {
    Some(match field {
        "focal_length" | "focal_length_35mm" => &[16., 24., 35., 50., 85., 135., 200., 400., 600.],
        "iso" => &[100., 200., 400., 800., 1600., 3200., 6400., 12800., 25600., 51200.],
        "aperture" => &[1., 1.4, 2., 2.8, 4., 5.6, 8., 11., 16., 22.],
        "exposure" => &[1. / 4000., 1. / 1000., 1. / 250., 1. / 60., 1. / 15., 1. / 4., 1., 4.],
        _ => return None,
    })
}
/// Round steps (1, 2, 5, 10, 20 …) that cut `low..=high` into about ten
/// groups, for number fields without a scale of their own.
fn round_steps(low: f64, high: f64) -> Vec<f64> {
    let raw = ((high - low) / 10.).max(f64::MIN_POSITIVE);
    let power = 10f64.powf(raw.log10().floor());
    let step = [1., 2., 5., 10.].into_iter().map(|s| s * power).find(|s| *s >= raw).unwrap_or(raw);
    multiples(low, high, step, MAX_EDGES)
}
/// The multiples of `step` from the one at or under `low` to the first
/// above `high`, at most `limit` of them.
fn multiples(low: f64, high: f64, step: f64, limit: usize) -> Vec<f64> {
    let mut edges = Vec::new();
    let mut index = (low / step).floor();
    while edges.len() < limit {
        // A multiple of the step, not a running sum: sums drift (0.1 + 0.2).
        edges.push(index * step);
        if index * step > high {
            break;
        }
        index += 1.;
    }
    edges
}

/// The edges of a field's own scale as they are typed: where the editor's
/// own edges start from. Empty for a field without a scale.
pub fn scale_edges(field: &str) -> Vec<f64> {
    scale(field).map(<[f64]>::to_vec).unwrap_or_default()
}
/// Edges as text to change: "16, 24, 35", or "1,4; 2; 2,8" where the
/// decimal mark in use is a comma.
pub fn edges_text(field: &str, edges: &[f64]) -> String {
    let written: Vec<String> = edges.iter().map(|edge| edge_label(field, &round_bound(field, *edge))).collect();
    let separator = if written.iter().any(|edge| edge.contains(',')) { "; " } else { ", " };
    written.join(separator)
}
/// The width of a step as text to change.
pub fn step_text(field: &str, step: f64) -> String {
    if step > 0. { edge_label(field, &round_bound(field, step)) } else { String::new() }
}
/// The edges typed into the editor, in ascending order. Semicolons and
/// spaces separate them. So does a comma, unless it is the decimal mark
/// in use and stands once inside a number: "1,4 2 2,8".
pub fn parse_edges(field: &str, text: &str, decimal_comma: bool) -> Vec<f64> {
    let mut edges: Vec<f64> = text
        .split(|c: char| c == ';' || c.is_whitespace())
        .flat_map(|token| {
            let token = token.trim_matches(',');
            let decimal = decimal_comma && token.matches(',').count() == 1;
            if decimal { vec![token] } else { token.split(',').collect() }
        })
        .filter(|token| !token.is_empty() && !token.eq_ignore_ascii_case("mm") && *token != "s")
        .filter_map(|token| parse_number(field, token))
        .filter(|edge| edge.is_finite())
        .collect();
    edges.sort_by(f64::total_cmp);
    edges.dedup();
    edges.truncate(MAX_EDGES);
    edges
}

/// The value of `field` for a photo, as the filter reads it.
fn raw_value<'a>(photo: &Photo<'a>, field: &str) -> Option<String> {
    match field {
        "rating" => Some(photo.rating.to_string()),
        "flag" => Some(photo.flag.to_owned()),
        "type" => Some(format_key(photo.path)),
        "filename" => photo.path.file_name().map(|n| n.to_string_lossy().into_owned()),
        _ => photo.metadata.and_then(|m| metadata_value(m, field)).map(|v| v.into_owned()),
    }
}
fn number(photo: &Photo, field: &str) -> Option<f64> {
    raw_value(photo, field).and_then(|raw| parse_number(field, &raw))
}

/// Gather the measured values of one bar into its height.
#[derive(Default)]
struct Tally {
    count: usize,
    sum: f64,
    measured: usize,
    min: f64,
    max: f64,
}
impl Tally {
    fn add(&mut self, value: Option<f64>) {
        self.count += 1;
        if let Some(v) = value {
            if self.measured == 0 {
                self.min = v;
                self.max = v;
            }
            self.measured += 1;
            self.sum += v;
            self.min = self.min.min(v);
            self.max = self.max.max(v);
        }
    }
    fn value(&self, measure: Measure) -> f64 {
        match measure {
            Measure::Count => self.count as f64,
            _ if self.measured == 0 => 0.,
            Measure::Average => self.sum / self.measured as f64,
            Measure::Minimum => self.min,
            Measure::Maximum => self.max,
        }
    }
}

/// A chart's numbers, and what it has to say about focal lengths it could
/// not put on the 35 mm scale.
#[derive(Clone, Debug, PartialEq)]
pub struct Counted {
    pub data: ChartData,
    /// Photos with a focal length but no 35 mm equivalent: left out.
    pub unknown: usize,
    /// Photos whose equivalent comes from their camera's crop factor.
    pub by_factor: usize,
    /// Why the chart shows automatic groups, or a coarser step of time,
    /// instead of the chosen ones.
    pub fallback: Option<Fallback>,
    /// The step a timeline is drawn at: the one Automatic picked, or the
    /// coarser one a step with too many bars gave way to.
    pub step: Option<TimeStep>,
}
/// Why a chart's choice of groups could not be drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fallback {
    /// A bar for each value would be more bars than can be read.
    TooManyValues,
    /// Even steps, but no width given yet.
    NoStep,
    /// Steps so fine that they give more bars than can be read.
    StepTooFine,
    /// Own edges, but none given yet.
    NoEdges,
    /// A step of time that would give more bars than can be read: the
    /// next coarser one is drawn (`Counted::step`).
    Coarser,
}
pub fn count(spec: &ChartSpec, photos: &[Photo]) -> Counted {
    let (mut unknown, mut by_factor) = (0, 0);
    if spec.uses_equivalent() {
        for photo in photos {
            match photo.metadata.map(equivalent_focal) {
                Some(Equivalent::Unknown) => unknown += 1,
                Some(Equivalent::ByFactor(_)) => by_factor += 1,
                _ => {}
            }
        }
    }
    let (data, fallback, step) = compute_noted(spec, photos);
    Counted { data, unknown, by_factor, fallback, step }
}

/// A chart's numbers alone, as the tests look at them.
#[cfg(test)]
pub fn compute(spec: &ChartSpec, photos: &[Photo]) -> ChartData {
    compute_noted(spec, photos).0
}
fn compute_noted(spec: &ChartSpec, photos: &[Photo]) -> (ChartData, Option<Fallback>, Option<TimeStep>) {
    let measured = |photo: &Photo| match spec.measure {
        Measure::Count => None,
        _ => number(photo, spec.counted_value_field()),
    };
    let data = match spec.kind {
        ChartKind::Scatter => ChartData::Scatter(
            photos
                .iter()
                .filter_map(|p| Some((number(p, spec.counted_field())?, number(p, spec.counted_value_field())?)))
                .collect(),
        ),
        ChartKind::Heatmap => time::heat(spec, photos),
        ChartKind::Timeline => {
            let (data, step, fallback) = time::timeline(spec, photos, &measured);
            return (data, fallback, step);
        }
        ChartKind::Typical => time::typical(spec, photos, &measured),
        ChartKind::Bars if field_kind(&spec.field) == Kind::Number => {
            let (data, fallback) = numbers(spec, photos, &measured);
            return (data, fallback, None);
        }
        ChartKind::Bars => categories(spec, photos, &measured),
    };
    (data, None, None)
}

fn categories(spec: &ChartSpec, photos: &[Photo], measured: &dyn Fn(&Photo) -> Option<f64>) -> ChartData {
    let field = spec.counted_field();
    // Keyed by the lower-case value; the first spelling seen is shown.
    let mut tallies: HashMap<String, (String, Tally)> = HashMap::new();
    for photo in photos {
        let Some(raw) = raw_value(photo, field) else {
            continue;
        };
        let value = measured(photo);
        let items: Vec<String> = if field == "keywords" {
            raw.split([',', ';']).map(|v| v.trim().to_owned()).filter(|v| !v.is_empty()).collect()
        } else {
            vec![raw]
        };
        for item in items {
            let key = text_values(field, &item).into_iter().next().unwrap_or_default();
            tallies.entry(key).or_insert_with(|| (item.clone(), Tally::default())).1.add(value);
        }
    }
    let rule = |shown: &str| -> Rule {
        match field {
            "rating" => Rule::new("rating", "eq", vec![shown.into()]),
            _ => Rule::new(field, "is", vec![shown.into()]),
        }
    };
    let label = |shown: &str| -> String {
        match field {
            "rating" => match shown.parse::<usize>().unwrap_or(0) {
                0 => t("rating.unrated").into(),
                stars => "★".repeat(stars.min(5)),
            },
            "flag" => flag_label(shown).into(),
            "type" => format_label(shown),
            _ => shown.to_owned(),
        }
    };
    let mut bars: Vec<(String, Bar)> = tallies
        .into_values()
        // A lens or camera none of whose photos has the measured value has no
        // average to show: no bar, instead of one that says 0.
        .filter(|(_, tally)| spec.measure == Measure::Count || tally.measured > 0)
        .map(|(shown, tally)| {
            (shown.clone(), Bar::new(label(&shown), &tally, spec.measure, vec![rule(&shown)]))
        })
        .collect();
    match field {
        // Fixed orders read better than counts here.
        "rating" => bars.sort_by(|a, b| b.0.parse::<u8>().unwrap_or(0).cmp(&a.0.parse::<u8>().unwrap_or(0))),
        "flag" => bars.sort_by_key(|(shown, _)| ["pick", "none", "reject"].iter().position(|f| f == shown)),
        _ => bars.sort_by(|a, b| b.1.value.total_cmp(&a.1.value).then(b.1.count.cmp(&a.1.count)).then(a.0.cmp(&b.0))),
    }
    let mut bars: Vec<Bar> = bars.into_iter().map(|(_, bar)| bar).collect();
    if bars.len() > MOST_BARS {
        // Counts of the rest add up to an "Other" bar; averages do not.
        let rest = bars.split_off(MOST_BARS - 1);
        if spec.measure == Measure::Count {
            let count = rest.iter().map(|b| b.count).sum::<usize>();
            let label = tf("stats.other", &[("count", &lang::count(rest.len()))]);
            bars.push(Bar { label, value: count as f64, count, rules: vec![], detail: None, edge: None });
        }
    }
    ChartData::Across(bars)
}

/// Numbers in groups, as the chart chooses them (`Groups`). Automatically,
/// a field with a scale of its own (`scale`) is always grouped by it, so
/// that the chart keeps its form as the filter changes; other fields get a
/// bar for each distinct number while there are few, and round steps
/// otherwise. A group runs from its lower edge up to, but not including,
/// the next one, and its rules select exactly those photos: a photo at
/// 35 mm is in "35–50" and nowhere else. A choice that cannot be drawn
/// gives the automatic groups, and the reason.
fn numbers(spec: &ChartSpec, photos: &[Photo], measured: &dyn Fn(&Photo) -> Option<f64>) -> (ChartData, Option<Fallback>) {
    let field = spec.counted_field();
    let values: Vec<(f64, String, Option<f64>)> = photos
        .iter()
        .filter_map(|p| {
            let raw = raw_value(p, field)?;
            Some((parse_number(field, &raw)?, number_text(field, &raw), measured(p)))
        })
        .collect();
    if values.is_empty() {
        return (ChartData::Upright(vec![]), None);
    }
    let mut distinct: Vec<f64> = values.iter().map(|v| v.0).collect();
    distinct.sort_by(f64::total_cmp);
    distinct.dedup_by(|a, b| (*a - *b).abs() <= 1e-9 * a.abs().max(1.));
    let (low, high) = (distinct[0], distinct[distinct.len() - 1]);
    // The automatic groups: none for a bar each.
    let automatic = || match scale(field) {
        Some(edges) => Some(edges.to_vec()),
        None if distinct.len() <= DISTINCT_NUMBERS => None,
        None => Some(round_steps(low, high)),
    };
    let (edges, fallback) = match spec.groups {
        Groups::Automatic => (automatic(), None),
        Groups::Each if distinct.len() <= MAX_BARS => (None, None),
        Groups::Each => (Some(scale(field).map_or_else(|| round_steps(low, high), <[f64]>::to_vec)), Some(Fallback::TooManyValues)),
        Groups::Steps if !(spec.step.is_finite() && spec.step > 0.) => (automatic(), Some(Fallback::NoStep)),
        Groups::Steps if (high - low) / spec.step > MAX_BARS as f64 => (automatic(), Some(Fallback::StepTooFine)),
        Groups::Steps => (Some(multiples(low, high, spec.step, MAX_BARS + 2)), None),
        Groups::Own if spec.edges.is_empty() => (automatic(), Some(Fallback::NoEdges)),
        Groups::Own => (Some(spec.edges.clone()), None),
    };
    let Some(edges) = edges else {
        let bars = distinct
            .iter()
            .map(|&number| {
                let mut tally = Tally::default();
                let mut text = String::new();
                for (v, t, m) in &values {
                    if (v - number).abs() <= 1e-9 * number.abs().max(1.) {
                        tally.add(*m);
                        text.clone_from(t);
                    }
                }
                Bar::new(number_label(field, &text), &tally, spec.measure, vec![Rule::new(field, "eq", vec![text])])
            })
            .collect();
        return (ChartData::Upright(bars), fallback);
    };
    // Photos are counted on the edges as the rules will state them: an edge
    // is written with a few digits ("100" for 100.4), and two that come out
    // the same are one.
    let mut edges: Vec<(f64, String)> = edges
        .iter()
        .map(|edge| {
            let text = round_bound(field, *edge);
            (parse_number(field, &text).unwrap_or(*edge), text)
        })
        .collect();
    edges.dedup_by(|a, b| reaches(a.0, b.0) && reaches(b.0, a.0));
    // Group 0 lies under the first edge, group i from edge i - 1 on.
    let mut tallies: Vec<Tally> = (0..=edges.len()).map(|_| Tally::default()).collect();
    for (v, _, m) in &values {
        tallies[edges.iter().take_while(|edge| reaches(*v, edge.0)).count()].add(*m);
    }
    let bound = |index: usize| edges[index].1.clone();
    let rule = |op: &str, value: &str| Rule::new(field, op, vec![value.to_owned()]);
    let mut bars: Vec<Bar> = tallies
        .iter()
        .enumerate()
        .map(|(index, tally)| {
            // Short on the axis ("24–35"), in words with the unit when pointed at.
            let short = |index: usize| edge_label(field, &bound(index));
            let long = |index: usize| number_label(field, &bound(index));
            let (label, detail, rules) = if index == 0 {
                (format!("< {}", short(0)), tf("stats.group.under", &[("value", &long(0))]), vec![rule("lt", &bound(0))])
            } else if index == edges.len() {
                let from = index - 1;
                (format!("{}+", short(from)), tf("stats.group.from", &[("value", &long(from))]), vec![rule("ge", &bound(from))])
            } else {
                let (from, to) = (index - 1, index);
                // An en dash before a minus sign reads as one long stroke.
                let dash = if short(to).starts_with(['-', '−']) { " … " } else { "–" };
                (
                    format!("{}{dash}{}", short(from), short(to)),
                    tf("stats.group.range", &[("from", &long(from)), ("to", &long(to))]),
                    vec![rule("ge", &bound(from)), rule("lt", &bound(to))],
                )
            };
            let edge = (index > 0).then(|| short(index - 1));
            Bar { detail: Some(detail), edge, ..Bar::new(label, tally, spec.measure, rules) }
        })
        .collect();
    // Groups without photos at either end say nothing: a folder without long
    // lenses needs no empty "600 mm and up". Empty ones in between stay, so
    // that a gap shows as a gap.
    trim_empty_ends(&mut bars);
    (ChartData::Upright(bars), fallback)
}
/// Whether `value` has reached `edge`, decided as the filter's "≥" decides it.
fn reaches(value: f64, edge: f64) -> bool {
    value >= edge || (value - edge).abs() <= 1e-6 * value.abs().max(edge.abs()).max(1.)
}
/// A group's edge on the axis, without its unit: the card's title names
/// the field, and nine groups leave no room for nine units.
fn edge_label(field: &str, text: &str) -> String {
    if field == "exposure" { text.to_owned() } else { value_label(field, text) }
}
/// A range edge as a rule would store it: shutter speeds as fractions.
fn round_bound(field: &str, value: f64) -> String {
    if field == "exposure" && value > 0. && value < 1. {
        return format!("1/{:.0}", 1. / value);
    }
    let digits = if value.abs() >= 100. { 0 } else if value.abs() >= 10. { 1 } else { 2 };
    let text = format!("{value:.digits$}");
    if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.').to_owned() } else { text }
}
/// How a number is written on an axis: "50 mm", "f/2.8", "1/250 s", "ISO 400".
pub fn number_label(field: &str, text: &str) -> String {
    let shown = value_label(field, text);
    match field {
        "focal_length" | "focal_length_35mm" => format!("{shown} mm"),
        "aperture" => format!("f/{shown}"),
        "exposure" => format!("{text} s"),
        "iso" => format!("ISO {shown}"),
        "exposure_compensation" => format!("{shown} EV"),
        _ => shown,
    }
}

fn trim_empty_ends(bars: &mut Vec<Bar>) {
    while bars.first().is_some_and(|b| b.count == 0) {
        bars.remove(0);
    }
    while bars.last().is_some_and(|b| b.count == 0) {
        bars.pop();
    }
}
/// A camera whose photos state no 35 mm equivalent: what the crop factor
/// list shows for it.
#[derive(Clone, Debug, PartialEq)]
pub struct CameraGap {
    pub camera: String,
    pub photos: usize,
    /// The usual focal length of those photos (their median), in mm.
    pub focal: f64,
    /// A crop factor worked out from the sensor size the files state. Only a
    /// suggestion: a cropped or resized copy states a sensor that is too
    /// small or too large.
    pub sensor: Option<f64>,
}

/// The crop factor a file's sensor size points to: 36 mm over the sensor's
/// width, which is the image's width over the focal plane resolution.
fn sensor_crop_factor(metadata: &crate::types::Metadata) -> Option<f64> {
    let number = |key: &str| metadata.get(key).and_then(|raw| parse_number(key, raw)).filter(|v| *v > 0.);
    let resolution = metadata.get("EXIF/Photo/FocalPlaneXResolution")?;
    let unit = metadata.get("EXIF/Photo/FocalPlaneResolutionUnit").map_or("", String::as_str);
    let stated = format!("{resolution} {unit}").to_lowercase();
    let millimetres = if stated.contains("inch") {
        25.4
    } else if stated.contains("cm") {
        10.
    } else if stated.contains("mm") {
        1.
    } else {
        return None;
    };
    let per_unit = parse_number("", resolution).filter(|v| *v > 0.)?;
    let pixels = number("EXIF/Photo/PixelXDimension").or_else(|| number("width"))?;
    let width = pixels / per_unit * millimetres;
    (1. ..80.).contains(&width).then(|| 36. / width)
}

fn median(values: &mut [f64]) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    values.get(values.len() / 2).copied()
}

/// The cameras among `photos` whose photos have a focal length but state no
/// 35 mm equivalent, most photos first.
pub fn cameras_without_equivalent(photos: &[Photo]) -> Vec<CameraGap> {
    let mut cameras: HashMap<String, (Vec<f64>, Vec<f64>)> = HashMap::new();
    for metadata in photos.iter().filter_map(|photo| photo.metadata) {
        if !matches!(equivalent_focal(metadata), Equivalent::ByFactor(_) | Equivalent::Unknown) {
            continue;
        }
        let Some(camera) = metadata.get("camera").map(|c| c.trim()).filter(|c| !c.is_empty()) else {
            continue;
        };
        let Some(length) = metadata.get("focal_length").and_then(|raw| parse_number("focal_length", raw)) else {
            continue;
        };
        let (lengths, sensors) = cameras.entry(camera.to_owned()).or_default();
        lengths.push(length);
        sensors.extend(sensor_crop_factor(metadata));
    }
    let mut gaps: Vec<CameraGap> = cameras
        .into_iter()
        .map(|(camera, (mut lengths, mut sensors))| CameraGap {
            camera,
            photos: lengths.len(),
            focal: median(&mut lengths).unwrap_or(0.),
            sensor: median(&mut sensors).map(|factor| (factor * 100.).round() / 100.),
        })
        .collect();
    gaps.sort_by(|a, b| b.photos.cmp(&a.photos).then_with(|| a.camera.cmp(&b.camera)));
    gaps
}

/// A crop factor as typed into the list: the factor itself ("5.6"), or what
/// the lens equals ("28 mm") for a camera whose usual focal length is `focal`.
pub fn parse_crop_factor(text: &str, focal: f64) -> Option<f64> {
    let value = parse_number("focal_length", text).filter(|v| *v > 0.)?;
    let factor = if text.to_lowercase().contains("mm") || value > 15. { value / focal } else { value };
    crate::filters::CROP_FACTOR_RANGE.contains(&factor).then(|| (factor * 1000.).round() / 1000.)
}

/// The fields a chart can show, in the order the filter suggests them:
/// everything but unique texts and the GPS position (that is the map's).
pub fn chart_fields() -> Vec<&'static str> {
    crate::filters::FIELDS
        .iter()
        .map(|(key, _)| *key)
        .filter(|key| !matches!(*key, "filename" | "title" | "description" | "latitude" | "location" | "camera_serial" | "lens_serial"))
        .collect()
}
/// The number fields a chart can measure or plot.
pub fn number_fields() -> Vec<&'static str> {
    chart_fields().into_iter().filter(|f| field_kind(f) == Kind::Number).collect()
}
/// A number on an axis or a bar: "50 mm", "f/2.8", "1/250 s".
pub fn axis_label(field: &str, value: f64) -> String {
    number_label(field, &round_bound(field, value))
}

/// The weekday names, Monday first, in the interface language.
pub fn weekday_names() -> Vec<&'static str> {
    t("calendar.weekdays").split_whitespace().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Metadata;
    use std::path::{Path, PathBuf};

    struct Shot {
        path: PathBuf,
        rating: u8,
        metadata: Metadata,
    }
    fn shot(name: &str, rating: u8, fields: &[(&str, &str)]) -> Shot {
        Shot {
            path: PathBuf::from(name),
            rating,
            metadata: fields.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        }
    }
    fn photos(shots: &[Shot]) -> Vec<Photo<'_>> {
        shots
            .iter()
            .map(|s| Photo { path: Path::new(&s.path), rating: s.rating, flag: "none", metadata: Some(&s.metadata), proposable: false })
            .collect()
    }
    fn bars(data: ChartData) -> Vec<(String, f64, Vec<Rule>)> {
        match data {
            ChartData::Across(b) | ChartData::Upright(b) => b.into_iter().map(|b| (b.label, b.value, b.rules)).collect(),
            _ => panic!("bars expected"),
        }
    }

    #[test]
    fn categories_are_counted_most_first_and_select_their_photos() {
        let shots = [
            shot("a.jpg", 0, &[("lens", "FE 24-70mm")]),
            shot("b.jpg", 0, &[("lens", "FE 85mm")]),
            shot("c.jpg", 0, &[("lens", "fe 85mm")]),
            shot("d.jpg", 0, &[]),
        ];
        let result = bars(compute(&ChartSpec::new(ChartKind::Bars, "lens"), &photos(&shots)));
        assert_eq!(result[0].0, "FE 85mm");
        assert_eq!(result[0].1, 2.);
        assert_eq!(result[0].2, [Rule::new("lens", "is", vec!["FE 85mm".into()])]);
        assert_eq!(result.len(), 2, "photos without the value are left out");
    }

    #[test]
    fn numbers_are_grouped_by_the_fields_scale_or_get_a_bar_each() {
        // A field without a scale of its own: a bar for each of a few values.
        let shots: Vec<Shot> = [3000, 4000, 4000, 6000].iter().map(|w| shot("x.jpg", 0, &[("width", &w.to_string())])).collect();
        let result = bars(compute(&ChartSpec::new(ChartKind::Bars, "width"), &photos(&shots)));
        assert_eq!(result.iter().map(|b| b.0.as_str()).collect::<Vec<_>>(), ["3000", "4000", "6000"]);
        assert_eq!(result[1].1, 2.);
        assert_eq!(result[1].2, [Rule::new("width", "eq", vec!["4000".into()])]);

        // Focal lengths keep their classes however few there are; the empty
        // class in between stays, so that the gap shows.
        let shots: Vec<Shot> = [24, 50, 50, 135].iter().map(|f| shot("x.jpg", 0, &[("focal_length", &format!("{f}.0 mm"))])).collect();
        let recorded = ChartSpec { recorded: true, ..ChartSpec::new(ChartKind::Bars, "focal_length") };
        let result = bars(compute(&recorded, &photos(&shots)));
        assert_eq!(result.iter().map(|b| b.0.as_str()).collect::<Vec<_>>(), ["24–35", "35–50", "50–85", "85–135", "135–200"]);
        assert_eq!(result.iter().map(|b| b.1).collect::<Vec<_>>(), [1., 0., 2., 0., 1.]);
        assert_eq!(result[2].2, [Rule::new("focal_length", "ge", vec!["50".into()]), Rule::new("focal_length", "lt", vec!["85".into()])]);

        // ISO 100 to 4000 in steps of 100: full stops, empty ones at the ends left out.
        let many: Vec<Shot> = (1..=40).map(|i| shot("x.jpg", 0, &[("iso", &(i * 100).to_string())])).collect();
        let result = bars(compute(&ChartSpec::new(ChartKind::Bars, "iso"), &photos(&many)));
        assert_eq!(result.iter().map(|b| b.0.as_str()).collect::<Vec<_>>(), [
            "100–200", "200–400", "400–800", "800–1600", "1600–3200", "3200–6400",
        ]);
        assert_eq!(result.iter().map(|b| b.1).collect::<Vec<_>>(), [1., 2., 4., 8., 16., 9.]);
        assert_eq!(result[0].2, [Rule::new("iso", "ge", vec!["100".into()]), Rule::new("iso", "lt", vec!["200".into()])]);
    }

    /// Every bar's rules select exactly the photos the bar counted: a value
    /// on an edge belongs to the group that starts there, and to no other.
    fn assert_bars_select_their_photos(spec: &ChartSpec, shots: &[Shot]) {
        let photos = photos(shots);
        let ChartData::Upright(bars) = compute(spec, &photos) else {
            panic!("upright bars expected")
        };
        assert!(!bars.is_empty());
        let mut selected = 0;
        for bar in &bars {
            let matching = photos.iter().filter(|p| bar.rules.iter().all(|rule| rule.matches(p, "2026-12-13"))).count();
            assert_eq!(matching, bar.count, "{}: {:?}", bar.label, bar.rules);
            selected += matching;
        }
        let with_value = photos.iter().filter(|p| raw_value(p, spec.counted_field()).is_some()).count();
        assert_eq!(selected, with_value, "every photo with a value is in exactly one bar");
    }

    #[test]
    fn a_groups_rules_select_exactly_its_photos() {
        // 35 mm equivalents on and around the edges of the scale.
        let lengths = [12, 16, 16, 20, 24, 24, 24, 28, 34, 35, 35, 36, 49, 50, 51, 84, 85, 86, 135, 199, 200, 201, 400, 600, 840];
        let shots: Vec<Shot> = lengths.iter().map(|f| shot("x.jpg", 0, &[("focal_length", &format!("{f}.0 mm")), ("focal_length_35mm", &format!("{f} mm"))])).collect();
        let spec = ChartSpec::new(ChartKind::Bars, "focal_length");
        assert_bars_select_their_photos(&spec, &shots);
        let result = bars(compute(&spec, &photos(&shots)));
        assert_eq!(result.first().map(|b| b.0.as_str()), Some("< 16"));
        assert_eq!(result.last().map(|b| b.0.as_str()), Some("600+"));
        let ChartData::Upright(described) = compute(&spec, &photos(&shots)) else { panic!() };
        let details: Vec<&str> = described.iter().filter_map(|bar| bar.detail.as_deref()).collect();
        assert_eq!(details[..3], ["under 16 mm", "16 mm up to 24 mm", "24 mm up to 35 mm"]);
        assert_eq!(details.last(), Some(&"600 mm and up"));
        // The edge each group starts at, for an axis too narrow for the groups' labels.
        let edges: Vec<Option<&str>> = described.iter().map(|bar| bar.edge.as_deref()).collect();
        assert_eq!(edges[..4], [None, Some("16"), Some("24"), Some("35")]);
        let wide = result.iter().find(|b| b.0 == "24–35").expect("the group from 24 mm");
        assert_eq!(wide.1, 5., "24, 24, 24, 28 and 34 mm; 35 mm starts the next group");
        assert_eq!(wide.2, [Rule::new("focal_length_35mm", "ge", vec!["24".into()]), Rule::new("focal_length_35mm", "lt", vec!["35".into()])]);

        // Shutter speeds and apertures, whose edges are fractions and decimals.
        let speeds = ["1/8000 s", "1/4000 s", "1/2000 s", "1/1000 s", "1/500 s", "1/250 s", "1/125 s", "1/60 s", "1/30 s", "1/15 s",
            "1/8 s", "1/4 s", "1/2 s", "1 s", "2 s", "4 s", "8 s", "30 s"];
        let shots: Vec<Shot> = speeds.iter().map(|speed| shot("x.jpg", 0, &[("exposure", speed)])).collect();
        assert_bars_select_their_photos(&ChartSpec::new(ChartKind::Bars, "exposure"), &shots);
        let stops = ["1", "1.2", "1.4", "1.8", "2", "2.2", "2.5", "2.8", "3.2", "3.5", "4", "4.5", "5", "5.6", "6.3", "7.1", "8", "9", "11", "16", "22", "32"];
        let shots: Vec<Shot> = stops.iter().map(|stop| shot("x.jpg", 0, &[("aperture", &format!("f/{stop}"))])).collect();
        assert_bars_select_their_photos(&ChartSpec::new(ChartKind::Bars, "aperture"), &shots);

        // A field without a scale of its own gets round steps.
        let shots: Vec<Shot> = (0..60).map(|i| shot("x.jpg", 0, &[("width", &(1000 + i * 137).to_string())])).collect();
        assert_bars_select_their_photos(&ChartSpec::new(ChartKind::Bars, "width"), &shots);
        let result = bars(compute(&ChartSpec::new(ChartKind::Bars, "width"), &photos(&shots)));
        assert_eq!(result[0].0, "1000–2000");
        // Steps finer than an edge is written with: the photos are counted
        // on the edges as written, so bars and rules still agree.
        let shots: Vec<Shot> = (0..60).map(|i| shot("x.jpg", 0, &[("width", &format!("{:.1}", 100. + f64::from(i) * 0.1))])).collect();
        assert_bars_select_their_photos(&ChartSpec::new(ChartKind::Bars, "width"), &shots);
        let shots: Vec<Shot> = (1..=40).map(|i| shot("x.jpg", 0, &[("width", &format!("{:.3}", f64::from(i) * 0.001))])).collect();
        assert_bars_select_their_photos(&ChartSpec::new(ChartKind::Bars, "width"), &shots);
        let shots: Vec<Shot> = (-15..=15).map(|i| shot("x.jpg", 0, &[("exposure_compensation", &format!("{:.2} EV", f64::from(i) / 3.))])).collect();
        assert_bars_select_their_photos(&ChartSpec::new(ChartKind::Bars, "exposure_compensation"), &shots);
    }

    #[test]
    fn a_chart_chooses_its_groups() {
        let lengths = [14, 16, 20, 24, 24, 28, 35, 35, 50, 85, 105, 135, 200, 400, 600];
        let shots: Vec<Shot> = lengths.iter().map(|f| shot("x.jpg", 0, &[("focal_length", &format!("{f}.0 mm")), ("focal_length_35mm", &format!("{f} mm"))])).collect();
        let focal = |groups: Groups| ChartSpec { groups, ..ChartSpec::new(ChartKind::Bars, "focal_length") };
        let labels = |spec: &ChartSpec| bars(compute(spec, &photos(&shots))).into_iter().map(|bar| bar.0).collect::<Vec<_>>();

        // Each value: a bar per focal length, also for a field with a scale.
        let each = focal(Groups::Each);
        assert_eq!(labels(&each).len(), 13);
        assert_eq!(labels(&each)[..3], ["14 mm", "16 mm", "20 mm"]);
        assert_bars_select_their_photos(&each, &shots);

        // Even steps of 100 mm, from the step at or under the lowest value;
        // the steps without photos in between stay.
        let steps = ChartSpec { step: 100., ..focal(Groups::Steps) };
        assert_eq!(labels(&steps), ["0–100", "100–200", "200–300", "300–400", "400–500", "500–600", "600–700"]);
        assert_bars_select_their_photos(&steps, &shots);

        // Own edges: under the first and from the last on are groups too.
        let own = ChartSpec { edges: vec![24., 35., 100.], ..focal(Groups::Own) };
        assert_eq!(labels(&own), ["< 24", "24–35", "35–100", "100+"]);
        assert_eq!(bars(compute(&own, &photos(&shots))).iter().map(|bar| bar.1).collect::<Vec<_>>(), [3., 3., 4., 5.]);
        assert_bars_select_their_photos(&own, &shots);
        // Shutter speeds between own edges, written as fractions.
        let speeds = ["1/8000 s", "1/2000 s", "1/500 s", "1/250 s", "1/125 s", "1/60 s", "1/30 s", "1 s", "30 s"];
        let slow: Vec<Shot> = speeds.iter().map(|speed| shot("x.jpg", 0, &[("exposure", speed)])).collect();
        let own = ChartSpec { groups: Groups::Own, edges: parse_edges("exposure", "1/500, 1/60, 1", false), ..ChartSpec::new(ChartKind::Bars, "exposure") };
        assert_eq!(bars(compute(&own, &photos(&slow))).iter().map(|bar| bar.0.as_str()).collect::<Vec<_>>(), ["< 1/500", "1/500–1/60", "1/60–1", "1+"]);
        assert_bars_select_their_photos(&own, &slow);
        // Exposure compensation has edges below zero.
        let stops: Vec<Shot> = (-9..=9).map(|i| shot("x.jpg", 0, &[("exposure_compensation", &format!("{:.2} EV", f64::from(i) / 3.))])).collect();
        let own = ChartSpec { groups: Groups::Own, edges: vec![-1., 0., 1.], ..ChartSpec::new(ChartKind::Bars, "exposure_compensation") };
        assert_eq!(bars(compute(&own, &photos(&stops))).iter().map(|bar| bar.0.as_str()).collect::<Vec<_>>(), ["< -1", "-1–0", "0–1", "1+"]);
        assert_bars_select_their_photos(&own, &stops);
    }

    #[test]
    fn groups_that_cannot_be_drawn_fall_back_to_the_automatic_ones() {
        let shots: Vec<Shot> = (0..300).map(|i| shot("x.jpg", 0, &[("iso", &(100 + i * 10).to_string())])).collect();
        let photos = photos(&shots);
        let automatic = count(&ChartSpec::new(ChartKind::Bars, "iso"), &photos);
        assert_eq!(automatic.fallback, None);
        let with = |spec: ChartSpec| count(&spec, &photos);
        let iso = |groups: Groups| ChartSpec { groups, ..ChartSpec::new(ChartKind::Bars, "iso") };
        for (spec, why) in [
            (iso(Groups::Each), Fallback::TooManyValues),
            (iso(Groups::Steps), Fallback::NoStep),
            (ChartSpec { step: 1., ..iso(Groups::Steps) }, Fallback::StepTooFine),
            (iso(Groups::Own), Fallback::NoEdges),
        ] {
            let counted = with(spec);
            assert_eq!(counted.fallback, Some(why));
            assert_eq!(counted.data, automatic.data, "{why:?}");
        }
        assert_eq!(with(ChartSpec { step: 500., ..iso(Groups::Steps) }).fallback, None);
    }

    #[test]
    fn edges_are_typed_with_commas_semicolons_or_spaces() {
        assert_eq!(parse_edges("focal_length", "16, 24, 35", false), [16., 24., 35.]);
        assert_eq!(parse_edges("focal_length", "35;16 ;24;;", false), [16., 24., 35.], "in ascending order");
        assert_eq!(parse_edges("focal_length", "16,24,35", false), [16., 24., 35.]);
        assert_eq!(parse_edges("focal_length", "24 mm, 35 mm, 35", false), [24., 35.], "units and repeats are passed over");
        assert_eq!(parse_edges("aperture", "1.4, 2, 2.8", false), [1.4, 2., 2.8]);
        // Where the decimal mark is a comma, one comma inside a number is that mark.
        assert_eq!(parse_edges("aperture", "1,4; 2; 2,8", true), [1.4, 2., 2.8]);
        assert_eq!(parse_edges("aperture", "1,4 2 2,8", true), [1.4, 2., 2.8]);
        assert_eq!(parse_edges("focal_length", "16, 24, 35", true), [16., 24., 35.]);
        assert_eq!(parse_edges("focal_length", "16,24,35", true), [16., 24., 35.]);
        assert_eq!(parse_edges("exposure", "1/250, 1/60; 1", false), [1. / 250., 1. / 60., 1.]);
        assert_eq!(parse_edges("exposure_compensation", "-1, 0, 1", false), [-1., 0., 1.]);
        assert_eq!(parse_edges("iso", "many, , ;", false), [] as [f64; 0]);
        assert_eq!(parse_edges("iso", &(1..=100).map(|i| i.to_string()).collect::<Vec<_>>().join(" "), false).len(), 40);
        // Written back as they are typed.
        assert_eq!(edges_text("focal_length", &[16., 24., 35.]), "16, 24, 35");
        assert_eq!(edges_text("exposure", &[1. / 250., 1. / 60., 1.]), "1/250, 1/60, 1");
        assert_eq!(parse_edges("aperture", &edges_text("aperture", &scale_edges("aperture")), false), scale_edges("aperture"));
        assert_eq!(step_text("focal_length", 10.), "10");
        assert_eq!(step_text("focal_length", 0.), "");
    }

    #[test]
    fn a_chart_is_made_to_fit_after_a_change() {
        // A date field cannot be bars; a measure needs a number field.
        let mut chart = ChartSpec { measure: Measure::Average, ..ChartSpec::new(ChartKind::Bars, "captured_at") };
        chart.normalize();
        assert_eq!((chart.kind, chart.value_field.as_str()), (ChartKind::Timeline, "iso"));
        assert!(chart.is_valid());
        // A scatter chart is not drawn against its own field.
        let mut chart = ChartSpec { value_field: "iso".into(), ..ChartSpec::new(ChartKind::Scatter, "iso") };
        chart.normalize();
        assert_ne!(chart.value_field, "iso");
        assert!(chart.is_valid());
        // What a chart does not use is not kept: a counted chart measures no
        // field, a text field has no groups, another field no unit.
        let mut chart = ChartSpec {
            value_field: "iso".into(),
            recorded: true,
            groups: Groups::Own,
            step: 5.,
            edges: vec![1., 2.],
            ..ChartSpec::new(ChartKind::Bars, "lens")
        };
        chart.normalize();
        assert_eq!(chart, ChartSpec::new(ChartKind::Bars, "lens"));
        // Own edges are kept in order, finite and few; a step only for steps.
        let mut chart = ChartSpec {
            groups: Groups::Own,
            step: 5.,
            edges: vec![35., f64::NAN, 16., 35., f64::INFINITY],
            ..ChartSpec::new(ChartKind::Bars, "focal_length")
        };
        chart.normalize();
        assert_eq!((chart.step, chart.edges.as_slice()), (0., [16., 35.].as_slice()));
        let mut chart = ChartSpec { groups: Groups::Steps, step: -3., ..ChartSpec::new(ChartKind::Bars, "focal_length") };
        chart.normalize();
        assert_eq!(chart.step, 0.);

        // A chart with automatic groups is saved as it was before there were groups.
        let saved = serde_json::to_value(ChartSpec::new(ChartKind::Bars, "iso")).unwrap();
        assert!(saved.get("groups").is_none() && saved.get("step").is_none() && saved.get("edges").is_none());
        let own = ChartSpec { groups: Groups::Own, edges: vec![100., 800.], ..ChartSpec::new(ChartKind::Bars, "iso") };
        let saved = serde_json::to_value(&own).unwrap();
        assert_eq!(saved["groups"], "own");
        assert_eq!(serde_json::from_value::<ChartSpec>(saved).unwrap(), own);
    }

    #[test]
    fn focal_lengths_are_counted_as_35_mm_equivalent() {
        let mut factors = std::collections::BTreeMap::new();
        factors.insert("Charts Test Phone".to_owned(), 7.0);
        crate::filters::set_crop_factors(&factors);
        let shots = [
            // The file states it.
            shot("a.jpg", 0, &[("camera", "Charts Test Camera"), ("focal_length", "50.0 mm"), ("focal_length_35mm", "50 mm")]),
            // Worked out with the camera's crop factor; a stated 0 is no statement.
            shot("b.jpg", 0, &[("camera", "Charts Test Phone"), ("focal_length", "4.0 mm"), ("focal_length_35mm", "0 mm")]),
            // Nothing to convert it with: left out, and counted as such.
            shot("c.jpg", 0, &[("camera", "Charts Test Unknown"), ("focal_length", "3.5 mm")]),
            // No focal length at all.
            shot("d.jpg", 0, &[("camera", "Charts Test Unknown")]),
        ];
        let spec = ChartSpec::new(ChartKind::Bars, "focal_length");
        let counted = count(&spec, &photos(&shots));
        assert_eq!((counted.unknown, counted.by_factor), (1, 1));
        let result = bars(counted.data);
        // 4 mm × 7 = 28 mm, and the stated 50 mm; nothing between them.
        assert_eq!(result.iter().map(|b| (b.0.as_str(), b.1)).collect::<Vec<_>>(), [("24–35", 1.), ("35–50", 0.), ("50–85", 1.)]);
        // The rule of the worked-out bar finds its photo through the filter.
        let photos = photos(&shots);
        assert_eq!(photos.iter().filter(|p| result[0].2.iter().all(|rule| rule.matches(p, "2026-12-13"))).count(), 1);

        // As the files record it: the phone's own 4 mm, nothing left out.
        let recorded = ChartSpec { recorded: true, ..spec };
        let counted = count(&recorded, &photos);
        assert_eq!((counted.unknown, counted.by_factor), (0, 0));
        let result = bars(counted.data);
        assert_eq!((result[0].0.as_str(), result[0].1), ("< 16", 2.), "3.5 mm and 4 mm");
        assert_eq!(result.last().map(|b| (b.0.as_str(), b.1)), Some(("50–85", 1.)));
    }

    #[test]
    fn a_bar_without_a_measured_value_is_left_out() {
        let shots = [
            shot("a.jpg", 0, &[("lens", "FE 85mm"), ("iso", "400")]),
            shot("b.jpg", 0, &[("lens", "Old lens")]),
        ];
        let average = ChartSpec { measure: Measure::Average, value_field: "iso".into(), ..ChartSpec::new(ChartKind::Bars, "lens") };
        let result = bars(compute(&average, &photos(&shots)));
        assert_eq!(result.iter().map(|b| (b.0.as_str(), b.1)).collect::<Vec<_>>(), [("FE 85mm", 400.)]);
        // Counted, both lenses are there.
        assert_eq!(bars(compute(&ChartSpec::new(ChartKind::Bars, "lens"), &photos(&shots))).len(), 2);
    }

    #[test]
    fn a_measure_averages_another_field_per_bar() {
        let shots = [
            shot("a.jpg", 0, &[("lens", "85mm"), ("iso", "100")]),
            shot("b.jpg", 0, &[("lens", "85mm"), ("iso", "300")]),
        ];
        let spec = ChartSpec { measure: Measure::Average, value_field: "iso".into(), ..ChartSpec::new(ChartKind::Bars, "lens") };
        assert!(spec.is_valid());
        assert_eq!(bars(compute(&spec, &photos(&shots)))[0].1, 200.);
    }

    #[test]
    fn the_timeline_picks_days_for_a_trip_and_keeps_the_gaps() {
        let shots = [
            shot("a.jpg", 0, &[("captured_at", "2026:06:01 10:00:00")]),
            shot("b.jpg", 0, &[("captured_at", "2026:06:01 18:00:00")]),
            shot("c.jpg", 0, &[("captured_at", "2026:06:04 09:00:00")]),
        ];
        let result = bars(compute(&ChartSpec::new(ChartKind::Timeline, "captured_at"), &photos(&shots)));
        assert_eq!(result.len(), 4);
        assert_eq!(result.iter().map(|b| b.1).collect::<Vec<_>>(), [2., 0., 0., 1.]);
        assert_eq!(result[0].2, [Rule::new("captured_at", "on", vec!["2026-06-01".into()])]);
    }

    #[test]
    fn a_timeline_takes_the_step_it_is_given() {
        // 2025-12-29 and 2026-01-05 are Mondays.
        let shots = [
            shot("a.jpg", 0, &[("captured_at", "2025:12:29 10:00:00")]),
            shot("b.jpg", 0, &[("captured_at", "2026:01:02 18:00:00")]),
            shot("c.jpg", 0, &[("captured_at", "2026:01:05 09:00:00")]),
            shot("d.jpg", 0, &[("captured_at", "2026:03:15 09:00:00")]),
            shot("e.jpg", 0, &[]),
        ];
        let at = |every: TimeStep| ChartSpec { every, ..ChartSpec::new(ChartKind::Timeline, "captured_at") };
        let drawn = |every: TimeStep| {
            let counted = count(&at(every), &photos(&shots));
            (bars(counted.data), counted.step, counted.fallback)
        };

        // Automatic: 77 days are drawn by day, and the chart says so.
        let (days, step, fallback) = drawn(TimeStep::Automatic);
        assert_eq!((days.len(), step, fallback), (77, Some(TimeStep::Day), None));
        assert_eq!(drawn(TimeStep::Day).0, days);

        // Weeks run Monday to Sunday, also across New Year; empty ones stay.
        let (weeks, step, _) = drawn(TimeStep::Week);
        assert_eq!(step, Some(TimeStep::Week));
        assert_eq!(weeks.len(), 11);
        assert_eq!(weeks.iter().map(|bar| bar.1).collect::<Vec<_>>(), [2., 1., 0., 0., 0., 0., 0., 0., 0., 0., 1.]);
        assert_eq!(weeks[0].2, [Rule::new("captured_at", "between", vec!["2025-12-29".into(), "2026-01-04".into()])]);

        let (months, ..) = drawn(TimeStep::Month);
        assert_eq!(months.iter().map(|bar| bar.1).collect::<Vec<_>>(), [1., 2., 0., 1.]);
        assert_eq!(months[1].2, [Rule::new("captured_at", "between", vec!["2026-01-01".into(), "2026-01-31".into()])]);
        let (years, ..) = drawn(TimeStep::Year);
        assert_eq!(years.iter().map(|bar| (bar.0.as_str(), bar.1)).collect::<Vec<_>>(), [("2025", 1.), ("2026", 3.)]);

        // Every bar's rules select the photos it counted.
        let dated = &shots[..4];
        for every in [TimeStep::Day, TimeStep::Week, TimeStep::Month, TimeStep::Year] {
            assert_bars_select_their_photos(&at(every), dated);
        }

        // Hours of 77 days are more bars than can be read: days are drawn, and the chart says so.
        let (hours, step, fallback) = drawn(TimeStep::Hour);
        assert_eq!((hours.len(), step, fallback), (77, Some(TimeStep::Day), Some(Fallback::Coarser)));
        // Hours of a day: no rule says an hour, and the empty hours at the ends are left out.
        let day = [shot("a.jpg", 0, &[("captured_at", "2026:06:01 10:00:00")]), shot("b.jpg", 0, &[("captured_at", "2026:06:01 13:00:00")])];
        let counted = count(&at(TimeStep::Hour), &photos(&day));
        assert_eq!((counted.step, counted.fallback), (Some(TimeStep::Hour), None));
        let hours = bars(counted.data);
        assert_eq!(hours.iter().map(|bar| bar.0.as_str()).collect::<Vec<_>>(), ["10:00", "11:00", "12:00", "13:00"]);
        assert!(hours.iter().all(|bar| bar.2.is_empty()));
        // Ten years by day give way twice: to weeks, then to months.
        let decade = [shot("a.jpg", 0, &[("captured_at", "2016:01:01 10:00:00")]), shot("b.jpg", 0, &[("captured_at", "2025:12:31 10:00:00")])];
        let counted = count(&at(TimeStep::Day), &photos(&decade));
        assert_eq!((counted.step, counted.fallback), (Some(TimeStep::Month), Some(Fallback::Coarser)));
        assert_eq!(bars(counted.data).len(), 120);
    }

    #[test]
    fn a_typical_year_week_or_day_sums_over_all_years() {
        // 2026-11-09 is a Monday, 2025-11-16 a Sunday.
        let shots = [
            shot("a.jpg", 0, &[("captured_at", "2026:11:09 07:30:00"), ("iso", "100")]),
            shot("b.jpg", 0, &[("captured_at", "2025:11:16 07:10:00"), ("iso", "300")]),
            shot("c.jpg", 0, &[("captured_at", "2024:06:03"), ("iso", "800")]),
        ];
        let of = |cycle: Cycle| ChartSpec { cycle, ..ChartSpec::new(ChartKind::Typical, "captured_at") };
        let drawn = |spec: &ChartSpec| bars(compute(spec, &photos(&shots)));

        // Every month keeps its bar; no rule says "every November".
        let year = drawn(&of(Cycle::Year));
        assert_eq!(year.len(), 12);
        assert_eq!((year[5].0.as_str(), year[5].1, year[10].0.as_str(), year[10].1), ("Jun", 1., "Nov", 2.));
        assert!(year.iter().all(|bar| bar.2.is_empty()));
        let week = drawn(&of(Cycle::Week));
        assert_eq!(week.iter().map(|bar| bar.1).collect::<Vec<_>>(), [2., 0., 0., 0., 0., 0., 1.]);
        // A photo without a time of day has no hour.
        let day = drawn(&of(Cycle::Day));
        assert_eq!(day.len(), 24);
        assert_eq!((day[7].0.as_str(), day[7].1, day.iter().map(|bar| bar.1).sum::<f64>()), ("07:00", 2., 2.));
        // A measure per month.
        let average = ChartSpec { measure: Measure::Average, value_field: "iso".into(), ..of(Cycle::Year) };
        assert_eq!(drawn(&average)[10].1, 200.);

        assert_eq!(of(Cycle::Week).title(), t("stats.typical.week"));
        assert!(average.title().ends_with(t("stats.typical.year_by")));
        assert!(of(Cycle::Day).is_valid() && !ChartSpec::new(ChartKind::Typical, "lens").is_valid());
    }

    #[test]
    fn grids_of_years_count_months_and_days() {
        let shots = [
            shot("a.jpg", 0, &[("captured_at", "2012:12:31 07:30:00")]),
            shot("b.jpg", 0, &[("captured_at", "2012:12:31 09:30:00")]),
            shot("c.jpg", 0, &[("captured_at", "2012:01:01 09:30:00")]),
            shot("d.jpg", 0, &[("captured_at", "2014:02:28 09:30:00")]),
            shot("e.jpg", 0, &[("captured_at", "2014:03:01 09:30:00")]),
            shot("f.jpg", 0, &[]),
        ];
        let photos = photos(&shots);
        let laid = |layout: HeatLayout| {
            let ChartData::Heatmap(heat) = compute(&ChartSpec { layout, ..ChartSpec::new(ChartKind::Heatmap, "captured_at") }, &photos) else {
                panic!("a heatmap expected")
            };
            heat
        };
        // Every cell's rules select exactly the photos it counted, and every dated photo is in one cell.
        let selects = |heat: &Heat| {
            let mut selected = 0;
            for cell in heat.grids.iter().flat_map(|grid| grid.cells.iter().flatten().flatten()) {
                let rules = cell.span.rules("captured_at");
                assert_eq!(rules.len(), 1, "{:?}", cell.span);
                let matching = photos.iter().filter(|photo| rules[0].matches(photo, "2026-12-13")).count();
                assert_eq!(matching, cell.count, "{:?}", cell.span);
                selected += matching;
            }
            assert_eq!(selected, 5);
        };

        // A row of months per year, the latest first; a year without photos in between keeps its row.
        let months = laid(HeatLayout::YearMonth);
        assert_eq!(months.grids.iter().map(|grid| grid.title.as_str()).collect::<Vec<_>>(), ["2014", "2013", "2012"]);
        assert_eq!(months.page, 12);
        assert_eq!(months.grids[0].columns.len(), 12);
        assert_eq!(months.grids[0].cells[0][1], Some(Cell { count: 1, span: Span::Month { year: 2014, month: 2 } }));
        assert_eq!(Span::Month { year: 2012, month: 2 }.rules("captured_at"), [Rule::new("captured_at", "between", vec!["2012-02-01".into(), "2012-02-29".into()])]);
        assert_eq!(months.most(), 2);
        selects(&months);

        // A calendar strip per year: weeks as columns, Monday at the top.
        let calendar = laid(HeatLayout::Calendar);
        assert_eq!(calendar.page, 2);
        let leap = &calendar.grids[2];
        // 2012 starts on a Sunday and has 366 days: 54 weeks.
        assert_eq!((leap.title.as_str(), leap.rows.len(), leap.columns.len()), ("2012", 7, 54));
        assert_eq!(leap.cells[0][0], None, "the Monday before 1 January");
        assert_eq!(leap.cells[6][0], Some(Cell { count: 1, span: Span::Day { year: 2012, month: 1, day: 1 } }));
        assert_eq!(leap.cells[0][53], Some(Cell { count: 2, span: Span::Day { year: 2012, month: 12, day: 31 } }));
        assert_eq!(leap.cells[1][53], None, "the Tuesday after 31 December");
        assert_eq!(leap.cells.iter().flatten().flatten().count(), 366);
        // A month is named over the week its first day falls in: 1 February 2012 in the sixth.
        assert_eq!((leap.columns[0].as_str(), leap.columns[4].as_str(), leap.columns[5].as_str()), ("Jan", "", "Feb"));
        assert_eq!(calendar.grids[1].columns.len(), 53);
        assert_eq!(Span::Day { year: 2014, month: 3, day: 1 }.rules("captured_at"), [Rule::new("captured_at", "on", vec!["2014-03-01".into()])]);
        selects(&calendar);

        // A clock set to 1960 does not make sixty rows: only the years with photos are listed.
        let odd = [shot("a.jpg", 0, &[("captured_at", "1960:01:01 00:00:00")]), shot("b.jpg", 0, &[("captured_at", "2026:06:01 10:00:00")])];
        let ChartData::Heatmap(heat) = compute(&ChartSpec { layout: HeatLayout::YearMonth, ..ChartSpec::new(ChartKind::Heatmap, "captured_at") }, &self::photos(&odd)) else {
            panic!()
        };
        assert_eq!(heat.grids.iter().map(|grid| grid.title.as_str()).collect::<Vec<_>>(), ["2026", "1960"]);
        // No dated photo: nothing to show.
        let ChartData::Heatmap(heat) = compute(&ChartSpec { layout: HeatLayout::Calendar, ..ChartSpec::new(ChartKind::Heatmap, "captured_at") }, &self::photos(&shots[5..])) else {
            panic!()
        };
        assert!(heat.is_empty());
    }

    #[test]
    fn a_time_chart_keeps_only_the_settings_it_uses() {
        // A step belongs to a timeline, a cycle to a typical chart, a layout to a heatmap.
        let mut chart = ChartSpec { every: TimeStep::Week, cycle: Cycle::Day, layout: HeatLayout::Calendar, ..ChartSpec::new(ChartKind::Timeline, "captured_at") };
        chart.normalize();
        assert_eq!(chart, ChartSpec { every: TimeStep::Week, ..ChartSpec::new(ChartKind::Timeline, "captured_at") });
        chart.kind = ChartKind::Heatmap;
        chart.layout = HeatLayout::YearMonth;
        chart.normalize();
        assert_eq!(chart, ChartSpec { layout: HeatLayout::YearMonth, ..ChartSpec::new(ChartKind::Heatmap, "captured_at") });
        assert_eq!(chart.title(), t("stats.chart.year_month"));

        // Charts saved before there were steps and layouts load as they were, and are saved as before.
        let old: ChartSpec = serde_json::from_value(serde_json::json!({"kind": "heatmap", "field": "captured_at"})).unwrap();
        assert_eq!(old.layout, HeatLayout::WeekdayHour);
        let old: ChartSpec = serde_json::from_value(serde_json::json!({"kind": "timeline", "field": "captured_at"})).unwrap();
        assert_eq!(old.every, TimeStep::Automatic);
        let saved = serde_json::to_value(&old).unwrap();
        assert!(saved.get("every").is_none() && saved.get("cycle").is_none() && saved.get("layout").is_none());
        // The new settings are saved by name.
        let typical = ChartSpec { cycle: Cycle::Week, ..ChartSpec::new(ChartKind::Typical, "captured_at") };
        let saved = serde_json::to_value(&typical).unwrap();
        assert_eq!((saved["kind"].as_str(), saved["cycle"].as_str()), (Some("typical"), Some("week")));
        assert_eq!(serde_json::from_value::<ChartSpec>(saved).unwrap(), typical);
        let calendar = ChartSpec { layout: HeatLayout::Calendar, ..ChartSpec::new(ChartKind::Heatmap, "captured_at") };
        assert_eq!(serde_json::to_value(&calendar).unwrap()["layout"], "calendar");
        assert_eq!(serde_json::to_value(ChartSpec { every: TimeStep::Month, ..ChartSpec::new(ChartKind::Timeline, "captured_at") }).unwrap()["every"], "month");
        assert_eq!(kinds_for("captured_at"), [ChartKind::Timeline, ChartKind::Typical, ChartKind::Heatmap]);
    }

    #[test]
    fn the_heatmap_counts_weekday_and_hour() {
        // 2026-11-09 is a Monday.
        let shots = [shot("a.jpg", 0, &[("captured_at", "2026:11:09 07:30:00")])];
        let ChartData::Heatmap(heat) = compute(&ChartSpec::new(ChartKind::Heatmap, "captured_at"), &photos(&shots)) else {
            panic!()
        };
        assert_eq!((heat.grids.len(), heat.page), (1, 1));
        assert_eq!(heat.grids[0].cells[0][7], Some(Cell { count: 1, span: Span::Hour { weekday: 0, hour: 7 } }));
        assert!(Span::Hour { weekday: 0, hour: 7 }.rules("captured_at").is_empty(), "no rule says a weekday's hour");
        assert_eq!((heat.most(), heat.is_empty()), (1, false));
    }

    #[test]
    fn ratings_read_as_stars_best_first() {
        let shots = [shot("a.jpg", 1, &[]), shot("b.jpg", 4, &[]), shot("c.jpg", 0, &[])];
        let result = bars(compute(&ChartSpec::new(ChartKind::Bars, "rating"), &photos(&shots)));
        assert_eq!(result.iter().map(|b| b.0.as_str()).collect::<Vec<_>>(), ["★★★★", "★", t("rating.unrated")]);
    }

    #[test]
    fn specs_only_combine_fields_that_fit() {
        assert!(ChartSpec::new(ChartKind::Timeline, "captured_at").is_valid());
        assert!(!ChartSpec::new(ChartKind::Timeline, "lens").is_valid());
        assert!(!ChartSpec::new(ChartKind::Scatter, "focal_length").is_valid());
        let scatter = ChartSpec { value_field: "aperture".into(), ..ChartSpec::new(ChartKind::Scatter, "focal_length") };
        assert!(scatter.is_valid());
    }
}
