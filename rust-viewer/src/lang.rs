//! User-interface texts. English is built into the program; a file
//! `lang/<code>.toml` beside the program adds or adjusts a language without a
//! rebuild. A text that a language file does not have falls back to English.
//!
//! Files use a small subset of TOML: `[section]` headers, `key = "text"`
//! lines, and `#` comments. Placeholders are written `{name}`; counted texts
//! have a `.one` and an `.other` form. Where another system has another word,
//! `key-macos` or `key-linux` says it, and replaces `key` there.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, RwLock};

const ENGLISH: &str = include_str!("../lang/en.toml");

pub type Table = HashMap<String, &'static str>;

fn english() -> &'static Table {
    static TABLE: OnceLock<Table> = OnceLock::new();
    TABLE.get_or_init(|| parse(ENGLISH))
}
#[cfg(not(test))]
static ACTIVE: RwLock<Option<&'static Table>> = RwLock::new(None);
// Tests run side by side in one process: each gets a language of its own.
#[cfg(test)]
thread_local! {
    static ACTIVE: RwLock<Option<&'static Table>> = const { RwLock::new(None) };
}
#[cfg(not(test))]
fn with_active<T>(work: impl FnOnce(&RwLock<Option<&'static Table>>) -> T) -> T {
    work(&ACTIVE)
}
#[cfg(test)]
fn with_active<T>(work: impl FnOnce(&RwLock<Option<&'static Table>>) -> T) -> T {
    ACTIVE.with(work)
}

/// The endings of keys whose text is only for one system.
const SYSTEMS: [&str; 2] = ["-macos", "-linux"];
const THIS_SYSTEM: Option<&str> = if cfg!(target_os = "macos") {
    Some(SYSTEMS[0])
} else if cfg!(target_os = "linux") {
    Some(SYSTEMS[1])
} else {
    None
};

/// The texts of a language file, as this system has them.
pub fn parse(source: &str) -> Table {
    for_system(lines(source), THIS_SYSTEM)
}
fn for_system(mut table: Table, system: Option<&str>) -> Table {
    for ending in SYSTEMS {
        let keys: Vec<String> = table.keys().filter(|key| key.ends_with(ending)).cloned().collect();
        for key in keys {
            let text = table.remove(&key);
            if let (true, Some(general), Some(text)) = (system == Some(ending), key.strip_suffix(ending), text) {
                table.insert(general.to_owned(), text);
            }
        }
    }
    table
}
/// Read `key = "text"` lines. Texts live for the rest of the program, so
/// lookups can hand out plain `&'static str`.
fn lines(source: &str) -> Table {
    let mut table = Table::new();
    let mut section = String::new();
    for line in source.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name.trim().to_owned();
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim().trim_matches('"');
        let Some(text) = unquote(value.trim()) else {
            continue;
        };
        if key.is_empty() {
            continue;
        }
        let key = if section.is_empty() {
            key.to_owned()
        } else {
            format!("{section}.{key}")
        };
        table.insert(key, Box::leak(text.into_boxed_str()));
    }
    table
}

/// The text between the quotes of a TOML basic string, with its escapes.
fn unquote(value: &str) -> Option<String> {
    let mut chars = value.strip_prefix('"')?.chars();
    let mut text = String::new();
    loop {
        match chars.next()? {
            '"' => return Some(text),
            '\\' => match chars.next()? {
                'n' => text.push('\n'),
                't' => text.push('\t'),
                other => text.push(other),
            },
            other => text.push(other),
        }
    }
}

fn lookup(active: Option<&Table>, key: &str) -> Option<&'static str> {
    active
        .and_then(|table| table.get(key))
        .or_else(|| english().get(key))
        .copied()
}
fn active() -> Option<&'static Table> {
    with_active(|active| *active.read().unwrap_or_else(|e| e.into_inner()))
}

