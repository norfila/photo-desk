//! The statistics view's charts: what a chart shows (a `ChartSpec`, saved
//! with the preferences and independent of the interface language) and the
//! numbers it draws, counted over the photos the filter shows.
//!
//! Every bar knows the filter rule that selects its photos, so clicking a bar
//! narrows the folder to it.

use crate::filters::{
    Kind, Photo, Rule, field_kind, field_label, flag_label, format_key, format_label, normalize_date,
    number_text, parse_number, text_values, value_label, weekday,
};
use crate::lang::{self, t, tf};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// How a chart draws its field.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChartKind {
    /// One bar per value (text, choices, ratings) or per number or range.
    #[default]
    Bars,
    /// Photos over time: per hour, day, month, or year, as the dates span.
    Timeline,
    /// Weekday × hour of day: when photos are taken.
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
            (ChartKind::Heatmap, _) => t("stats.chart.heatmap").into(),
            (ChartKind::Timeline, Measure::Count) => t("stats.chart.timeline").into(),
            (_, Measure::Count) => field,
            (_, measure) => tf(
                "stats.chart.measure",
                &[("measure", measure_label(measure)), ("value", &field_label(&self.value_field)), ("field", &field)],
            ),
        }
    }
    /// A spec whose fields fit its kind: what the editor may produce.
    pub fn is_valid(&self) -> bool {
        let kind = field_kind(&self.field);
        let number = |field: &str| field_kind(field) == Kind::Number;
        let measured = self.measure == Measure::Count || number(&self.value_field);
        match self.kind {
            ChartKind::Bars => kind != Kind::Location && kind != Kind::Date && measured,
            ChartKind::Timeline => kind == Kind::Date && measured,
            ChartKind::Heatmap => kind == Kind::Date,
            ChartKind::Scatter => number(&self.field) && number(&self.value_field),
        }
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
        Kind::Date => &[ChartKind::Timeline, ChartKind::Heatmap],
        Kind::Number => &[ChartKind::Bars, ChartKind::Scatter],
        Kind::Location => &[],
        _ => &[ChartKind::Bars],
    }
}
pub fn kind_label(kind: ChartKind) -> &'static str {
    match kind {
        ChartKind::Bars => t("stats.kind.bars"),
        ChartKind::Timeline => t("stats.kind.timeline"),
        ChartKind::Heatmap => t("stats.kind.heatmap"),
        ChartKind::Scatter => t("stats.kind.scatter"),
    }
}

/// One bar: its label, its height, how many photos it stands for, and the
/// rule that selects them (none where no rule can say it, e.g. an hour).
#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    pub label: String,
    pub value: f64,
    pub count: usize,
    pub rule: Option<Rule>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ChartData {
    /// Category bars, drawn across (long labels read best beside the bar).
    Across(Vec<Bar>),
    /// Bars along an ordered axis: numbers and time, drawn upright.
    Upright(Vec<Bar>),
    /// Photos per weekday (Monday first) and hour.
    Heatmap(Box<[[usize; 24]; 7]>),
    /// x, y pairs.
    Scatter(Vec<(f64, f64)>),
}
impl ChartData {
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Across(bars) | Self::Upright(bars) => bars.iter().all(|b| b.count == 0),
            Self::Heatmap(cells) => cells.iter().flatten().all(|c| *c == 0),
            Self::Scatter(points) => points.is_empty(),
        }
    }
}

/// Most categories a bar chart lists; the rest are summed into "Other".
const MOST_BARS: usize = 12;
/// Up to this many distinct numbers, each gets its own bar (50 mm, f/2.8);
/// more are grouped into ranges.
const DISTINCT_NUMBERS: usize = 16;
const RANGES: usize = 12;

