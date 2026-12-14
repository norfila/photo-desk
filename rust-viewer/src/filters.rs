//! Library filters. A filter is a list of rules that must all match (AND);
//! the values inside one rule match any (OR). Rating, flag, file type, and
//! filename are rules like any metadata field, so they share the same
//! operators, chips, and wording. Stored filters use internal names only and
//! are independent of the interface language.

use crate::lang::{self, t, tf};
use crate::library::{extension, is_raw};
use crate::metadata::field_title;
use crate::types::Metadata;
use serde::Serialize;
use serde_json::Value;
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::RwLock;

pub const FLAGS: &[&str] = &["pick", "none", "reject"];

pub fn flag_label(key: &str) -> &'static str {
    match key {
        "pick" => t("flag.pick"),
        "reject" => t("flag.reject"),
        _ => t("flag.none"),
    }
}

/// The file type a photo is filtered by: its extension, with spelling
/// variants merged (JPEG → JPG, TIFF → TIF, HEIF → HEIC).
pub fn format_key(path: &Path) -> String {
    match extension(path).as_str() {
        "jpeg" | "jpe" | "jfif" => "jpg".into(),
        "tiff" => "tif".into(),
        "heif" | "hif" => "heic".into(),
        other => other.into(),
    }
}
/// How a stored file-type choice is shown: the extension in capitals, or the
/// name of one of the older family choices.
pub fn format_label(key: &str) -> String {
    match key {
        "heif" => "HEIC / AVIF".into(),
        "other" => t("type.other").into(),
        key => key.to_ascii_uppercase(),
    }
}
/// Older favorites stored families (raw, jpeg, …); newer ones store extensions.
fn format_matches(choice: &str, path: &Path) -> bool {
    choice == format_key(path) || choice == format_family(path)
}

pub fn format_family(path: &Path) -> &'static str {
    if is_raw(path) {
        return "raw";
    }
    match extension(path).as_str() {
        "jpg" | "jpeg" | "jpe" | "jfif" => "jpeg",
        "tif" | "tiff" => "tiff",
        "png" => "png",
        "heic" | "heif" | "hif" | "avif" => "heif",
        "gif" => "gif",
        "webp" => "webp",
        _ => "other",
    }
}

// ---------------------------------------------------------------------------
// Fields and rules

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    Number,
    Date,
    /// Stars, 0 (unrated) to 5.
    Rating,
    /// One of a few fixed choices: the flag, the file type.
    Choice,
    /// The GPS position, matched against an area of the map.
    Location,
}

/// Well-known fields, in the order they are suggested. The first four come
/// from the file and its review; the rest from the photo's metadata.
pub const FIELDS: &[(&str, Kind)] = &[
    ("rating", Kind::Rating),
    ("flag", Kind::Choice),
    ("type", Kind::Choice),
    ("filename", Kind::Text),
    ("camera", Kind::Text),
    ("lens", Kind::Text),
    ("captured_at", Kind::Date),
    ("iso", Kind::Number),
    ("focal_length", Kind::Number),
    ("aperture", Kind::Number),
    ("exposure", Kind::Number),
    ("exposure_compensation", Kind::Number),
    ("focal_length_35mm", Kind::Number),
    ("orientation", Kind::Text),
    ("keywords", Kind::Text),
    ("title", Kind::Text),
    ("description", Kind::Text),
    ("artist", Kind::Text),
    ("city", Kind::Text),
    ("country", Kind::Text),
    ("latitude", Kind::Text),
    ("location", Kind::Location),
    ("flash", Kind::Text),
    ("white_balance", Kind::Text),
    ("exposure_program", Kind::Text),
    ("metering_mode", Kind::Text),
    ("exposure_mode", Kind::Text),
    ("camera_make", Kind::Text),
    ("camera_model", Kind::Text),
    ("camera_serial", Kind::Text),
    ("lens_make", Kind::Text),
    ("lens_serial", Kind::Text),
    ("software", Kind::Text),
    ("copyright", Kind::Text),
    ("width", Kind::Number),
    ("height", Kind::Number),
];

pub fn field_kind(key: &str) -> Kind {
    FIELDS
        .iter()
        .find(|(k, _)| *k == key)
        .map_or(Kind::Text, |(_, kind)| *kind)
}
/// Fields answered by the file and its review, without reading metadata.
pub fn is_builtin(key: &str) -> bool {
    matches!(key, "rating" | "flag" | "type" | "filename")
}
pub fn field_label(key: &str) -> String {
    if FIELDS.iter().any(|(k, _)| *k == key) {
        if let Some(label) = lang::try_t(&format!("field.{key}")) {
            return label.to_owned();
        }
    }
    field_title(key)
}

// ---------------------------------------------------------------------------
// A photo's value for a field

/// Crop factors by camera name, for cameras that do not write a 35 mm
/// equivalent into their photos. Set from the preferences and held for the
/// whole program, like the date and number formats, so that the filter, its
/// value lists and the charts all read the same focal length.
#[cfg(not(test))]
static CROP_FACTORS: RwLock<BTreeMap<String, f64>> = RwLock::new(BTreeMap::new());
// Tests run side by side in one process: each gets a table of its own.
#[cfg(test)]
thread_local! {
    static CROP_FACTORS: RwLock<BTreeMap<String, f64>> = const { RwLock::new(BTreeMap::new()) };
}
#[cfg(not(test))]
fn with_crop_factors<T>(read: impl FnOnce(&RwLock<BTreeMap<String, f64>>) -> T) -> T {
    read(&CROP_FACTORS)
}
#[cfg(test)]
fn with_crop_factors<T>(read: impl FnOnce(&RwLock<BTreeMap<String, f64>>) -> T) -> T {
    CROP_FACTORS.with(read)
}
/// The crop factors that can be set: from a large medium format sensor
/// (0.5) to the smallest phone and webcam sensors.
pub const CROP_FACTOR_RANGE: std::ops::RangeInclusive<f64> = 0.3..=30.;

pub fn set_crop_factors(factors: &BTreeMap<String, f64>) {
    with_crop_factors(|table| {
        let mut held = table.write().unwrap_or_else(|e| e.into_inner());
        if *held != *factors {
            held.clone_from(factors);
        }
    });
}
fn crop_factor(camera: &str) -> Option<f64> {
    with_crop_factors(|table| table.read().unwrap_or_else(|e| e.into_inner()).get(camera).copied())
        .filter(|factor| factor.is_finite() && *factor > 0.)
}

/// A photo's focal length as 35 mm equivalent, and where it comes from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Equivalent {
    /// The file states it.
    Stated(f64),
    /// The focal length times the crop factor set for the camera.
    ByFactor(f64),
    /// There is a focal length, but nothing to convert it with.
    Unknown,
    /// The photo has no focal length.
    Absent,
}

/// A focal length above zero: some cameras write 0 for "not known".
fn focal(metadata: &Metadata, field: &str) -> Option<f64> {
    metadata.get(field).and_then(|raw| parse_number(field, raw)).filter(|v| *v > 0.)
}

pub fn equivalent_focal(metadata: &Metadata) -> Equivalent {
    if let Some(stated) = focal(metadata, "focal_length_35mm") {
        return Equivalent::Stated(stated);
    }
    let Some(length) = focal(metadata, "focal_length") else {
        return Equivalent::Absent;
    };
    match metadata.get("camera").and_then(|camera| crop_factor(camera.trim())) {
        Some(factor) => Equivalent::ByFactor((length * factor).round()),
        None => Equivalent::Unknown,
    }
}

/// What `field` says for a photo: the one lookup behind the filter, its
/// value lists and the charts. A focal length of 0 is no value, and the
/// 35 mm equivalent is worked out where the file leaves it out and the
/// camera has a crop factor.
pub fn metadata_value<'a>(metadata: &'a Metadata, field: &str) -> Option<Cow<'a, str>> {
    let stored = || metadata.get(field).map(|v| v.trim()).filter(|v| !v.is_empty()).map(Cow::Borrowed);
    match field {
        "focal_length_35mm" => match equivalent_focal(metadata) {
            Equivalent::Stated(_) => stored(),
            Equivalent::ByFactor(length) => Some(Cow::Owned(format!("{length:.0} mm"))),
            Equivalent::Unknown | Equivalent::Absent => None,
        },
        "focal_length" => focal(metadata, field).and_then(|_| stored()),
        _ => stored(),
    }
}

/// The GPS position's comparison "can be proposed".
pub const PROPOSABLE: &str = "proposable";
/// The comparisons a field offers, in menu order.
pub fn operators(field: &str) -> &'static [&'static str] {
    match field_kind(field) {
        Kind::Text if field == "filename" => &["contains", "not_contains", "is", "is_not"],
        Kind::Text => &["is", "is_not", "contains", "not_contains", "set", "empty"],
        Kind::Number => &["eq", "ne", "ge", "le", "gt", "lt", "between", "set", "empty"],
        Kind::Date => &["on", "before", "after", "between", "last_days", "set", "empty"],
        Kind::Rating => &["eq", "ge", "le", "gt", "lt", "ne"],
        Kind::Choice => &["is", "is_not"],
        Kind::Location => &["within", "set", "empty", PROPOSABLE],
    }
}
/// How a comparison is written: a symbol for numbers, words otherwise.
pub fn op_label(op: &str) -> &'static str {
    match op {
        "eq" => "=",
        "ne" => "≠",
        "ge" => "≥",
        "le" => "≤",
        "gt" => ">",
        "lt" => "<",
        "is" => t("op.is"),
        "is_not" => t("op.is_not"),
        "contains" => t("op.contains"),
        "not_contains" => t("op.not_contains"),
        "set" => t("op.set"),
        "empty" => t("op.empty"),
        "on" => t("op.on"),
        "before" => t("op.before"),
        "after" => t("op.after"),
        "between" => t("op.between"),
        "last_days" => t("op.last_days"),
        "within" => t("op.within"),
        PROPOSABLE => t("op.proposable"),
        _ => "?",
    }
}
/// How many value boxes an operator takes.
pub fn operand_count(op: &str) -> usize {
    match op {
        "set" | "empty" | PROPOSABLE => 0,
        "between" => 2,
        "within" => 4,
        _ => 1,
    }
}
/// Operators whose rule lists several values, any of which may match.
pub fn takes_list(op: &str) -> bool {
    matches!(op, "is" | "is_not")
}

