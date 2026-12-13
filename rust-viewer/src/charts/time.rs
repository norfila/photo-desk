//! Charts over a date field: photos over time at a step, a typical year,
//! week or day, and the grids (weekday × hour, year × month, a calendar).

use super::{Bar, ChartData, ChartSpec, Cycle, Fallback, HeatLayout, Tally, TimeStep, raw_value, trim_empty_ends, weekday_names};
use crate::filters::{Photo, Rule, days_in_month, normalize_date, shift_date, weekday};
use crate::lang::{self, t};
use std::collections::HashMap;

/// More bars than this along a timeline say nothing: a step that would
/// give more is replaced by the next coarser one, and the card says so.
const MAX_TIME_BARS: i64 = 400;
/// Up to this many years a grid keeps the years without photos in between,
/// so that a gap shows; a longer span (a camera's clock set to 1970) lists
/// only the years with photos, the latest ones.
const MAX_YEARS: usize = 60;

/// A photo's day, hour and measured value.
struct Dated {
    date: String,
    hour: Option<u32>,
    measured: Option<f64>,
}

fn dated(spec: &ChartSpec, photos: &[Photo], measured: &dyn Fn(&Photo) -> Option<f64>) -> Vec<Dated> {
    photos
        .iter()
        .filter_map(|photo| {
            let (date, hour) = date_and_hour(&raw_value(photo, &spec.field)?)?;
            Some(Dated { date, hour, measured: measured(photo) })
        })
        .collect()
}

/// "2026:11:10 09:41:00" → ("2026-11-10", Some(9)).
fn date_and_hour(raw: &str) -> Option<(String, Option<u32>)> {
    let date = normalize_date(raw)?;
    let hour = raw.get(11..13).and_then(|h| h.parse::<u32>().ok()).filter(|h| *h < 24);
    Some((date, hour))
}

fn year_of(date: &str) -> u32 {
    date.get(..4).and_then(|year| year.parse().ok()).unwrap_or(0)
}
fn month_of(date: &str) -> u32 {
    date.get(5..7).and_then(|month| month.parse().ok()).unwrap_or(1)
}
fn day_of(date: &str) -> u32 {
    date.get(8..10).and_then(|day| day.parse().ok()).unwrap_or(1)
}
/// The Monday of a day's week.
fn monday(date: &str) -> String {
    shift_date(date, -i64::from(weekday(date)))
}