/// The value of `field` for a photo, as the filter reads it.
fn raw_value<'a>(photo: &Photo<'a>, field: &str) -> Option<String> {
    match field {
        "rating" => Some(photo.rating.to_string()),
        "flag" => Some(photo.flag.to_owned()),
        "type" => Some(format_key(photo.path)),
        "filename" => photo.path.file_name().map(|n| n.to_string_lossy().into_owned()),
        _ => photo
            .metadata
            .and_then(|m| m.get(field))
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty()),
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

pub fn compute(spec: &ChartSpec, photos: &[Photo]) -> ChartData {
    let measured = |photo: &Photo| match spec.measure {
        Measure::Count => None,
        _ => number(photo, &spec.value_field),
    };
    match spec.kind {
        ChartKind::Scatter => ChartData::Scatter(
            photos
                .iter()
                .filter_map(|p| Some((number(p, &spec.field)?, number(p, &spec.value_field)?)))
                .collect(),
        ),
        ChartKind::Heatmap => {
            let mut cells = Box::new([[0usize; 24]; 7]);
            for photo in photos {
                if let Some((date, hour)) = raw_value(photo, &spec.field).and_then(|raw| date_and_hour(&raw)) {
                    if let Some(hour) = hour {
                        cells[weekday(&date) as usize][hour as usize] += 1;
                    }
                }
            }
            ChartData::Heatmap(cells)
        }
        ChartKind::Timeline => timeline(spec, photos, &measured),
        ChartKind::Bars if field_kind(&spec.field) == Kind::Number => numbers(spec, photos, &measured),
        ChartKind::Bars => categories(spec, photos, &measured),
    }
}

/// "2026:11:10 09:41:00" → ("2026-11-10", Some(9)).
fn date_and_hour(raw: &str) -> Option<(String, Option<u32>)> {
    let date = normalize_date(raw)?;
    let hour = raw
        .get(11..13)
        .and_then(|h| h.parse::<u32>().ok())
        .filter(|h| *h < 24);
    Some((date, hour))
}

fn categories(spec: &ChartSpec, photos: &[Photo], measured: &dyn Fn(&Photo) -> Option<f64>) -> ChartData {
    let field = spec.field.as_str();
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
        .map(|(shown, tally)| {
            (
                shown.clone(),
                Bar { label: label(&shown), value: tally.value(spec.measure), count: tally.count, rule: Some(rule(&shown)) },
            )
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
            bars.push(Bar { label, value: count as f64, count, rule: None });
        }
    }
    ChartData::Across(bars)
}

/// Each distinct number its own bar while there are few (focal lengths,
/// apertures, ISO steps); otherwise even ranges, on a logarithmic scale for
/// shutter speeds and ISO, whose values span powers of two.
fn numbers(spec: &ChartSpec, photos: &[Photo], measured: &dyn Fn(&Photo) -> Option<f64>) -> ChartData {
    let field = spec.field.as_str();
    let values: Vec<(f64, String, Option<f64>)> = photos
        .iter()
        .filter_map(|p| {
            let raw = raw_value(p, field)?;
            Some((parse_number(field, &raw)?, number_text(field, &raw), measured(p)))
        })
        .collect();
    if values.is_empty() {
        return ChartData::Upright(vec![]);
    }
    let mut distinct: Vec<f64> = values.iter().map(|v| v.0).collect();
    distinct.sort_by(f64::total_cmp);
    distinct.dedup_by(|a, b| (*a - *b).abs() <= 1e-9 * a.abs().max(1.));
    if distinct.len() <= DISTINCT_NUMBERS {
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
                Bar {
                    label: number_label(field, &text),
                    value: tally.value(spec.measure),
                    count: tally.count,
                    rule: Some(Rule::new(field, "eq", vec![text])),
                }
            })
            .collect();
        return ChartData::Upright(bars);
    }
    let (low, high) = (distinct[0], distinct[distinct.len() - 1]);
    let logarithmic = matches!(field, "iso" | "exposure") && low > 0.;
    let (from, to) = if logarithmic { (low.ln(), high.ln()) } else { (low, high) };
    let step = (to - from) / RANGES as f64;
    let edge = |i: usize| {
        let x = from + step * i as f64;
        if logarithmic { x.exp() } else { x }
    };
    let mut tallies: Vec<Tally> = (0..RANGES).map(|_| Tally::default()).collect();
    for (v, _, m) in &values {
        let x = if logarithmic { v.ln() } else { *v };
        let index = (((x - from) / step) as usize).min(RANGES - 1);
        tallies[index].add(*m);
    }
    let bars = tallies
        .iter()
        .enumerate()
        .map(|(i, tally)| {
            let (lo, hi) = (round_bound(field, edge(i)), round_bound(field, edge(i + 1)));
            Bar {
                label: format!("{}–{}", number_label(field, &lo), number_label(field, &hi)),
                value: tally.value(spec.measure),
                count: tally.count,
                rule: Some(Rule::new(field, "between", vec![lo, hi])),
            }
        })
        .collect();
    ChartData::Upright(bars)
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
        "focal_length" => format!("{shown} mm"),
        "aperture" => format!("f/{shown}"),
        "exposure" => format!("{text} s"),
        "iso" => format!("ISO {shown}"),
        "exposure_compensation" => format!("{shown} EV"),
        _ => shown,
    }
}