/// What a rule is checked against: the file, its review, and its metadata.
#[derive(Clone, Copy)]
pub struct Photo<'a> {
    pub path: &'a Path,
    pub rating: u8,
    pub flag: &'a str,
    pub metadata: Option<&'a Metadata>,
    /// It has no position, and one can be proposed from a photo the same
    /// camera took shortly before or after. Only the folder as a whole can
    /// tell, so whoever builds the photo says it.
    pub proposable: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Rule {
    /// `rating`, `flag`, `type`, `filename`, or a metadata key: a summary
    /// field (`camera`) or a source tag (`EXIF/Photo/Flash`).
    pub field: String,
    pub op: String,
    /// `is` / `is not` list several values (any of them); `between` uses
    /// [minimum, maximum], either of which may be blank.
    pub values: Vec<String>,
    /// A paused rule stays in the filter but is not applied.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub paused: bool,
}

/// A rule as a chip shows it: the field, the comparison, and the value.
pub struct Parts {
    pub field: String,
    pub op: String,
    pub value: String,
}

impl Rule {
    pub fn new(field: &str, op: &str, values: Vec<String>) -> Self {
        Self {
            field: field.into(),
            op: op.into(),
            values,
            paused: false,
        }
    }
    pub fn kind(&self) -> Kind {
        field_kind(&self.field)
    }
    fn values(&self) -> impl Iterator<Item = &str> {
        self.values
            .iter()
            .map(|v| v.trim())
            .filter(|v| !v.is_empty())
    }
    /// Whether the rule constrains anything yet (an unfinished rule matches all).
    pub fn is_complete(&self) -> bool {
        operand_count(&self.op) == 0 || self.values().next().is_some()
    }
    /// Complete and not paused.
    pub fn applies(&self) -> bool {
        !self.paused && self.is_complete()
    }
    /// The rule that excludes what this one selects, where one exists
    /// (Alt+Enter in the filter search).
    pub fn negated(&self) -> Option<Rule> {
        let op = match self.op.as_str() {
            "is" => "is_not",
            "is_not" => "is",
            "contains" => "not_contains",
            "not_contains" => "contains",
            "eq" => "ne",
            "ne" => "eq",
            "ge" => "lt",
            "lt" => "ge",
            "le" => "gt",
            "gt" => "le",
            "set" => "empty",
            "empty" => "set",
            _ => return None,
        };
        Some(Rule { op: op.into(), ..self.clone() })
    }
    pub fn matches(&self, photo: &Photo, today: &str) -> bool {
        if !self.applies() {
            return true;
        }
        let negative = matches!(self.op.as_str(), "is_not" | "not_contains" | "ne");
        match self.field.as_str() {
            "rating" => {
                let Some(wanted) = self.values().next().and_then(|v| v.parse::<u8>().ok()) else {
                    return true;
                };
                return compare(&self.op, f64::from(photo.rating), Some(f64::from(wanted)), None);
            }
            "flag" => {
                return self.values().any(|v| v == photo.flag) != negative;
            }
            "type" => {
                return self.values().any(|v| format_matches(&v.to_ascii_lowercase(), photo.path)) != negative;
            }
            "filename" => {
                let name = photo.path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
                return self.text_matches(&[name]);
            }
            "location" => {
                let at = photo.metadata.and_then(coordinates);
                return match self.op.as_str() {
                    "set" => at.is_some(),
                    "empty" => at.is_none(),
                    PROPOSABLE => photo.proposable,
                    _ => match (Area::from_values(&self.values), at) {
                        (Some(area), Some(at)) => area.contains(at),
                        (Some(_), None) => false,
                        (None, _) => true,
                    },
                };
            }
            _ => {}
        }
        let raw = photo.metadata.and_then(|m| metadata_value(m, &self.field));
        let raw = raw.as_deref();
        match self.op.as_str() {
            "set" => return raw.is_some(),
            "empty" => return raw.is_none(),
            _ => {}
        }
        // Photos without the value never match a positive rule, and are
        // certainly not the excluded value.
        let Some(raw) = raw else {
            return negative;
        };
        match self.kind() {
            Kind::Number => {
                let Some(have) = parse_number(&self.field, raw) else {
                    return negative;
                };
                let number = |index: usize| self.values.get(index).and_then(|v| parse_number(&self.field, v));
                compare(&self.op, have, number(0), number(1))
            }
            Kind::Date => {
                let Some(have) = normalize_date(raw) else {
                    return false;
                };
                let date = |index: usize| self.values.get(index).and_then(|v| normalize_date(v));
                match self.op.as_str() {
                    "on" => date(0).is_none_or(|d| have == d),
                    "before" => date(0).is_none_or(|d| have < d),
                    "after" => date(0).is_none_or(|d| have > d),
                    "between" => {
                        date(0).is_none_or(|d| have >= d) && date(1).is_none_or(|d| have <= d)
                    }
                    "last_days" => match self.values.first().and_then(|v| v.trim().parse::<i64>().ok()) {
                        Some(days) if days > 0 => have >= shift_date(today, 1 - days) && have.as_str() <= today,
                        _ => true,
                    },
                    _ => true,
                }
            }
            _ => self.text_matches(&text_values(&self.field, raw)),
        }
    }
    fn text_matches(&self, have: &[String]) -> bool {
        let wanted: Vec<String> = self.values().map(str::to_lowercase).collect();
        let equal = wanted.iter().any(|w| have.iter().any(|h| h == w));
        let contains = wanted.iter().any(|w| have.iter().any(|h| h.contains(w.as_str())));
        match self.op.as_str() {
            "is" => equal,
            "is_not" => !equal,
            "contains" => contains,
            "not_contains" => !contains,
            _ => true,
        }
    }
    /// One value as it is shown: flags and file types by name, dates in the
    /// language's format, everything else as typed.
    pub fn value_label(&self, value: &str) -> String {
        value_label(&self.field, value)
    }
    pub fn parts(&self) -> Parts {
        let values: Vec<&str> = self.values().collect();
        let quoted = self.kind() == Kind::Text;
        let list = |separator: &str| {
            values
                .iter()
                .map(|v| {
                    let label = self.value_label(v);
                    if quoted { format!("“{label}”") } else { label }
                })
                .collect::<Vec<_>>()
                .join(separator)
        };
        let field = if self.field == "rating" { "★".to_owned() } else { field_label(&self.field) };
        let op = op_label(&self.op).to_owned();
        let value = match self.op.as_str() {
            "set" | "empty" | PROPOSABLE => String::new(),
            _ if !self.is_complete() => "…".into(),
            "between" => {
                let bound = |index: usize| {
                    self.values
                        .get(index)
                        .map(|v| v.trim())
                        .filter(|v| !v.is_empty())
                        .map(|v| self.value_label(v))
                };
                match (bound(0), bound(1)) {
                    (Some(low), Some(high)) => format!("{low}–{high}"),
                    (Some(low), None) => tf("rule.from", &[("value", &low)]),
                    (None, Some(high)) => tf("rule.up_to", &[("value", &high)]),
                    _ => "…".into(),
                }
            }
            "within" => Area::from_values(&self.values).map(|area| area.label()).unwrap_or_else(|| "…".into()),
            "last_days" => {
                let days = values.first().copied().unwrap_or_default();
                if days == "1" {
                    t("rule.today").into()
                } else {
                    tf("rule.days", &[("count", days)])
                }
            }
            _ if self.kind() == Kind::Choice => list(" / "),
            _ if takes_list(&self.op) || self.kind() == Kind::Text => list(t("list.or")),
            _ => values.first().map(|v| self.value_label(v)).unwrap_or_default(),
        };
        Parts { field, op, value }
    }
    /// Short description for tooltips, presets, and the toolbar, e.g. "ISO ≤ 800".
    pub fn describe(&self) -> String {
        let parts = self.parts();
        match (self.field.as_str(), self.op.as_str()) {
            ("rating", "eq") if self.values().next() == Some("0") => t("rating.unrated").into(),
            ("flag" | "type", "is") => parts.value,
            ("flag" | "type", "is_not") => tf("rule.not", &[("values", &parts.value)]),
            (_, "set" | "empty" | PROPOSABLE) => format!("{} {}", parts.field, parts.op),
            // "ISO 100–800", "Capture date: today".
            (_, "between") => format!("{} {}", parts.field, parts.value),
            (_, "last_days") => format!("{}: {}", parts.field, parts.value),
            _ if !self.is_complete() => format!("{} …", parts.field),
            _ => format!("{} {} {}", parts.field, parts.op, parts.value),
        }
    }
}