/// Photos per step of time. Automatic picks hours, days, months or years:
/// whichever gives a readable number of bars for the span of dates. Empty
/// steps in between are kept, so gaps in a trip show as gaps. Returns the
/// step drawn, and a fallback where the chosen step gave too many bars.
pub(super) fn timeline(
    spec: &ChartSpec,
    photos: &[Photo],
    measured: &dyn Fn(&Photo) -> Option<f64>,
) -> (ChartData, Option<TimeStep>, Option<Fallback>) {
    let dated = dated(spec, photos, measured);
    let (Some(first), Some(last)) = (dated.iter().map(|d| d.date.as_str()).min(), dated.iter().map(|d| d.date.as_str()).max()) else {
        return (ChartData::Upright(vec![]), None, None);
    };
    let (first, last) = (first.to_owned(), last.to_owned());
    let days = day_number(&last) - day_number(&first) + 1;
    let years = i64::from(year_of(&last)) - i64::from(year_of(&first)) + 1;
    let months = (years - 1) * 12 + i64::from(month_of(&last)) - i64::from(month_of(&first)) + 1;
    let mut step = match spec.every {
        TimeStep::Automatic if days <= 2 => TimeStep::Hour,
        TimeStep::Automatic if days <= 92 => TimeStep::Day,
        TimeStep::Automatic if years * 12 <= 72 => TimeStep::Month,
        TimeStep::Automatic => TimeStep::Year,
        chosen => chosen,
    };
    // A step that gives too many bars gives way to the next coarser one.
    let mut fallback = None;
    loop {
        let (bars, coarser) = match step {
            TimeStep::Hour => (days * 24, TimeStep::Day),
            TimeStep::Day => (days, TimeStep::Week),
            TimeStep::Week => (days / 7 + 2, TimeStep::Month),
            TimeStep::Month => (months, TimeStep::Year),
            TimeStep::Year | TimeStep::Automatic => break,
        };
        if bars <= MAX_TIME_BARS {
            break;
        }
        step = coarser;
        fallback = Some(Fallback::Coarser);
    }

    let mut tallies: HashMap<String, Tally> = HashMap::new();
    for photo in &dated {
        let key = match step {
            TimeStep::Hour => format!("{} {:02}", photo.date, photo.hour.unwrap_or(0)),
            TimeStep::Day => photo.date.clone(),
            TimeStep::Week => monday(&photo.date),
            TimeStep::Month => photo.date[..7].to_owned(),
            TimeStep::Year | TimeStep::Automatic => photo.date[..4].to_owned(),
        };
        tallies.entry(key).or_default().add(photo.measured);
    }
    let field = spec.field.as_str();
    let mut bars = Vec::new();
    let mut bar = |key: &str, label: String, detail: Option<String>, rules: Vec<Rule>| {
        let tally = tallies.remove(key).unwrap_or_default();
        bars.push(Bar { label, value: tally.value(spec.measure), count: tally.count, rules, detail, edge: None });
    };
    match step {
        TimeStep::Hour => {
            // An hour has no rule in the filter: these bars are read, not clicked.
            let mut date = first.clone();
            loop {
                for hour in 0..24 {
                    let label = if days > 1 { format!("{} {hour:02}:00", lang::date(&date)) } else { format!("{hour:02}:00") };
                    bar(&format!("{date} {hour:02}"), label, None, vec![]);
                }
                if date >= last {
                    break;
                }
                date = shift_date(&date, 1);
            }
        }
        TimeStep::Day => {
            let mut date = first.clone();
            loop {
                bar(&date, lang::date(&date), None, vec![Rule::new(field, "on", vec![date.clone()])]);
                if date >= last {
                    break;
                }
                date = shift_date(&date, 1);
            }
        }
        TimeStep::Week => {
            // Monday to Sunday, named after its Monday.
            let mut start = monday(&first);
            loop {
                let end = shift_date(&start, 6);
                let range = format!("{} – {}", lang::date(&start), lang::date(&end));
                bar(&start, lang::date(&start), Some(range), vec![Rule::new(field, "between", vec![start.clone(), end.clone()])]);
                if end >= last {
                    break;
                }
                start = shift_date(&start, 7);
            }
        }
        TimeStep::Month => {
            let (mut year, mut month) = (year_of(&first), month_of(&first));
            let end = &last[..7];
            loop {
                let key = format!("{year:04}-{month:02}");
                bar(&key, month_label(year, month), None, Span::Month { year, month }.rules(field));
                if key.as_str() >= end {
                    break;
                }
                (year, month) = if month == 12 { (year + 1, 1) } else { (year, month + 1) };
            }
        }
        TimeStep::Year | TimeStep::Automatic => {
            for year in year_of(&first)..=year_of(&last) {
                let key = format!("{year:04}");
                bar(&key, key.clone(), None, vec![Rule::new(field, "between", vec![format!("{key}-01-01"), format!("{key}-12-31")])]);
            }
        }
    }
    if step == TimeStep::Hour {
        trim_empty_ends(&mut bars);
    }
    (ChartData::Upright(bars), Some(step), fallback)
}