/// Photos per hour, day, month, or year: whichever gives a readable number
/// of bars for the span of dates. Empty steps in between are kept, so gaps
/// in a trip show as gaps.
fn timeline(spec: &ChartSpec, photos: &[Photo], measured: &dyn Fn(&Photo) -> Option<f64>) -> ChartData {
    let dated: Vec<(String, Option<u32>, Option<f64>)> = photos
        .iter()
        .filter_map(|p| {
            let (date, hour) = date_and_hour(&raw_value(p, &spec.field)?)?;
            Some((date, hour, measured(p)))
        })
        .collect();
    if dated.is_empty() {
        return ChartData::Upright(vec![]);
    }
    let first = dated.iter().map(|d| d.0.as_str()).min().unwrap_or_default().to_owned();
    let last = dated.iter().map(|d| d.0.as_str()).max().unwrap_or_default().to_owned();
    let days = day_number(&last) - day_number(&first) + 1;
    let years = last[..4].parse::<i64>().unwrap_or(0) - first[..4].parse::<i64>().unwrap_or(0) + 1;
    let months = years * 12;
    let field = spec.field.as_str();
    let mut bars = Vec::new();
    if days <= 2 {
        // Hours of a day or two.
        let mut tallies: HashMap<(String, u32), Tally> = HashMap::new();
        for (date, hour, m) in &dated {
            tallies.entry((date.clone(), hour.unwrap_or(0))).or_default().add(*m);
        }
        let mut date = first.clone();
        loop {
            for hour in 0..24 {
                let tally = tallies.remove(&(date.clone(), hour)).unwrap_or_default();
                bars.push(Bar {
                    label: if days > 1 { format!("{} {hour:02}:00", lang::date(&date)) } else { format!("{hour:02}:00") },
                    value: tally.value(spec.measure),
                    count: tally.count,
                    rule: None,
                });
            }
            if date >= last {
                break;
            }
            date = crate::filters::shift_date(&date, 1);
        }
        trim_empty_ends(&mut bars);
    } else if days <= 92 {
        let mut tallies: HashMap<String, Tally> = HashMap::new();
        for (date, _, m) in &dated {
            tallies.entry(date.clone()).or_default().add(*m);
        }
        let mut date = first.clone();
        loop {
            let tally = tallies.remove(&date).unwrap_or_default();
            bars.push(Bar {
                label: lang::date(&date),
                value: tally.value(spec.measure),
                count: tally.count,
                rule: Some(Rule::new(field, "on", vec![date.clone()])),
            });
            if date >= last {
                break;
            }
            date = crate::filters::shift_date(&date, 1);
        }
    } else if months <= 72 {
        let mut tallies: HashMap<String, Tally> = HashMap::new();
        for (date, _, m) in &dated {
            tallies.entry(date[..7].to_owned()).or_default().add(*m);
        }
        let (mut year, mut month) = (first[..4].parse::<u32>().unwrap_or(0), first[5..7].parse::<u32>().unwrap_or(1));
        let end = &last[..7];
        loop {
            let key = format!("{year:04}-{month:02}");
            let tally = tallies.remove(&key).unwrap_or_default();
            let start = format!("{key}-01");
            let finish = format!("{key}-{:02}", crate::filters::days_in_month(year, month));
            bars.push(Bar {
                label: month_label(year, month),
                value: tally.value(spec.measure),
                count: tally.count,
                rule: Some(Rule::new(field, "between", vec![start, finish])),
            });
            if key.as_str() >= end {
                break;
            }
            (year, month) = if month == 12 { (year + 1, 1) } else { (year, month + 1) };
        }
    } else {
        let mut tallies: HashMap<String, Tally> = HashMap::new();
        for (date, _, m) in &dated {
            tallies.entry(date[..4].to_owned()).or_default().add(*m);
        }
        for year in first[..4].parse::<u32>().unwrap_or(0)..=last[..4].parse::<u32>().unwrap_or(0) {
            let key = format!("{year:04}");
            let tally = tallies.remove(&key).unwrap_or_default();
            bars.push(Bar {
                label: key.clone(),
                value: tally.value(spec.measure),
                count: tally.count,
                rule: Some(Rule::new(field, "between", vec![format!("{key}-01-01"), format!("{key}-12-31")])),
            });
        }
    }
    ChartData::Upright(bars)
}
fn trim_empty_ends(bars: &mut Vec<Bar>) {
    while bars.first().is_some_and(|b| b.count == 0) {
        bars.remove(0);
    }
    while bars.last().is_some_and(|b| b.count == 0) {
        bars.pop();
    }
}
fn day_number(date: &str) -> i64 {
    let parts: Vec<i64> = date.split('-').filter_map(|p| p.parse().ok()).collect();
    if parts.len() != 3 {
        return 0;
    }
    // Days since a fixed point; only differences are used.
    let (y, m, d) = (parts[0], parts[1], parts[2]);
    let y = y - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy
}
fn month_label(year: u32, month: u32) -> String {
    let names = t("calendar.months");
    let name = names.split_whitespace().nth(month as usize - 1).unwrap_or("?");
    format!("{name} {year}")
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
            .map(|s| Photo { path: Path::new(&s.path), rating: s.rating, flag: "none", metadata: Some(&s.metadata) })
            .collect()
    }
    fn bars(data: ChartData) -> Vec<(String, f64, Option<Rule>)> {
        match data {
            ChartData::Across(b) | ChartData::Upright(b) => b.into_iter().map(|b| (b.label, b.value, b.rule)).collect(),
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
        assert_eq!(result[0].2, Some(Rule::new("lens", "is", vec!["FE 85mm".into()])));
        assert_eq!(result.len(), 2, "photos without the value are left out");
    }

    #[test]
    fn few_numbers_get_a_bar_each_many_are_grouped_into_ranges() {
        let shots: Vec<Shot> = [24, 50, 50, 85].iter().map(|f| shot("x.jpg", 0, &[("focal_length", &format!("{f}.0 mm"))])).collect();
        let result = bars(compute(&ChartSpec::new(ChartKind::Bars, "focal_length"), &photos(&shots)));
        assert_eq!(result.iter().map(|b| b.0.as_str()).collect::<Vec<_>>(), ["24 mm", "50 mm", "85 mm"]);
        assert_eq!(result[1].1, 2.);
        assert_eq!(result[1].2, Some(Rule::new("focal_length", "eq", vec!["50".into()])));

        let many: Vec<Shot> = (1..=40).map(|i| shot("x.jpg", 0, &[("iso", &(i * 100).to_string())])).collect();
        let result = bars(compute(&ChartSpec::new(ChartKind::Bars, "iso"), &photos(&many)));
        assert_eq!(result.len(), RANGES);
        assert_eq!(result.iter().map(|b| b.1).sum::<f64>(), 40.);
        assert!(matches!(&result[0].2, Some(rule) if rule.op == "between"));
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
        assert_eq!(result[0].2, Some(Rule::new("captured_at", "on", vec!["2026-06-01".into()])));
    }

    #[test]
    fn the_heatmap_counts_weekday_and_hour() {
        // 2026-11-09 is a Monday.
        let shots = [shot("a.jpg", 0, &[("captured_at", "2026:11:09 07:30:00")])];
        let ChartData::Heatmap(cells) = compute(&ChartSpec::new(ChartKind::Heatmap, "captured_at"), &photos(&shots)) else {
            panic!()
        };
        assert_eq!(cells[0][7], 1);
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