pub fn value_label(field: &str, value: &str) -> String {
    match field {
        "flag" => flag_label(value).to_owned(),
        "type" => format_label(&value.to_ascii_lowercase()),
        _ if field_kind(field) == Kind::Date => {
            normalize_date(value).map_or_else(|| value.to_owned(), |d| lang::date(&d))
        }
        _ if field_kind(field) == Kind::Number => lang::decimal(value.trim()),
        _ => value.to_owned(),
    }
}

fn compare(op: &str, have: f64, first: Option<f64>, second: Option<f64>) -> bool {
    let close = |a: f64, b: f64| (a - b).abs() <= 1e-6 * a.abs().max(b.abs()).max(1.);
    match op {
        "eq" => first.is_none_or(|v| close(have, v)),
        "ne" => first.is_none_or(|v| !close(have, v)),
        "ge" => first.is_none_or(|v| have >= v || close(have, v)),
        "le" => first.is_none_or(|v| have <= v || close(have, v)),
        "gt" => first.is_none_or(|v| have > v && !close(have, v)),
        "lt" => first.is_none_or(|v| have < v && !close(have, v)),
        "between" => {
            first.is_none_or(|v| have >= v || close(have, v))
                && second.is_none_or(|v| have <= v || close(have, v))
        }
        _ => true,
    }
}

/// Lower-case values to compare; keyword lists are compared item by item.
pub fn text_values(field: &str, raw: &str) -> Vec<String> {
    if field == "keywords" || field.ends_with("Keywords") || field.contains("dc:subject") {
        raw.split([',', ';'])
            .map(|v| v.trim().to_lowercase())
            .filter(|v| !v.is_empty())
            .collect()
    } else {
        vec![raw.to_lowercase()]
    }
}

fn is_shutter(field: &str) -> bool {
    field == "exposure" || field.ends_with("ExposureTime")
}

/// Numbers as photographers write them: "f/2.8", "50 mm", "-0.7 EV",
/// "1/250 s" (shutter speeds in seconds), "ISO 12,800".
pub fn parse_number(field: &str, text: &str) -> Option<f64> {
    let text = text.trim().replace('−', "-");
    if is_shutter(field) {
        let cleaned: String = text
            .chars()
            .filter(|c| c.is_ascii_digit() || matches!(c, '/' | '.' | ','))
            .collect::<String>()
            .replace(',', ".");
        if let Some((a, b)) = cleaned.split_once('/') {
            let (a, b) = (a.parse::<f64>().ok()?, b.parse::<f64>().ok()?);
            return (b != 0.).then(|| a / b).filter(|v| v.is_finite());
        }
        return cleaned.parse::<f64>().ok().filter(|v| v.is_finite());
    }
    let start = text.find(|c: char| c.is_ascii_digit())?;
    let negative = text[..start].trim_end().ends_with('-');
    let number: String = text[start..]
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == ',' || *c == '.')
        .collect();
    // "12,800" groups thousands; "2,8" is a German decimal comma.
    let number = match number.split_once(',') {
        Some((_, tail)) if tail.len() == 3 && !tail.contains('.') => number.replace(',', ""),
        _ => number.replace(',', "."),
    };
    let value = number.parse::<f64>().ok().filter(|v| v.is_finite())?;
    Some(if negative { -value } else { value })
}
/// A metadata value as it is written into a number rule: "1/250 s" → "1/250",
/// "f/2.8" → "2.8", "50.0 mm" → "50".
pub fn number_text(field: &str, raw: &str) -> String {
    if is_shutter(field) {
        return raw
            .chars()
            .filter(|c| c.is_ascii_digit() || matches!(c, '/' | '.'))
            .collect();
    }
    match parse_number(field, raw) {
        Some(value) => {
            let text = format!("{value:.3}");
            text.trim_end_matches('0').trim_end_matches('.').to_owned()
        }
        None => raw.trim().to_owned(),
    }
}

// ---------------------------------------------------------------------------
// Filter

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PhotoFilter {
    /// Off keeps the rules but shows every photo (Lightroom's Ctrl+L).
    pub enabled: bool,
    pub rules: Vec<Rule>,
}
impl Default for PhotoFilter {
    fn default() -> Self {
        Self {
            enabled: true,
            rules: Vec::new(),
        }
    }
}

impl PhotoFilter {
    pub fn with(rules: Vec<Rule>) -> Self {
        Self { enabled: true, rules }
    }
    /// There is something to switch on or off.
    pub fn has_rules(&self) -> bool {
        self.rules.iter().any(Rule::is_complete)
    }
    /// The filter currently hides photos (or would, if any did not match).
    pub fn active(&self) -> bool {
        self.enabled && self.rules.iter().any(Rule::applies)
    }
    /// A rule asks which photos could get a position proposed.
    pub fn asks_proposable(&self) -> bool {
        self.enabled && self.rules.iter().any(|rule| rule.applies() && rule.field == "location" && rule.op == PROPOSABLE)
    }
    pub fn needs_metadata(&self) -> bool {
        self.enabled && self.rules.iter().any(|r| r.applies() && !is_builtin(&r.field))
    }
    pub fn matches(&self, photo: &Photo, today: &str) -> bool {
        !self.enabled || self.rules.iter().all(|rule| rule.matches(photo, today))
    }
    /// The first rule on `field` with one of `ops`.
    pub fn find(&self, field: &str, ops: &[&str]) -> Option<usize> {
        self.rules
            .iter()
            .position(|r| r.field == field && ops.contains(&r.op.as_str()))
    }

    /// Accept saved filters from every version and recover valid parts of
    /// damaged ones. Earlier versions stored rating, flags, file types, the
    /// filename text, and a few metadata fields as fixed members; all of them
    /// become rules.
    pub fn from_value(value: &Value) -> Self {
        let mut filter = Self::default();
        let Some(object) = value.as_object() else {
            return filter;
        };
        if let Some(enabled) = object.get("enabled").and_then(Value::as_bool) {
            filter.enabled = enabled;
        }
        let text = |key: &str| {
            object
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .chars()
                .take(256)
                .collect::<String>()
        };
        // Every word of the old filename box had to appear.
        for word in text("text").split_whitespace() {
            filter.rules.push(Rule::new("filename", "contains", vec![word.to_owned()]));
        }
        let stars = object
            .get("rating")
            .and_then(Value::as_i64)
            .map_or(3, |r| r.clamp(0, 5))
            .to_string();
        let rating = match text("rating_mode").as_str() {
            "unrated" => Some(("eq", "0".to_owned())),
            "equal" => Some(("eq", stars)),
            "at_least" => Some(("ge", stars)),
            "at_most" => Some(("le", stars)),
            "greater" => Some(("gt", stars)),
            "less" => Some(("lt", stars)),
            "not_equal" => Some(("ne", stars)),
            _ => None,
        };
        if let Some((op, stars)) = rating {
            filter.rules.push(Rule::new("rating", op, vec![stars]));
        }
        let flags: Vec<String> = FLAGS
            .iter()
            .filter(|flag| {
                object
                    .get("flags")
                    .and_then(Value::as_array)
                    .is_some_and(|values| values.iter().any(|v| v.as_str() == Some(flag)))
            })
            .map(|flag| (*flag).to_owned())
            .collect();
        if !flags.is_empty() && flags.len() < FLAGS.len() {
            filter.rules.push(Rule::new("flag", "is", flags));
        }
        let formats = object
            .get("formats")
            .and_then(Value::as_array)
            .map(|values| valid_formats(values.iter().filter_map(Value::as_str)))
            .unwrap_or_default();
        if !formats.is_empty() {
            filter.rules.push(Rule::new("type", "is", formats));
        }
        if let Some(rules) = object.get("rules").and_then(Value::as_array) {
            for rule in rules.iter().take(32) {
                let field = rule["field"].as_str().unwrap_or_default().trim();
                let op = rule["op"].as_str().unwrap_or_default();
                if field.is_empty() || field.len() > 160 || !operators(field).contains(&op) {
                    continue;
                }
                let mut values: Vec<String> = rule["values"]
                    .as_array()
                    .map(|values| {
                        values
                            .iter()
                            .filter_map(Value::as_str)
                            .take(16)
                            .map(|v| v.chars().take(256).collect::<String>())
                            .collect()
                    })
                    .unwrap_or_default();
                match field {
                    "rating" => values.retain(|v| v.trim().parse::<u8>().is_ok_and(|r| r <= 5)),
                    "flag" => values.retain(|v| FLAGS.contains(&v.as_str())),
                    "type" => values = valid_formats(values.iter().map(String::as_str)),
                    _ => {}
                }
                filter.rules.push(Rule {
                    paused: rule["paused"].as_bool().unwrap_or(false),
                    ..Rule::new(field, op, values)
                });
            }
        }
        for (key, field) in [("camera", "camera"), ("lens", "lens")] {
            let value = text(key);
            if !value.is_empty() {
                filter.rules.push(Rule::new(field, "contains", vec![value]));
            }
        }
        let orientation = text("orientation");
        if ["landscape", "portrait", "square"].contains(&orientation.as_str()) {
            filter.rules.push(Rule::new("orientation", "is", vec![orientation]));
        }
        let number = |key: &str| {
            object
                .get(key)
                .and_then(Value::as_i64)
                .map(|v| v.clamp(0, 10_000_000))
                .filter(|v| *v > 0)
        };
        let (low, high) = (number("iso_min"), number("iso_max"));
        if low.is_some() || high.is_some() {
            filter.rules.push(Rule::new(
                "iso",
                "between",
                vec![
                    low.map(|v| v.to_string()).unwrap_or_default(),
                    high.map(|v| v.to_string()).unwrap_or_default(),
                ],
            ));
        }
        let from = normalize_date(&text("date_from"));
        let to = normalize_date(&text("date_to"));
        if from.is_some() || to.is_some() {
            filter.rules.push(Rule::new(
                "captured_at",
                "between",
                vec![from.unwrap_or_default(), to.unwrap_or_default()],
            ));
        }
        filter.rules.truncate(32);
        filter
    }