/// A typical year, week or day: the photos of all years summed by month,
/// by weekday or by hour. Every month, day or hour keeps its bar. No rule
/// in the filter says "every June", so these bars are read, not clicked.
pub(super) fn typical(spec: &ChartSpec, photos: &[Photo], measured: &dyn Fn(&Photo) -> Option<f64>) -> ChartData {
    let dated = dated(spec, photos, measured);
    if dated.is_empty() {
        return ChartData::Upright(vec![]);
    }
    let labels: Vec<(String, Option<String>)> = match spec.cycle {
        Cycle::Year => month_names().into_iter().map(|month| (month, None)).collect(),
        Cycle::Week => weekday_names().into_iter().map(|day| (day.to_owned(), None)).collect(),
        Cycle::Day => (0..24).map(|hour| (format!("{hour:02}:00"), Some(format!("{hour:02}:00–{:02}:00", (hour + 1) % 24)))).collect(),
    };
    let mut tallies: Vec<Tally> = labels.iter().map(|_| Tally::default()).collect();
    for photo in &dated {
        let slot = match spec.cycle {
            Cycle::Year => (month_of(&photo.date) as usize).checked_sub(1),
            Cycle::Week => Some(weekday(&photo.date) as usize),
            // A photo without a time of day has no hour to count under.
            Cycle::Day => photo.hour.map(|hour| hour as usize),
        };
        if let Some(tally) = slot.and_then(|slot| tallies.get_mut(slot)) {
            tally.add(photo.measured);
        }
    }
    let bars = labels.into_iter().zip(&tallies).map(|((label, detail), tally)| Bar { detail, ..Bar::new(label, tally, spec.measure, vec![]) });
    ChartData::Upright(bars.collect())
}

/// What a cell of a grid stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Span {
    /// An hour of a weekday (Monday is 0). No rule in the filter says it.
    Hour { weekday: u32, hour: u32 },
    Month { year: u32, month: u32 },
    Day { year: u32, month: u32, day: u32 },
}
impl Span {
    /// The rules that select the cell's photos; none for an hour of a weekday.
    pub fn rules(self, field: &str) -> Vec<Rule> {
        match self {
            Self::Hour { .. } => vec![],
            Self::Month { year, month } => {
                let key = format!("{year:04}-{month:02}");
                vec![Rule::new(field, "between", vec![format!("{key}-01"), format!("{key}-{:02}", days_in_month(year, month))])]
            }
            Self::Day { year, month, day } => vec![Rule::new(field, "on", vec![format!("{year:04}-{month:02}-{day:02}")])],
        }
    }
    /// The cell in words: "Mo 09:00–10:00", "Nov 2026", "Tu 10.11.2026".
    pub fn text(self) -> String {
        let weekdays = weekday_names();
        let named = |day: u32| weekdays.get(day as usize).copied().unwrap_or_default();
        match self {
            Self::Hour { weekday, hour } => format!("{} {hour:02}:00–{:02}:00", named(weekday), (hour + 1) % 24),
            Self::Month { year, month } => month_label(year, month),
            Self::Day { year, month, day } => {
                let date = format!("{year:04}-{month:02}-{day:02}");
                format!("{} {}", named(crate::filters::weekday(&date)), lang::date(&date))
            }
        }
    }
}

/// One cell: how many photos, and what it stands for. Kept small, because
/// a calendar has a cell per day; its rule and its words are made when the
/// cell is pointed at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub count: usize,
    pub span: Span,
}

/// Rows by columns of cells.
#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    /// Named beside the grid: the year of a row of months or of a calendar strip.
    pub title: String,
    /// A name per row; empty where rows go unnamed.
    pub rows: Vec<String>,
    /// A name per column; empty where the axis names none.
    pub columns: Vec<String>,
    /// Row by row; none where the grid has no cell, as before 1 January in
    /// the first week of a calendar.
    pub cells: Vec<Vec<Option<Cell>>>,
}

/// A heatmap: one grid, or a grid per year with the latest year first.
#[derive(Clone, Debug, PartialEq)]
pub struct Heat {
    pub grids: Vec<Grid>,
    /// How many grids a card shows at once; arrows reach the rest.
    pub page: usize,
}
impl Heat {
    fn cells(&self) -> impl Iterator<Item = &Cell> {
        self.grids.iter().flat_map(|grid| grid.cells.iter().flatten().flatten())
    }
    pub fn is_empty(&self) -> bool {
        self.cells().all(|cell| cell.count == 0)
    }
    /// The fullest cell's count, over every grid: one scale for all years.
    pub fn most(&self) -> usize {
        self.cells().map(|cell| cell.count).max().unwrap_or(0)
    }
}