/// The text for `key`, or `None` if no language has it.
pub fn try_t(key: &str) -> Option<&'static str> {
    lookup(active(), key)
}
/// The text for `key`. A key nobody defined shows as itself, so it is noticed.
pub fn t(key: &str) -> &'static str {
    try_t(key).unwrap_or_else(|| missing(key))
}
fn missing(key: &str) -> &'static str {
    static SEEN: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(known) = seen.iter().find(|k| **k == key) {
        return known;
    }
    let leaked: &'static str = Box::leak(key.to_owned().into_boxed_str());
    seen.push(leaked);
    leaked
}
fn fill(template: &str, arguments: &[(&str, &str)]) -> String {
    let mut text = template.to_owned();
    for (name, value) in arguments {
        text = text.replace(&format!("{{{name}}}"), value);
    }
    text
}
/// The text for `key` with its `{name}` placeholders filled in.
pub fn tf(key: &str, arguments: &[(&str, &str)]) -> String {
    fill(t(key), arguments)
}
/// A counted text: `key.one` for exactly one, otherwise `key.other`, with
/// `{count}` filled in.
pub fn tn(key: &str, count: usize) -> String {
    let form = if count == 1 { "one" } else { "other" };
    fill(t(&format!("{key}.{form}")), &[("count", &self::count(count))])
}
/// A counted text with more placeholders: `key.one` or `key.other` by
/// `count`, with `{count}` and the `arguments` filled in.
pub fn tnf(key: &str, count: usize, arguments: &[(&str, &str)]) -> String {
    let form = if count == 1 { "one" } else { "other" };
    fill(&fill(t(&format!("{key}.{form}")), &[("count", &self::count(count))]), arguments)
}
fn grouped(value: usize, separator: &str) -> String {
    let digits = value.to_string();
    let mut output = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            output.push_str(separator);
        }
        output.push(digit);
    }
    output
}
/// How dates and numbers are written. Each language file proposes a format;
/// Preferences can choose another, so the language does not decide it.
#[derive(Clone, Copy, Default)]
struct Formats {
    date: Option<&'static str>,
    /// Thousands separator and decimal mark.
    numbers: Option<(&'static str, &'static str)>,
}
static FORMATS: RwLock<Formats> = RwLock::new(Formats { date: None, numbers: None });

/// The date formats Preferences offers besides the language's own.
pub const DATE_FORMATS: &[&str] = &["YYYY-MM-DD", "DD.MM.YYYY", "DD/MM/YYYY", "MM/DD/YYYY"];
/// The number formats Preferences offers: thousands separator and decimal mark.
pub const NUMBER_FORMATS: &[&str] = &["1,234.5", "1.234,5", "1 234,5"];
/// What Preferences stores for "as the language writes it".
pub const AUTO: &str = "auto";

fn chosen_date(choice: &str) -> Option<&'static str> {
    DATE_FORMATS.iter().copied().find(|format| *format == choice)
}
fn chosen_numbers(choice: &str) -> Option<(&'static str, &'static str)> {
    NUMBER_FORMATS
        .iter()
        .copied()
        .find(|format| *format == choice)
        .map(|format| (&format[1..2], &format[5..6]))
}
/// Use the formats chosen in Preferences; `auto` follows the language file.
pub fn set_formats(date: &str, numbers: &str) {
    *FORMATS.write().unwrap_or_else(|e| e.into_inner()) = Formats {
        date: chosen_date(date),
        numbers: chosen_numbers(numbers),
    };
}
fn formats() -> Formats {
    *FORMATS.read().unwrap_or_else(|e| e.into_inner())
}
fn date_pattern() -> &'static str {
    formats().date.unwrap_or_else(|| t("format.date"))
}
/// A whole number with the thousands separator in use.
pub fn count(value: usize) -> String {
    grouped(value, formats().numbers.map_or_else(|| t("format.thousands"), |(thousands, _)| thousands))
}
fn decimal_with(mark: &str, text: &str) -> String {
    // Only a plain number: "2.8" becomes "2,8", "1/250" and "f/2.8 lens" stay.
    let plain = text.chars().all(|c| c.is_ascii_digit() || c == '.' || c == '-') && text.matches('.').count() == 1;
    if plain && mark != "." { text.replace('.', mark) } else { text.to_owned() }
}
/// A size on disk: whole megabytes below a gigabyte, else gigabytes with
/// one decimal, as Windows counts them (1 GB = 1024 MB).
pub fn size(bytes: u64) -> String {
    const MB: u64 = 1 << 20;
    if bytes < 1 << 30 {
        tf("format.megabytes", &[("value", &count(bytes.div_ceil(MB) as usize))])
    } else {
        tf("format.gigabytes", &[("value", &decimal(&format!("{:.1}", bytes as f64 / (1u64 << 30) as f64)))])
    }
}
/// A number written with a decimal point, shown with the decimal mark in use.
pub fn decimal(text: &str) -> String {
    decimal_with(formats().numbers.map_or_else(|| t("format.decimal"), |(_, decimal)| decimal), text)
}
fn date_with(pattern: &str, iso: &str) -> String {
    let parts: Vec<&str> = iso.split('-').collect();
    if parts.len() != 3 || iso.len() != 10 {
        return iso.to_owned();
    }
    pattern
        .replace("YYYY", parts[0])
        .replace("MM", parts[1])
        .replace("DD", parts[2])
}
/// A `YYYY-MM-DD` date in the date format in use.
pub fn date(iso: &str) -> String {
    date_with(date_pattern(), iso)
}
/// What a date box shows while empty: the format to type.
pub fn date_hint() -> &'static str {
    formats().date.unwrap_or_else(|| t("date.hint"))
}
/// Whether "3/4/2026" means the 4th of March (month first) in the format in use.
pub fn month_first() -> bool {
    date_pattern().starts_with("MM")
}
/// A format choice as Preferences lists it: an example for a format, or the
/// language's own format with its example.
pub fn date_example(choice: &str) -> String {
    match chosen_date(choice) {
        Some(pattern) => date_with(pattern, "2026-11-28"),
        None => fill(t("preferences.as_language"), &[("example", &date_with(t("format.date"), "2026-11-28"))]),
    }
}
pub fn number_example(choice: &str) -> String {
    match chosen_numbers(choice) {
        Some(_) => choice.to_owned(),
        None => {
            let example = format!("1{}234{}5", t("format.thousands"), t("format.decimal"));
            fill(t("preferences.as_language"), &[("example", &example)])
        }
    }
}