    /// Trim values and drop unfinished rules, as stored in presets.
    pub fn normalized(&self) -> Self {
        let mut filter = Self::from_value(&serde_json::to_value(self).unwrap_or(Value::Null));
        for rule in &mut filter.rules {
            for value in &mut rule.values {
                *value = value.trim().to_owned();
            }
            if operand_count(&rule.op) == 1 {
                rule.values.retain(|v| !v.is_empty());
            }
            // Dates typed the German way are stored like all others.
            if rule.kind() == Kind::Date && rule.op != "last_days" {
                for value in &mut rule.values {
                    if let Some(date) = normalize_date(value) {
                        *value = date;
                    }
                }
            }
        }
        filter.rules.retain(Rule::is_complete);
        filter
    }
    /// The rules as a preset stores them: finished, switched on, none paused.
    pub fn criteria(&self) -> Self {
        let mut filter = self.normalized();
        filter.enabled = true;
        filter.rules.retain(|rule| !rule.paused);
        filter
    }

    pub fn summary(&self) -> String {
        let parts: Vec<String> = self.rules.iter().filter(|r| r.applies()).map(Rule::describe).collect();
        if parts.is_empty() {
            t("filter.all").into()
        } else {
            parts.join(" · ")
        }
    }
}

fn valid_formats<'a>(values: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut formats: Vec<String> = Vec::new();
    for value in values.take(32) {
        let value = value.trim().to_ascii_lowercase();
        let valid = !value.is_empty() && value.len() <= 6 && value.chars().all(|c| c.is_ascii_alphanumeric());
        if valid && !formats.contains(&value) {
            formats.push(value);
        }
    }
    formats
}

/// Add "field op value" to a filter; further values for the same field and
/// "is" / "is not" join the existing rule (any of them).
pub fn add_value_rule(filter: &mut PhotoFilter, field: &str, value: &str, op: &str) {
    let value = value.trim();
    if value.is_empty() {
        return;
    }
    let value = match field_kind(field) {
        Kind::Date => normalize_date(value).unwrap_or_else(|| value.to_owned()),
        Kind::Number => number_text(field, value),
        _ => value.to_owned(),
    };
    if takes_list(op) {
        if let Some(rule) = filter.rules.iter_mut().find(|r| r.field == field && r.op == op) {
            if !rule.values.iter().any(|v| v.trim().eq_ignore_ascii_case(&value)) {
                rule.values.retain(|v| !v.trim().is_empty());
                rule.values.push(value);
            }
            rule.paused = false;
            return;
        }
    }
    filter.rules.push(Rule::new(field, op, vec![value]));
}

// ---------------------------------------------------------------------------
// GPS positions

/// A photo's position as (latitude, longitude) in signed degrees, from the
/// summary fields ("48.858370° N", "2.294481° E").
pub fn coordinates(metadata: &Metadata) -> Option<(f64, f64)> {
    let latitude = parse_coordinate(metadata.get("latitude")?, 'S')?;
    let longitude = parse_coordinate(metadata.get("longitude")?, 'W')?;
    ((-90.0..=90.0).contains(&latitude) && (-180.0..=180.0).contains(&longitude)).then_some((latitude, longitude))
}
/// "48.858370° N" → 48.85837; "33.86° S" → -33.86. A plain signed number
/// is accepted too.
pub fn parse_coordinate(text: &str, negative: char) -> Option<f64> {
    let text = text.trim();
    let number: String = text
        .chars()
        .take_while(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+'))
        .collect();
    let value = number.parse::<f64>().ok().filter(|v| v.is_finite())?;
    let south_or_west = text.trim_end().ends_with(negative);
    Some(if south_or_west { -value.abs() } else { value })
}

/// An area of the map, as a "within" rule stores it: south, west, north,
/// east in signed degrees. West greater than east crosses the date line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub south: f64,
    pub west: f64,
    pub north: f64,
    pub east: f64,
}
impl Area {
    pub fn from_values(values: &[String]) -> Option<Self> {
        let number = |index: usize| values.get(index).and_then(|v| v.trim().parse::<f64>().ok()).filter(|v| v.is_finite());
        let area = Self { south: number(0)?, west: number(1)?, north: number(2)?, east: number(3)? };
        (area.south <= area.north).then_some(area)
    }
    pub fn values(&self) -> Vec<String> {
        [self.south, self.west, self.north, self.east].iter().map(|v| format!("{v:.5}")).collect()
    }
    pub fn contains(&self, (latitude, longitude): (f64, f64)) -> bool {
        let across = if self.west <= self.east {
            (self.west..=self.east).contains(&longitude)
        } else {
            longitude >= self.west || longitude <= self.east
        };
        (self.south..=self.north).contains(&latitude) && across
    }
    /// "48.1–48.3° N, 11.4–11.7° E", with as many decimals as the size needs.
    pub fn label(&self) -> String {
        let span = (self.north - self.south).abs().max((self.east - self.west).abs());
        let digits = if span >= 10. { 0 } else if span >= 1. { 1 } else if span >= 0.1 { 2 } else { 3 };
        let range = |low: f64, high: f64, positive: &str, negative: &str| {
            let side = |v: f64| if v < 0. { negative } else { positive };
            let number = |v: f64| lang::decimal(&format!("{:.digits$}", v.abs()));
            if side(low) == side(high) {
                let (a, b) = if low < 0. { (high, low) } else { (low, high) };
                format!("{}–{}° {}", number(a), number(b), side(low))
            } else {
                format!("{}° {}–{}° {}", number(low), side(low), number(high), side(high))
            }
        };
        format!(
            "{}, {}",
            range(self.south, self.north, t("map.north"), t("map.south")),
            range(self.west, self.east, t("map.east"), t("map.west"))
        )
    }
}

// ---------------------------------------------------------------------------
// Dates

/// A date as `YYYY-MM-DD`, which compares lexicographically. Accepts ISO
/// dates, EXIF dates (colons), slashes, and day-first dates with dots as
/// written in German ("12.11.2026", "1.3.2026").
pub fn normalize_date(value: &str) -> Option<String> {
    let value = value.trim();
    let dotted: Vec<&str> = value.split('.').collect();
    if dotted.len() == 3 && dotted[2].trim().len() == 4 && dotted[0].len() <= 2 {
        let day = dotted[0].trim().parse::<u32>().ok()?;
        let month = dotted[1].trim().parse::<u32>().ok()?;
        let year = dotted[2].trim().parse::<u32>().ok()?;
        return valid_date(year, month, day);
    }
    // "28/11/2026", or month first where the date format in use says so.
    let slashed: Vec<&str> = value.split('/').collect();
    if slashed.len() == 3 && slashed[2].trim().len() == 4 && slashed[0].len() <= 2 {
        let first = slashed[0].trim().parse::<u32>().ok()?;
        let second = slashed[1].trim().parse::<u32>().ok()?;
        let year = slashed[2].trim().parse::<u32>().ok()?;
        let (day, month) = if lang::month_first() { (second, first) } else { (first, second) };
        return valid_date(year, month, day);
    }
    let text: String = value
        .chars()
        .take(10)
        .map(|c| if c == ':' || c == '.' || c == '/' { '-' } else { c })
        .collect();
    if text.len() != 10 || text.as_bytes()[4] != b'-' || text.as_bytes()[7] != b'-' {
        return None;
    }
    valid_date(text[..4].parse().ok()?, text[5..7].parse().ok()?, text[8..10].parse().ok()?)
}
fn valid_date(year: u32, month: u32, day: u32) -> Option<String> {
    if year == 0 || !(1..=12).contains(&month) || day == 0 || day > days_in_month(year, month) {
        return None;
    }
    Some(format!("{year:04}-{month:02}-{day:02}"))
}
pub fn days_in_month(year: u32, month: u32) -> u32 {
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

pub fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = year - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let yoe = year - era * 400;
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}
fn civil_from_days(days: i64) -> String {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}
/// `date` (YYYY-MM-DD) moved by `days`.
pub fn shift_date(date: &str, days: i64) -> String {
    let parts: Vec<i64> = date.split('-').filter_map(|p| p.parse().ok()).collect();
    if parts.len() != 3 {
        return date.to_owned();
    }
    civil_from_days(days_from_civil(parts[0], parts[1], parts[2]) + days)
}
/// Day of the week of a `YYYY-MM-DD` date, Monday = 0.
pub fn weekday(date: &str) -> u32 {
    let parts: Vec<i64> = date.split('-').filter_map(|p| p.parse().ok()).collect();
    if parts.len() != 3 {
        return 0;
    }
    // 1970-01-01 was a Thursday.
    (days_from_civil(parts[0], parts[1], parts[2]) + 3).rem_euclid(7) as u32
}
/// Today's date on this computer's clock (UTC; photos rarely straddle midnight).
pub fn today() -> String {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    civil_from_days(seconds.div_euclid(86_400))
}