/// The grid a heatmap chart asks for.
pub(super) fn heat(spec: &ChartSpec, photos: &[Photo]) -> ChartData {
    let dates: Vec<(String, Option<u32>)> = photos.iter().filter_map(|photo| date_and_hour(&raw_value(photo, &spec.field)?)).collect();
    if spec.layout == HeatLayout::WeekdayHour {
        let mut counts = [[0usize; 24]; 7];
        for (date, hour) in &dates {
            if let Some(hour) = hour {
                counts[weekday(date) as usize][*hour as usize] += 1;
            }
        }
        let cells = counts
            .iter()
            .enumerate()
            .map(|(day, row)| row.iter().enumerate().map(|(hour, count)| Some(Cell { count: *count, span: Span::Hour { weekday: day as u32, hour: hour as u32 } })).collect())
            .collect();
        let grid = Grid {
            title: String::new(),
            rows: weekday_names().into_iter().map(str::to_owned).collect(),
            columns: (0..24).map(|hour| if hour % 6 == 0 { format!("{hour:02}:00") } else { String::new() }).collect(),
            cells,
        };
        return ChartData::Heatmap(Heat { grids: vec![grid], page: 1 });
    }

    // A grid per year, the latest first.
    let mut per_day: HashMap<(u32, u32, u32), usize> = HashMap::new();
    for (date, _) in &dates {
        *per_day.entry((year_of(date), month_of(date), day_of(date))).or_default() += 1;
    }
    let mut with_photos: Vec<u32> = per_day.keys().map(|day| day.0).collect();
    with_photos.sort_unstable();
    with_photos.dedup();
    let years: Vec<u32> = match (with_photos.first(), with_photos.last()) {
        (Some(first), Some(last)) if ((last - first) as usize) < MAX_YEARS => (*first..=*last).rev().collect(),
        _ => with_photos.into_iter().rev().take(MAX_YEARS).collect(),
    };
    let months = month_names();
    let grids = years.into_iter().map(|year| {
        if spec.layout == HeatLayout::YearMonth {
            // One row of twelve months.
            let row = (1..=12u32)
                .map(|month| {
                    let count = (1..=days_in_month(year, month)).filter_map(|day| per_day.get(&(year, month, day))).sum();
                    Some(Cell { count, span: Span::Month { year, month } })
                })
                .collect();
            return Grid { title: year.to_string(), rows: vec![String::new()], columns: months.clone(), cells: vec![row] };
        }
        // A calendar strip: weeks as columns, Monday at the top, each month
        // named over the week its first day falls in.
        let offset = weekday(&format!("{year:04}-01-01")) as usize;
        let length: usize = (1..=12).map(|month| days_in_month(year, month) as usize).sum();
        let weeks = (length + offset).div_ceil(7);
        let mut cells = vec![vec![None; weeks]; 7];
        let mut columns = vec![String::new(); weeks];
        let mut at = offset;
        for month in 1..=12u32 {
            columns[at / 7] = months[month as usize - 1].clone();
            for day in 1..=days_in_month(year, month) {
                let count = per_day.get(&(year, month, day)).copied().unwrap_or(0);
                cells[at % 7][at / 7] = Some(Cell { count, span: Span::Day { year, month, day } });
                at += 1;
            }
        }
        Grid { title: year.to_string(), rows: vec![String::new(); 7], columns, cells }
    });
    let page = if spec.layout == HeatLayout::YearMonth { 12 } else { 2 };
    ChartData::Heatmap(Heat { grids: grids.collect(), page })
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
/// The twelve short month names.
fn month_names() -> Vec<String> {
    let names: Vec<&str> = t("calendar.months").split_whitespace().collect();
    (0..12).map(|month| names.get(month).copied().unwrap_or("?").to_owned()).collect()
}
fn month_label(year: u32, month: u32) -> String {
    let names = month_names();
    format!("{} {year}", names.get((month as usize).wrapping_sub(1)).map_or("?", String::as_str))
}