/// Where language files are looked for: `lang` beside the program, and on a
/// Mac among the app's resources.
pub fn directory() -> Option<PathBuf> {
    Some(crate::platform::resources()?.join("lang"))
}
fn valid_code(code: &str) -> bool {
    !code.is_empty() && code.len() <= 16 && code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}
/// Languages that can be chosen: English, then every file in `directory`,
/// each with the name it gives itself in `language.name`.
pub fn available(directory: Option<&Path>) -> Vec<(String, String)> {
    let mut languages = vec![("en".to_owned(), english().get("language.name").copied().unwrap_or("English").to_owned())];
    let Some(entries) = directory.and_then(|d| std::fs::read_dir(d).ok()) else {
        return languages;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let code = path.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("toml")) && valid_code(&code) && code != "en" {
            let name = std::fs::read_to_string(&path)
                .ok()
                .and_then(|text| parse(&text).get("language.name").map(|n| (*n).to_owned()))
                .unwrap_or_else(|| code.clone());
            languages.push((code, name));
        }
    }
    languages[1..].sort();
    languages
}
/// Switch the interface to `code`, reading `<directory>/<code>.toml`. English
/// (or a missing file) uses the built-in texts; an `en.toml` beside the
/// program may still adjust individual English texts.
pub fn set_language(code: &str, directory: Option<&Path>) {
    let table = directory
        .filter(|_| valid_code(code))
        .and_then(|dir| std::fs::read_to_string(dir.join(format!("{code}.toml"))).ok())
        .map(|text| &*Box::leak(Box::new(parse(text.trim_start_matches('\u{feff}')))));
    with_active(|active| *active.write().unwrap_or_else(|e| e.into_inner()) = table);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_use_sections_quotes_and_comments() {
        let table = parse(
            "# comment\nplain = \"One\"\n[filter]\non = \"Filter \\\"on\\\"\"\n\"quoted.key\" = \"a = b\"\nbroken line\nunquoted = text\n",
        );
        assert_eq!(table.get("plain").copied(), Some("One"));
        assert_eq!(table.get("filter.on").copied(), Some("Filter \"on\""));
        assert_eq!(table.get("filter.quoted.key").copied(), Some("a = b"));
        assert!(!table.contains_key("filter.unquoted"));
        assert_eq!(table.len(), 3);
    }

    #[test]
    fn another_language_falls_back_to_english_text_by_text() {
        let german = parse("[filter]\nclear = \"Zurücksetzen\"\n");
        assert_eq!(lookup(Some(&german), "filter.clear"), Some("Zurücksetzen"));
        assert_eq!(lookup(Some(&german), "filter.title"), english().get("filter.title").copied());
        assert_eq!(lookup(Some(&german), "no.such.key"), None);
        assert_eq!(t("no.such.key"), "no.such.key");
    }

    #[test]
    fn placeholders_counts_and_dates() {
        assert_eq!(fill("{shown} of {total}", &[("shown", "3"), ("total", "12")]), "3 of 12");
        assert_eq!(tn("filter.photos", 1), "1 photo");
        assert_eq!(tn("filter.photos", 12345), "12,345 photos");
        assert_eq!(grouped(1234567, "."), "1.234.567");
        assert_eq!(date_with("DD.MM.YYYY", "2026-11-12"), "12.11.2026");
        assert_eq!(date("2026-11-12"), "2026-11-12");
        assert_eq!(date("soon"), "soon");
    }

    #[test]
    fn date_and_number_formats_are_chosen_apart_from_the_language() {
        assert_eq!(chosen_date("DD/MM/YYYY"), Some("DD/MM/YYYY"));
        assert_eq!(chosen_date(AUTO), None, "the language decides");
        assert_eq!(chosen_date("YYYY"), None, "only the formats on offer");
        assert_eq!(chosen_numbers("1.234,5"), Some((".", ",")));
        assert_eq!(chosen_numbers("1 234,5"), Some((" ", ",")));
        assert_eq!(chosen_numbers(AUTO), None);
        assert_eq!(decimal_with(",", "2.8"), "2,8");
        assert_eq!(decimal_with(",", "-0.7"), "-0,7");
        assert_eq!(decimal_with(",", "1/250"), "1/250", "shutter speeds stay fractions");
        assert_eq!(decimal_with(",", "800"), "800");
        assert_eq!(decimal_with(".", "2.8"), "2.8");
        assert_eq!(date_example("MM/DD/YYYY"), "11/28/2026");
        assert_eq!(date_example(AUTO), "As the language: 2026-11-28");
        assert_eq!(number_example(AUTO), "As the language: 1,234.5");
        assert_eq!(number_example("1.234,5"), "1.234,5");
        // German texts with an English date and number format, and the reverse.
        let german = parse(include_str!("../lang/de.toml"));
        assert_eq!(lookup(Some(&german), "format.date"), Some("DD.MM.YYYY"));
        assert_eq!(date_with(chosen_date("YYYY-MM-DD").unwrap(), "2026-11-12"), "2026-11-12");
    }

    #[test]
    fn a_text_for_one_system_replaces_the_general_one_only_there() {
        let source = "[menu]\nexplorer = \"Explorer\"\nexplorer-macos = \"Finder\"\nexplorer-linux = \"Folder\"\nkeys = \"Ctrl\"\nkeys-macos = \"⌘\"\n";
        for (system, explorer, keys) in [(None, "Explorer", "Ctrl"), (Some("-macos"), "Finder", "⌘"), (Some("-linux"), "Folder", "Ctrl")] {
            let table = for_system(lines(source), system);
            assert_eq!((table["menu.explorer"], table["menu.keys"], table.len()), (explorer, keys, 2), "{system:?}");
        }
    }

    /// A desktop may have none of the fonts the app knows. The ones that come
    /// along then draw every letter, also of what the program writes itself.
    #[test]
    #[cfg(not(windows))]
    fn a_text_on_linux_needs_no_font_of_the_system() {
        use eframe::egui;
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::app::fonts(Err(std::io::ErrorKind::NotFound.into())));
        ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
        let font = egui::FontId::proportional(12.5);
        let missing = |text: &str| -> String {
            ctx.fonts_mut(|fonts| text.chars().filter(|letter| !letter.is_whitespace() && !fonts.has_glyph(&font, *letter)).collect())
        };
        for source in [ENGLISH, include_str!("../lang/de.toml")] {
            for (key, text) in for_system(lines(source), Some("-linux")) {
                assert_eq!(missing(&text), "", "{key}");
            }
        }
        assert_eq!(missing("→ ↔ − ≠ ≤ ≥ ★ • · … – — “ ” ’ ′ ″ × ° ©"), "");
        assert_eq!(missing("a\u{E000}"), "\u{E000}", "the test tells a missing one");
    }

    /// No text of another system is left where it would be wrong. The two
    /// names in the list belong to a field of a photo, which is what it is on
    /// every system.
    #[test]
    fn no_system_shows_the_words_of_another() {
        let windows_only = ["preferences.windows", "preferences.windows_hint", "preferences.windows_setup", "error.default_apps"];
        let about_a_field = ["tiff_iptc", "exif_keywords"];
        for source in [ENGLISH, include_str!("../lang/de.toml")] {
            for (system, foreign) in [
                (None, &["Finder", "macOS", "⌘", "Linux"][..]),
                (Some("-macos"), &["Windows", "Explorer", "Ctrl", "Strg", ".dll", ".exe", "Linux", "press Enter", "then Enter", "; Enter", "PageUp", "Bild auf"]),
                (Some("-linux"), &["Windows", "Explorer", "Finder", "macOS", "⌘", ".dll", ".exe"]),
            ] {
                for (key, text) in for_system(lines(source), system) {
                    let expected = windows_only.contains(&key.as_str()) || about_a_field.iter().any(|field| key.ends_with(field));
                    let word = foreign.iter().find(|word| text.contains(**word));
                    assert!(expected || word.is_none(), "{system:?}: {key} says {text}");
                }
            }
        }
    }

    /// Every language file beside the English one uses known keys and keeps
    /// the placeholders of the text it translates.
    #[test]
    fn shipped_languages_match_the_english_keys_and_placeholders() {
        let placeholders = |text: &str| {
            let mut names: Vec<String> = text
                .split('{')
                .skip(1)
                .filter_map(|part| part.split_once('}').map(|(name, _)| name.to_owned()))
                .collect();
            names.sort();
            names
        };
        for (code, source) in [("de", include_str!("../lang/de.toml"))] {
            // As written, with the texts for every system.
            let (table, english) = (lines(source), lines(ENGLISH));
            assert!(table.contains_key("language.name"), "{code} names itself");
            for (key, text) in &table {
                let english = english.get(key).unwrap_or_else(|| panic!("{code}: unknown key {key}"));
                assert_eq!(placeholders(text), placeholders(english), "{code}: {key}");
            }
            // The languages shipped with the program are complete.
            for key in english.keys() {
                assert!(table.contains_key(key), "{code}: {key} is not translated");
            }
            for list in ["calendar.months", "calendar.weekdays"] {
                assert_eq!(
                    table[list].split_whitespace().count(),
                    english[list].split_whitespace().count(),
                    "{code}: {list}"
                );
            }
        }
    }

    /// Texts are looked up by literal keys; each one must exist in English.
    #[test]
    fn every_key_used_in_the_program_is_defined() {
        let sources = [
            include_str!("filters.rs"),
            include_str!("filter_bar.rs"),
            include_str!("filter_palette.rs"),
            include_str!("presets.rs"),
            include_str!("app.rs"),
            include_str!("dialogs.rs"),
            include_str!("persistence.rs"),
            include_str!("shortcuts.rs"),
            include_str!("metadata.rs"),
            include_str!("library.rs"),
            include_str!("platform.rs"),
            include_str!("platform/files.rs"),
            include_str!("platform/linux.rs"),
            include_str!("platform/macos.rs"),
            include_str!("platform/unix.rs"),
            include_str!("platform/windows.rs"),
            include_str!("decode.rs"),
            include_str!("decode/heif.rs"),
            include_str!("decode/raw.rs"),
            include_str!("compare.rs"),
            include_str!("stats.rs"),
            include_str!("charts.rs"),
            include_str!("map.rs"),
            include_str!("map_panel.rs"),
            include_str!("place_nearby.rs"),
            include_str!("transfer.rs"),
            include_str!("selection.rs"),
        ];
        let mut checked = 0;
        for source in sources {
            for call in ["t(\"", "tf(\"", "tn(\"", "tnf(\"", "try_t(\""] {
                for (at, _) in source.match_indices(call) {
                    // `t(` itself, not the end of another name such as `event(`.
                    let own_name = !source[..at].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_');
                    let Some((key, _)) = source[at + call.len()..].split_once('"').filter(|_| own_name) else {
                        continue;
                    };
                    if key.is_empty() || key.contains('{') || !key.contains('.') {
                        continue;
                    }
                    checked += 1;
                    let counted = call == "tn(\"" || call == "tnf(\"";
                    let defined = if counted {
                        english().contains_key(&format!("{key}.one")) && english().contains_key(&format!("{key}.other"))
                    } else {
                        english().contains_key(key)
                    };
                    assert!(defined, "{key} is used but missing in lang/en.toml");
                }
            }
        }
        assert!(checked > 250, "the scan found the program's keys ({checked})");
    }
}