// ---------------------------------------------------------------------------
// Suggestions

/// Distinct values per field across a folder's photos, with photo counts.
#[derive(Default)]
pub struct Facets {
    fields: Vec<(String, Vec<(String, usize)>)>,
    /// Lower-case file names, for counting "filename contains".
    names: Vec<String>,
}

/// Lightroom's develop settings that say something about the photo rather
/// than a slider: edited in Lightroom, cropped, black and white, and the
/// camera profile. Only the photo's own: the same names inside a preset
/// (`crs:Look`) describe the preset.
const LIGHTROOM_FACTS: [&str; 4] = ["crs:HasSettings", "crs:HasCrop", "crs:ConvertToGrayscale", "crs:CameraProfile"];

/// Whether a metadata key is worth filtering on (not unique per photo, not
/// a file-system or rendering detail). XMP's media management fields are
/// editing history and per-photo document IDs. Camera Raw's (`crs:`) are
/// Lightroom's develop settings, the position of every slider; of those only
/// a few facts about the photo stay (see `LIGHTROOM_FACTS`).
pub fn filterable(key: &str) -> bool {
    !matches!(
        key,
        "path" | "file_name" | "file_bytes" | "file_size" | "file_created_at" | "file_modified_at"
            | "file_accessed_at" | "modified_at" | "digitized_at" | "exif_orientation"
            | "display_dimensions" | "histogram" | "decoder" | "rendering" | "frame_count"
    ) && !is_builtin(key)
        && !key.starts_with("Metadata/")
        && !key.contains("xmpMM:")
        && (!key.contains("crs:") || key.split_once('/').is_some_and(|(_, name)| LIGHTROOM_FACTS.contains(&name)))
        && !key.ends_with("DateTime")
        && !key.ends_with("DateTimeOriginal")
        && !key.ends_with("DateTimeDigitized")
        && !key.contains("SubSec")
}

impl Facets {
    pub fn build<'a>(photos: impl Iterator<Item = Photo<'a>>) -> Self {
        let mut counts: HashMap<String, HashMap<String, usize>> = HashMap::new();
        let mut names = Vec::new();
        fn add(counts: &mut HashMap<String, HashMap<String, usize>>, key: &str, value: String) {
            *counts.entry(key.to_owned()).or_default().entry(value).or_default() += 1;
        }
        for photo in photos {
            names.push(photo.path.file_name().unwrap_or_default().to_string_lossy().to_lowercase());
            add(&mut counts, "type", format_key(photo.path));
            add(&mut counts, "flag", photo.flag.to_owned());
            add(&mut counts, "rating", photo.rating.to_string());
            for (key, value) in photo.metadata.into_iter().flatten() {
                let value = value.trim();
                if value.is_empty() || value.len() > 100 || value.starts_with("Opaque binary") || !filterable(key) {
                    continue;
                }
                if key == "focal_length" || key == "focal_length_35mm" {
                    // Counted below, as the filter reads them.
                } else if key == "captured_at" {
                    if let Some(day) = normalize_date(value) {
                        add(&mut counts, key, day);
                    }
                } else if key == "keywords" {
                    for word in value.split([',', ';']).map(str::trim).filter(|w| !w.is_empty()) {
                        add(&mut counts, key, word.to_owned());
                    }
                } else {
                    add(&mut counts, key, value.to_owned());
                }
            }
            if let Some(metadata) = photo.metadata {
                for field in ["focal_length", "focal_length_35mm"] {
                    if let Some(value) = metadata_value(metadata, field) {
                        add(&mut counts, field, value.into_owned());
                    }
                }
            }
        }
        let mut fields: Vec<(String, Vec<(String, usize)>)> = counts
            .into_iter()
            .map(|(key, values)| {
                let mut values: Vec<_> = values.into_iter().collect();
                values.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
                // Days and numbers are shown as a whole (calendar, slider).
                values.truncate(if field_kind(&key) == Kind::Text { 400 } else { 5000 });
                (key, values)
            })
            .collect();
        let rank = |key: &str| FIELDS.iter().position(|(k, _)| *k == key).unwrap_or(usize::MAX);
        fields.sort_by(|a, b| rank(&a.0).cmp(&rank(&b.0)).then_with(|| a.0.cmp(&b.0)));
        Self { fields, names }
    }
    /// Field keys present in the folder, well-known fields first.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.fields.iter().map(|(k, _)| k.as_str())
    }
    /// A field's values, most common first.
    pub fn values(&self, field: &str) -> &[(String, usize)] {
        self.fields
            .iter()
            .find(|(k, _)| k == field)
            .map_or(&[], |(_, v)| v.as_slice())
    }
    pub fn count(&self, field: &str, value: &str) -> usize {
        self.values(field).iter().find(|(v, _)| v == value).map_or(0, |(_, c)| *c)
    }
    /// A number field's distinct values in ascending order: the number, how
    /// it is written into a rule, and how many photos have it.
    pub fn numbers(&self, field: &str) -> Vec<(f64, String, usize)> {
        let mut numbers: Vec<(f64, String, usize)> = Vec::new();
        for (raw, count) in self.values(field) {
            let Some(number) = parse_number(field, raw) else {
                continue;
            };
            match numbers.iter_mut().find(|(n, _, _)| (*n - number).abs() <= 1e-9 * number.abs().max(1.)) {
                Some(existing) => existing.2 += count,
                None => numbers.push((number, number_text(field, raw), *count)),
            }
        }
        numbers.sort_by(|a, b| a.0.total_cmp(&b.0));
        numbers
    }
    fn names_containing(&self, text: &str) -> usize {
        self.names.iter().filter(|name| name.contains(text)).count()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Suggestion {
    /// Choose this field: list its values, or open its rule to edit.
    Field { field: String },
    /// Add this rule; `count` photos in the folder match it.
    Rule { rule: Rule, count: Option<usize> },
}

/// "iso<=800", ">=3" (stars), "f>2.8": a number or rating rule typed as a
/// comparison. The part before the operator names the field by the start of
/// its label; without it the rule is about the rating.
pub fn parse_expression(query: &str) -> Option<Rule> {
    let query = query.trim();
    let (at, symbol, op) = [
        (">=", "ge"), ("=>", "ge"), ("<=", "le"), ("=<", "le"), ("!=", "ne"), ("<>", "ne"),
        ("≥", "ge"), ("≤", "le"), ("≠", "ne"), (">", "gt"), ("<", "lt"), ("=", "eq"),
    ]
    .iter()
    .filter_map(|(symbol, op)| query.find(symbol).map(|at| (at, *symbol, *op)))
    // The earliest operator; of two at the same place, the longer one.
    .min_by_key(|(at, symbol, _)| (*at, usize::MAX - symbol.len()))?;
    let name = query[..at].trim().to_lowercase();
    let value = query[at + symbol.len()..].trim();
    if value.is_empty() {
        return None;
    }
    let field = if name.is_empty() || name == "★" {
        "rating"
    } else {
        FIELDS
            .iter()
            .filter(|(_, kind)| matches!(kind, Kind::Number | Kind::Rating))
            .map(|(key, _)| *key)
            .find(|key| field_label(key).to_lowercase().starts_with(&name) || key.starts_with(&name))?
    };
    if field == "rating" {
        let stars = value.parse::<u8>().ok().filter(|s| *s <= 5)?;
        return Some(Rule::new("rating", op, vec![stars.to_string()]));
    }
    parse_number(field, value)?;
    Some(Rule::new(field, op, vec![value.to_owned()]))
}

/// What the filter search offers for the typed text, best first: the first
/// entry is what Enter adds.
pub fn suggest(facets: &Facets, query: &str, limit: usize) -> Vec<Suggestion> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return ["rating", "flag", "type", "camera", "lens", "captured_at", "iso", "focal_length"]
            .iter()
            .take(limit)
            .map(|f| Suggestion::Field { field: (*f).into() })
            .collect();
    }
    let mut list: Vec<Suggestion> = Vec::new();
    if let Some(rule) = parse_expression(&query) {
        list.push(Suggestion::Rule { rule, count: None });
    }
    if t("rating.unrated").to_lowercase().starts_with(&query) {
        list.push(Suggestion::Rule {
            rule: Rule::new("rating", "eq", vec!["0".into()]),
            count: Some(facets.count("rating", "0")),
        });
    }
    // Fields whose name matches, catalog fields first, then fields in the folder.
    let mut fields: Vec<String> = FIELDS
        .iter()
        .map(|(k, _)| (*k).to_owned())
        .chain(facets.keys().filter(|k| !FIELDS.iter().any(|(f, _)| f == k)).map(str::to_owned))
        // Source tags (EXIF/…) match by their readable name only, not their path.
        .filter(|key| {
            field_label(key).to_lowercase().contains(&query)
                || (!key.contains('/') && key.to_lowercase().contains(&query))
        })
        .collect();
    fields.sort_by_key(|key| !field_label(key).to_lowercase().starts_with(&query));
    // Values that contain the text, in well-known fields first.
    let mut values: Vec<(usize, Rule, usize)> = Vec::new();
    let mut contains: Option<Suggestion> = None;
    for key in facets.keys().filter(|key| *key != "rating") {
        let matching: Vec<&(String, usize)> = facets
            .values(key)
            .iter()
            .filter(|(value, _)| value_label(key, value).to_lowercase().contains(&query))
            .collect();
        if matching.is_empty() {
            continue;
        }
        let kind = field_kind(key);
        if contains.is_none() && kind == Kind::Text {
            contains = Some(Suggestion::Rule {
                rule: Rule::new(key, "contains", vec![query.clone()]),
                count: Some(matching.iter().map(|(_, c)| c).sum()),
            });
        }
        let op = match kind {
            Kind::Number => "eq",
            Kind::Date => "on",
            _ => "is",
        };
        let rank = FIELDS.iter().position(|(k, _)| *k == key).unwrap_or(1_000);
        values.extend(matching.into_iter().map(|(value, count)| {
            let value = if kind == Kind::Number { number_text(key, value) } else { value.clone() };
            (rank, Rule::new(key, op, vec![value]), *count)
        }));
    }
    values.sort_by(|a, b| a.0.cmp(&b.0).then(b.2.cmp(&a.2)));
    // The same value under a summary field and its source tag is offered once.
    let mut seen = std::collections::HashSet::new();
    values.retain(|(_, rule, _)| seen.insert(rule.values[0].to_lowercase()));
    let values = values
        .into_iter()
        .map(|(_, rule, count)| Suggestion::Rule { rule, count: Some(count) });
    let field_first = fields
        .first()
        .is_some_and(|key| field_label(key).to_lowercase().starts_with(&query));
    let field_items = fields.into_iter().map(|field| Suggestion::Field { field });
    if field_first {
        list.extend(field_items.chain(contains).chain(values));
    } else {
        list.extend(contains.into_iter().chain(values).chain(field_items));
    }
    // Always reachable, even when nothing else fits: search the file names.
    let filename = Suggestion::Rule {
        rule: Rule::new("filename", "contains", vec![query.clone()]),
        count: Some(facets.names_containing(&query)),
    };
    list.truncate(limit.saturating_sub(1));
    list.push(filename);
    list
}

/// Values of one chosen field for the typed text; for a text field the
/// first entry is "contains" what was typed.
pub fn suggest_in_field(facets: &Facets, field: &str, query: &str, limit: usize) -> Vec<Suggestion> {
    let query = query.trim().to_lowercase();
    let kind = field_kind(field);
    let mut list = Vec::new();
    if field == "filename" {
        if !query.is_empty() {
            list.push(Suggestion::Rule {
                rule: Rule::new(field, "contains", vec![query.clone()]),
                count: Some(facets.names_containing(&query)),
            });
        }
        return list;
    }
    let matching: Vec<&(String, usize)> = facets
        .values(field)
        .iter()
        .filter(|(value, _)| query.is_empty() || value_label(field, value).to_lowercase().contains(&query))
        .collect();
    if kind == Kind::Text && !query.is_empty() {
        list.push(Suggestion::Rule {
            rule: Rule::new(field, "contains", vec![query.clone()]),
            count: Some(matching.iter().map(|(_, c)| c).sum()),
        });
    }
    let op = match kind {
        Kind::Number | Kind::Rating => "eq",
        Kind::Date => "on",
        _ => "is",
    };
    list.extend(matching.into_iter().take(limit).map(|(value, count)| Suggestion::Rule {
        rule: Rule::new(field, op, vec![value.clone()]),
        count: Some(*count),
    }));
    list.truncate(limit);
    list
}

/// Values of one field matching what was typed, for adding to an "is" rule.
pub fn suggest_values(facets: &Facets, field: &str, query: &str, limit: usize) -> Vec<(String, usize)> {
    let query = query.trim().to_lowercase();
    facets
        .values(field)
        .iter()
        .filter(|(value, _)| query.is_empty() || value_label(field, value).to_lowercase().contains(&query))
        .take(limit)
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TODAY: &str = "2026-11-13";

    fn metadata(pairs: &[(&str, &str)]) -> Metadata {
        pairs.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect()
    }
    fn photo<'a>(path: &'a str, rating: u8, flag: &'a str, metadata: Option<&'a Metadata>) -> Photo<'a> {
        Photo { path: Path::new(path), rating, flag, metadata, proposable: false }
    }
    fn rule(field: &str, op: &str, values: &[&str]) -> Rule {
        Rule::new(field, op, values.iter().map(|v| (*v).into()).collect())
    }

    #[test]
    fn the_35_mm_equivalent_is_stated_or_worked_out_with_the_cameras_crop_factor() {
        set_crop_factors(&BTreeMap::from([("Test Phone".to_owned(), 7.2)]));
        let stated = metadata(&[("camera", "Test Camera"), ("focal_length", "50.0 mm"), ("focal_length_35mm", "75 mm")]);
        // Some phones write 0 for "not known".
        let phone = metadata(&[("camera", "Test Phone"), ("focal_length", "3.9 mm"), ("focal_length_35mm", "0 mm")]);
        let unknown = metadata(&[("camera", "Test Webcam"), ("focal_length", "4.2 mm")]);
        let none = metadata(&[("camera", "Test Webcam"), ("focal_length", "0.0 mm")]);
        assert_eq!(equivalent_focal(&stated), Equivalent::Stated(75.));
        assert_eq!(equivalent_focal(&phone), Equivalent::ByFactor(28.), "3.9 mm × 7.2, to the millimetre");
        assert_eq!(equivalent_focal(&unknown), Equivalent::Unknown);
        assert_eq!(equivalent_focal(&none), Equivalent::Absent);
        assert_eq!(metadata_value(&stated, "focal_length_35mm").as_deref(), Some("75 mm"));
        assert_eq!(metadata_value(&phone, "focal_length_35mm").as_deref(), Some("28 mm"));
        assert_eq!(metadata_value(&unknown, "focal_length_35mm"), None);
        assert_eq!(metadata_value(&none, "focal_length"), None, "a focal length of 0 is no focal length");
        assert_eq!(metadata_value(&phone, "camera").as_deref(), Some("Test Phone"));

        // The filter reads the same value.
        let shots = [&stated, &phone, &unknown, &none].map(|m| photo("x.jpg", 0, "none", Some(m)));
        let matching = |rule: Rule| shots.iter().map(|p| rule.matches(p, TODAY)).collect::<Vec<_>>();
        assert_eq!(matching(rule("focal_length_35mm", "lt", &["35"])), [false, true, false, false]);
        assert_eq!(matching(rule("focal_length_35mm", "empty", &[])), [false, false, true, true]);
        assert_eq!(matching(rule("focal_length", "set", &[])), [true, true, true, false]);
        // And so do the lists the filter offers its values from.
        let facets = Facets::build(shots.iter().cloned());
        assert_eq!(facets.count("focal_length_35mm", "28 mm"), 1);
        assert_eq!(facets.count("focal_length_35mm", "0 mm"), 0);
        assert_eq!(facets.values("focal_length_35mm").len(), 2);
        assert_eq!(facets.values("focal_length").len(), 3);

        // Without the factor, the phone's photo has no equivalent again.
        set_crop_factors(&BTreeMap::new());
        assert_eq!(equivalent_focal(&phone), Equivalent::Unknown);
    }

    #[test]
    fn rules_combine_with_and_and_values_with_or() {
        let filter = PhotoFilter::with(vec![
            rule("filename", "contains", &["holiday"]),
            rule("filename", "contains", &["2"]),
            rule("rating", "ge", &["3"]),
            rule("flag", "is", &["pick", "none"]),
            rule("type", "is", &["raw", "jpeg"]),
        ]);
        assert!(filter.matches(&photo("holiday2.nef", 4, "pick", None), TODAY));
        assert!(!filter.matches(&photo("holiday3.nef", 4, "pick", None), TODAY));
        assert!(!filter.matches(&photo("holiday2.png", 4, "pick", None), TODAY));
        assert!(!filter.matches(&photo("holiday2.nef", 2, "pick", None), TODAY));
        assert!(!filter.matches(&photo("holiday2.nef", 4, "reject", None), TODAY));
        assert!(!filter.needs_metadata());
        assert_eq!(filter.summary(), "Filename contains “holiday” · Filename contains “2” · ★ ≥ 3 · Picked / Unflagged · RAW / JPEG");
    }

    #[test]
    fn switching_off_or_pausing_keeps_the_rules_but_not_their_effect() {
        let mut filter = PhotoFilter::with(vec![rule("flag", "is", &["pick"]), rule("rating", "ge", &["4"])]);
        let unflagged = photo("a.jpg", 5, "none", None);
        assert!(!filter.matches(&unflagged, TODAY));
        filter.rules[0].paused = true;
        assert!(filter.matches(&unflagged, TODAY), "a paused rule is not applied");
        assert!(filter.active() && filter.has_rules());
        assert_eq!(filter.summary(), "★ ≥ 4");
        filter.rules[0].paused = false;
        filter.enabled = false;
        assert!(filter.matches(&unflagged, TODAY), "off shows everything");
        assert!(!filter.active() && filter.has_rules());
        // Both survive saving, and a preset stores neither.
        filter.rules[1].paused = true;
        let stored = PhotoFilter::from_value(&serde_json::to_value(&filter).unwrap());
        assert_eq!(stored, filter);
        assert_eq!(filter.criteria(), PhotoFilter::with(vec![rule("flag", "is", &["pick"])]));
    }

    #[test]
    fn file_types_come_from_extensions_and_old_families_still_match() {
        assert_eq!(format_key(Path::new("A.JPEG")), "jpg");
        assert_eq!(format_key(Path::new("b.ARW")), "arw");
        assert_eq!(format_key(Path::new("c.hif")), "heic");
        let new = PhotoFilter::with(vec![rule("type", "is", &["arw", "jpg"])]);
        assert!(new.matches(&photo("x.arw", 0, "none", None), TODAY));
        assert!(new.matches(&photo("x.jpeg", 0, "none", None), TODAY));
        assert!(!new.matches(&photo("x.nef", 0, "none", None), TODAY));
        let old = PhotoFilter::from_value(&serde_json::json!({"formats": ["raw"]}));
        assert!(old.matches(&photo("x.nef", 0, "none", None), TODAY));
        assert_eq!(old.summary(), "RAW");
        assert_eq!(new.summary(), "ARW / JPG");
        let not = PhotoFilter::with(vec![rule("type", "is_not", &["jpg"])]);
        assert!(!not.matches(&photo("x.jpeg", 0, "none", None), TODAY));
        assert_eq!(not.summary(), "Not JPG");
    }

    #[test]
    fn every_rating_operator() {
        for (op, expected) in [
            ("eq", [false, false, false, true, false, false]),
            ("ge", [false, false, false, true, true, true]),
            ("le", [true, true, true, true, false, false]),
            ("gt", [false, false, false, false, true, true]),
            ("lt", [true, true, true, false, false, false]),
            ("ne", [true, true, true, false, true, true]),
        ] {
            let rule = rule("rating", op, &["3"]);
            let got: Vec<bool> = (0..=5).map(|r| rule.matches(&photo("a.jpg", r, "none", None), TODAY)).collect();
            assert_eq!(got, expected, "{op}");
        }
        assert_eq!(rule("rating", "ne", &["3"]).describe(), "★ ≠ 3");
        let unrated = rule("rating", "eq", &["0"]);
        assert_eq!(unrated.describe(), "Unrated");
        assert!(unrated.matches(&photo("a.jpg", 0, "none", None), TODAY));
        assert!(!unrated.matches(&photo("a.jpg", 1, "none", None), TODAY));
    }

    #[test]
    fn text_rules_match_exact_any_of_contains_and_exclusions() {
        let sony = metadata(&[("camera", "SONY ILCE-7M3"), ("keywords", "travel, Sunset")]);
        let nikon = metadata(&[("camera", "NIKON D850")]);
        let none = metadata(&[]);
        let check = |rule: &Rule, metadata: &Metadata| rule.matches(&photo("IMG_0042.jpg", 0, "none", Some(metadata)), TODAY);
        let is = rule("camera", "is", &["sony ilce-7m3", "Canon R5"]);
        assert!(check(&is, &sony) && !check(&is, &nikon));
        let contains = rule("camera", "contains", &["Sony"]);
        assert!(check(&contains, &sony) && !check(&contains, &none));
        let not = rule("camera", "is_not", &["SONY ILCE-7M3"]);
        assert!(!check(&not, &sony) && check(&not, &nikon));
        assert!(check(&not, &none), "a photo without a camera is not that camera");
        assert!(check(&rule("keywords", "is", &["sunset"]), &sony));
        assert!(check(&rule("latitude", "empty", &[]), &sony));
        assert!(!check(&rule("camera", "set", &[]), &none));
        assert!(check(&rule("camera", "is", &[]), &none), "unfinished rules match all");
        assert_eq!(is.describe(), "Camera is “sony ilce-7m3” or “Canon R5”");
        assert_eq!(rule("camera", "set", &[]).describe(), "Camera has a value");
        // The filename has the same text comparisons as any other field.
        assert!(check(&rule("filename", "contains", &["img_"]), &none));
        assert!(!check(&rule("filename", "not_contains", &["0042"]), &none));
        assert!(check(&rule("filename", "is", &["img_0042.JPG"]), &none));
        assert!(check(&rule("filename", "is_not", &["other.jpg"]), &none));
        assert_eq!(rule("filename", "not_contains", &["_edit"]).describe(), "Filename doesn't contain “_edit”");
    }

    #[test]
    fn number_rules_understand_photographic_units() {
        assert_eq!(parse_number("aperture", "f/2.8"), Some(2.8));
        assert_eq!(parse_number("aperture", "2,8"), Some(2.8));
        assert_eq!(parse_number("iso", "ISO 12,800"), Some(12800.));
        assert_eq!(parse_number("exposure_compensation", "-0.7 EV"), Some(-0.7));
        assert_eq!(parse_number("exposure_compensation", "−1"), Some(-1.));
        assert_eq!(parse_number("exposure", "1/250 s"), Some(0.004));
        assert_eq!(parse_number("exposure", "2 s"), Some(2.));
        assert_eq!(number_text("exposure", "1/250 s"), "1/250");
        assert_eq!(number_text("aperture", "f/2.8"), "2.8");
        assert_eq!(number_text("focal_length", "50.0 mm"), "50");
        let data = metadata(&[("iso", "800"), ("exposure", "1/250 s"), ("focal_length", "50 mm")]);
        let check = |field: &str, op: &str, values: &[&str]| {
            rule(field, op, values).matches(&photo("a.jpg", 0, "none", Some(&data)), TODAY)
        };
        assert!(check("iso", "le", &["800"]) && !check("iso", "lt", &["800"]));
        assert!(check("iso", "between", &["100", "800"]) && check("iso", "between", &["", "1600"]));
        assert!(!check("iso", "between", &["1000", ""]));
        assert!(check("exposure", "le", &["1/125"]) && !check("exposure", "ge", &["1/60"]));
        assert!(check("focal_length", "eq", &["50"]) && check("focal_length", "ne", &["35"]));
        assert_eq!(rule("iso", "le", &["800"]).describe(), "ISO ≤ 800");
        assert_eq!(rule("iso", "between", &["100", "800"]).describe(), "ISO 100–800");
        assert_eq!(rule("iso", "between", &["", "800"]).describe(), "ISO up to 800");
        assert_eq!(rule("iso", "ge", &[""]).describe(), "ISO …");
    }

    #[test]
    fn date_rules_presets_and_german_dates() {
        let data = metadata(&[("captured_at", "2026:11:10 17:58:42")]);
        let check = |op: &str, values: &[&str]| {
            rule("captured_at", op, values).matches(&photo("a.jpg", 0, "none", Some(&data)), TODAY)
        };
        assert!(check("on", &["2026-11-10"]) && !check("on", &["2026-11-11"]));
        assert!(check("on", &["10.11.2026"]), "a date typed the German way");
        assert!(check("after", &["2026-11-09"]) && check("before", &["2026-11-11"]));
        assert!(check("between", &["2026-11-01", "30.11.2026"]));
        assert!(check("last_days", &["7"]) && !check("last_days", &["3"]));
        assert_eq!(shift_date("2026-03-01", -1), "2026-02-28");
        assert_eq!(shift_date("2024-03-01", -1), "2024-02-29");
        assert_eq!(normalize_date("12.11.2026"), Some("2026-11-12".into()));
        assert_eq!(normalize_date("1.3.2026"), Some("2026-03-01".into()));
        assert_eq!(normalize_date("31.02.2026"), None);
        assert_eq!(normalize_date("2026/11/12"), Some("2026-11-12".into()));
        assert_eq!(normalize_date("2026.11.12"), Some("2026-11-12".into()));
        assert_eq!(normalize_date("12.11.26"), None);
        assert_eq!(normalize_date("28/11/2026"), Some("2026-11-28".into()), "day first unless the format says otherwise");
        assert_eq!(normalize_date("11/28/2026"), None);
        assert_eq!(weekday("2026-11-13"), 4, "a Friday");
        assert_eq!(weekday("2026-11-09"), 0, "a Monday");
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(rule("captured_at", "before", &["2026-11-10"]).describe(), "Capture date before 2026-11-10");
        let typed = PhotoFilter::with(vec![rule("captured_at", "between", &["1.11.2026", " 2026:11:30 "])]);
        assert_eq!(typed.normalized().rules[0].values, ["2026-11-01", "2026-11-30"]);
        assert_eq!(rule("captured_at", "last_days", &["1"]).describe(), "Capture date: today");
        assert_eq!(rule("captured_at", "last_days", &["30"]).describe(), "Capture date: last 30 days");
    }

    #[test]
    fn old_favorites_become_rules_and_damaged_parts_are_dropped() {
        let filter = PhotoFilter::from_value(&serde_json::json!({
            "text":"  sunrise  ","rating":42,"rating_mode":"broken","flags":["pick","bad","pick"],
            "formats":["jpeg"],"camera":"Nikon","iso_min":-2,"iso_max":3200,
            "date_from":"2026:11:12","date_to":"2026-02-29","orientation":"portrait",
            "rules":[{"field":"lens","op":"is","values":["50mm"]},{"field":"iso","op":"contains","values":["1"]},
                     {"field":"flag","op":"is","values":["bad","reject"]},{"field":"rating","op":"ge","values":["9"]}]
        }));
        let described: Vec<String> = filter.rules.iter().map(Rule::describe).collect();
        assert_eq!(
            described,
            [
                "Filename contains “sunrise”",
                "Picked",
                "JPEG",
                "Lens is “50mm”",
                "Rejected",
                "★ …",
                "Camera contains “Nikon”",
                "Orientation is “portrait”",
                "ISO up to 3200",
                "Capture date from 2026-11-12"
            ]
        );
        assert_eq!(PhotoFilter::from_value(&serde_json::to_value(&filter).unwrap()), filter);
        // The old fixed rating choices.
        let old = |mode: &str| {
            PhotoFilter::from_value(&serde_json::json!({"rating_mode": mode, "rating": 4, "flags": ["pick", "none", "reject"]})).summary()
        };
        assert_eq!(old("at_least"), "★ ≥ 4");
        assert_eq!(old("unrated"), "Unrated");
        assert_eq!(old("any"), "All photos", "all three flags is no flag filter");
        assert_eq!(filter.normalized().rules.len(), 9, "the unfinished rating rule is dropped");
    }

    #[test]
    fn values_join_an_existing_is_rule() {
        let mut filter = PhotoFilter::default();
        add_value_rule(&mut filter, "camera", "SONY ILCE-7M3", "is");
        add_value_rule(&mut filter, "camera", "NIKON D850", "is");
        add_value_rule(&mut filter, "camera", "nikon d850", "is");
        add_value_rule(&mut filter, "captured_at", "2026:11:10 09:00:00", "before");
        add_value_rule(&mut filter, "aperture", "f/2.8", "ge");
        assert_eq!(filter.rules.len(), 3);
        assert_eq!(filter.summary(), "Camera is “SONY ILCE-7M3” or “NIKON D850” · Capture date before 2026-11-10 · Aperture ≥ 2.8");
        assert_eq!(rule("iso", "ge", &["800"]).negated().unwrap().describe(), "ISO < 800");
        assert_eq!(rule("camera", "is", &["x"]).negated().unwrap().op, "is_not");
        assert!(rule("iso", "between", &["1", "2"]).negated().is_none());
    }

    fn folder() -> Facets {
        let photos = [
            ("a.arw", 5, "pick", metadata(&[("camera", "SONY ILCE-7M3"), ("lens", "FE 16mm F1.8 G"), ("iso", "800")])),
            ("b.arw", 0, "none", metadata(&[("camera", "SONY ILCE-7M3"), ("lens", "FE 24-70mm F2.8 GM II"), ("iso", "ISO 100")])),
            ("c.jpg", 0, "none", metadata(&[("camera", "SONY ILCE-7RM5"), ("captured_at", "2026:11:10 10:00:00"), ("iso", "800")])),
            ("sony-d.jpg", 3, "reject", metadata(&[("camera", "NIKON D850"), ("path", "C:\\sony\\a.jpg")])),
        ];
        Facets::build(photos.iter().map(|(path, rating, flag, data)| photo(path, *rating, flag, Some(data))))
    }

    #[test]
    fn suggestions_offer_counted_values_fields_and_contains() {
        let facets = folder();
        let list = suggest(&facets, "son", 6);
        assert_eq!(list[0], Suggestion::Rule { rule: rule("camera", "contains", &["son"]), count: Some(3) }, "Enter");
        assert_eq!(list[1], Suggestion::Rule { rule: rule("camera", "is", &["SONY ILCE-7M3"]), count: Some(2) });
        assert_eq!(
            list.last(),
            Some(&Suggestion::Rule { rule: rule("filename", "contains", &["son"]), count: Some(1) }),
            "file names can always be searched"
        );
        assert!(list.len() <= 6);
        assert!(!list.iter().any(|s| matches!(s, Suggestion::Rule { rule, .. } if rule.field == "path")));
        assert_eq!(suggest(&facets, "foc", 5)[0], Suggestion::Field { field: "focal_length".into() });
        assert_eq!(facets.values("captured_at"), [("2026-11-10".to_string(), 1)]);
        assert_eq!(suggest_values(&facets, "lens", "gm", 5).len(), 1);
        // Flags and file types are found by the names they are shown with.
        assert_eq!(suggest(&facets, "picked", 5)[0], Suggestion::Rule { rule: rule("flag", "is", &["pick"]), count: Some(1) });
        assert_eq!(suggest(&facets, "arw", 5)[0], Suggestion::Rule { rule: rule("type", "is", &["arw"]), count: Some(2) });
        assert_eq!(suggest(&facets, "unr", 5)[0], Suggestion::Rule { rule: rule("rating", "eq", &["0"]), count: Some(2) });
        assert_eq!(suggest(&facets, "", 3).len(), 3);
        // A chosen field lists its own values.
        let cameras = suggest_in_field(&facets, "camera", "", 5);
        assert_eq!(cameras[0], Suggestion::Rule { rule: rule("camera", "is", &["SONY ILCE-7M3"]), count: Some(2) });
        assert_eq!(suggest_in_field(&facets, "camera", "d8", 5)[0], Suggestion::Rule { rule: rule("camera", "contains", &["d8"]), count: Some(1) });
        assert_eq!(suggest_in_field(&facets, "flag", "", 5).len(), 3);
    }

    #[test]
    fn comparisons_can_be_typed() {
        assert_eq!(parse_expression(">=3"), Some(rule("rating", "ge", &["3"])));
        assert_eq!(parse_expression("★ = 5"), Some(rule("rating", "eq", &["5"])));
        assert_eq!(parse_expression("iso<=800"), Some(rule("iso", "le", &["800"])));
        assert_eq!(parse_expression("ISO ≠ 100"), Some(rule("iso", "ne", &["100"])));
        assert_eq!(parse_expression("ap > f/2.8"), Some(rule("aperture", "gt", &["f/2.8"])));
        assert_eq!(parse_expression("shutter<1/250"), Some(rule("exposure", "lt", &["1/250"])));
        assert_eq!(parse_expression(">=9"), None, "there are five stars");
        assert_eq!(parse_expression("camera=sony"), None, "text fields are searched, not compared");
        assert_eq!(parse_expression("iso<"), None);
        assert_eq!(parse_expression("sunset"), None);
        assert_eq!(suggest(&folder(), "iso>=800", 5)[0], Suggestion::Rule { rule: rule("iso", "ge", &["800"]), count: None });
    }

    #[test]
    fn number_values_are_listed_in_order_for_the_range_slider() {
        let numbers = folder().numbers("iso");
        assert_eq!(numbers, vec![(100., "100".to_string(), 1), (800., "800".to_string(), 2)]);
    }

    #[test]
    fn gps_positions_are_read_from_the_summary_fields() {
        let at = |lat: &str, lon: &str| {
            coordinates(&Metadata::from([("latitude".to_string(), lat.to_string()), ("longitude".to_string(), lon.to_string())]))
        };
        assert_eq!(at("48.858370° N", "2.294481° E"), Some((48.85837, 2.294481)));
        assert_eq!(at("33.856800° S", "151.215300° E"), Some((-33.8568, 151.2153)));
        assert_eq!(at("64.146600° N", "21.942600° W"), Some((64.1466, -21.9426)));
        assert_eq!(at("north", "21° W"), None);
    }

    #[test]
    fn a_map_area_rule_keeps_the_photos_taken_inside_it() {
        let metadata = |lat: &str, lon: &str| {
            Metadata::from([("latitude".to_string(), lat.to_string()), ("longitude".to_string(), lon.to_string())])
        };
        let reykjavik = metadata("64.146600° N", "21.942600° W");
        let paris = metadata("48.858370° N", "2.294481° E");
        let nowhere = Metadata::new();
        let photo = |m: &'static Metadata| Photo { path: Path::new("a.jpg"), rating: 0, flag: "none", metadata: Some(m), proposable: false };
        let (reykjavik, paris, nowhere): (&'static Metadata, &'static Metadata, &'static Metadata) =
            (Box::leak(Box::new(reykjavik)), Box::leak(Box::new(paris)), Box::leak(Box::new(nowhere)));
        let iceland = Area { south: 63., west: -25., north: 67., east: -13. };
        let rule = Rule::new("location", "within", iceland.values());
        assert!(rule.matches(&photo(reykjavik), "2026-01-01"));
        assert!(!rule.matches(&photo(paris), "2026-01-01"));
        assert!(!rule.matches(&photo(nowhere), "2026-01-01"));
        let with_position = Rule::new("location", "set", vec![]);
        assert!(with_position.matches(&photo(paris), "2026-01-01"));
        assert!(!with_position.matches(&photo(nowhere), "2026-01-01"));
        assert_eq!(Rule::new("location", "within", vec![]).is_complete(), false);
        // "Can be proposed" is told to the rule, which cannot see the folder.
        let proposable = Rule::new("location", PROPOSABLE, vec![]);
        assert!(proposable.is_complete() && operators("location").contains(&PROPOSABLE));
        assert!(!proposable.matches(&photo(nowhere), "2026-01-01"));
        assert!(proposable.matches(&Photo { proposable: true, ..photo(nowhere) }, "2026-01-01"));
        assert_eq!(proposable.describe(), "GPS position can be proposed");
        // Across the date line: west greater than east.
        let pacific = Area { south: -30., west: 170., north: 0., east: -170. };
        assert!(pacific.contains((-17.7, 178.)) && pacific.contains((-17.7, -175.)) && !pacific.contains((-17.7, 0.)));
        assert_eq!(rule.parts().value, "63–67° N, 13–25° W");
    }
}
