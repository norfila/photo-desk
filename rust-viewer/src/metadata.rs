//! Lossless presentation of decoder metadata, including unfamiliar source tags.

use crate::types::Metadata;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MetadataField {
    /// Original decoder key, suitable for stable IDs, search, and source tooltips.
    pub key: String,
    pub label: String,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MetadataSection {
    pub name: String,
    pub fields: Vec<MetadataField>,
}

impl MetadataSection {
    /// The section's name in the interface language. Source sections (EXIF,
    /// XMP, IPTC, …) keep their technical names.
    pub fn title(&self) -> String {
        let slug = match self.name.as_str() {
            FILE => "file",
            CAMERA => "camera",
            EXPOSURE => "exposure",
            DATES => "dates",
            LOCATION => "location",
            COLOR => "color",
            RIGHTS => "rights",
            ADDITIONAL => "additional",
            _ => return self.name.clone(),
        };
        crate::lang::try_t(&format!("info.section.{slug}")).map_or_else(|| self.name.clone(), str::to_owned)
    }
    /// Organized photographic groups, as opposed to raw per-source tag lists.
    pub fn is_summary(&self) -> bool {
        SUMMARY_SECTIONS.contains(&self.name.as_str())
    }
}

const FILE: &str = "File and image";
const CAMERA: &str = "Camera and lens";
const EXPOSURE: &str = "Exposure";
const DATES: &str = "Date and time";
const LOCATION: &str = "Location";
const COLOR: &str = "Color and rendering";
const RIGHTS: &str = "Author and rights";
const ADDITIONAL: &str = "Additional metadata";
const SUMMARY_SECTIONS: [&str; 7] = [FILE, CAMERA, EXPOSURE, DATES, LOCATION, COLOR, RIGHTS];

// These are useful empty placeholders, not an exhaustive EXIF specification.
// Source tags remain separate, so a convenience value never hides original data.
const COMMON_FIELDS: &[(&str, &str, &str)] = &[
    ("file_name", "Filename", FILE),
    ("path", "Full path", FILE),
    ("format", "Format", FILE),
    ("file_size", "File size", FILE),
    ("dimensions", "Dimensions", FILE),
    ("orientation", "Orientation", FILE),
    ("camera", "Camera", CAMERA),
    ("camera_make", "Camera make", CAMERA),
    ("camera_model", "Camera model", CAMERA),
    ("camera_serial", "Camera serial number", CAMERA),
    ("lens", "Lens", CAMERA),
    ("lens_make", "Lens make", CAMERA),
    ("lens_serial", "Lens serial number", CAMERA),
    ("exposure", "Shutter speed", EXPOSURE),
    ("aperture", "Aperture", EXPOSURE),
    ("iso", "ISO", EXPOSURE),
    ("focal_length", "Focal length", EXPOSURE),
    ("focal_length_35mm", "35 mm equivalent", EXPOSURE),
    ("exposure_compensation", "Exposure compensation", EXPOSURE),
    ("exposure_program", "Exposure program", EXPOSURE),
    ("exposure_mode", "Exposure mode", EXPOSURE),
    ("metering_mode", "Metering mode", EXPOSURE),
    ("flash", "Flash", EXPOSURE),
    ("captured_at", "Captured", DATES),
    ("digitized_at", "Digitized", DATES),
    ("modified_at", "Metadata modified", DATES),
    ("file_created_at", "File created", DATES),
    ("file_modified_at", "File modified", DATES),
    ("latitude", "Latitude", LOCATION),
    ("longitude", "Longitude", LOCATION),
    ("altitude", "Altitude", LOCATION),
    ("color_space", "Color space", COLOR),
    ("color_profile", "Color profile", COLOR),
    ("bit_depth", "Bit depth", COLOR),
    ("white_balance", "White balance", COLOR),
    ("software", "Software", COLOR),
    ("artist", "Photographer / artist", RIGHTS),
    ("copyright", "Copyright", RIGHTS),
    ("title", "Title", RIGHTS),
    ("description", "Description", RIGHTS),
];

const EXTRA_FIELDS: &[(&str, &str, &str)] = &[
    ("file_bytes", "Exact size", FILE),
    ("read_only", "Read-only", FILE),
    ("file_accessed_at", "File accessed", DATES),
    ("lens_model", "Lens model", CAMERA),
    ("width", "Width", FILE),
    ("height", "Height", FILE),
    ("display_dimensions", "Rendered dimensions", FILE),
    ("frame_count", "Frames", FILE),
    ("animation", "Animation", FILE),
    ("compression", "Compression", FILE),
    ("dpi", "Resolution", FILE),
    ("resolution", "Resolution", FILE),
    ("resolution_unit", "Resolution unit", FILE),
    ("x_resolution", "Horizontal resolution", FILE),
    ("y_resolution", "Vertical resolution", FILE),
    ("exif_orientation", "EXIF orientation", FILE),
    ("make", "Camera make", CAMERA),
    ("model", "Camera model", CAMERA),
    ("serial_number", "Serial number", CAMERA),
    ("body_serial_number", "Camera serial number", CAMERA),
    ("lens_serial_number", "Lens serial number", CAMERA),
    ("firmware", "Firmware", CAMERA),
    ("focal_length_35_mm", "35 mm equivalent", EXPOSURE),
    ("exposure_bias", "Exposure compensation", EXPOSURE),
    ("brightness", "Brightness", EXPOSURE),
    ("max_aperture", "Maximum aperture", EXPOSURE),
    ("subject_distance", "Subject distance", EXPOSURE),
    ("digital_zoom", "Digital zoom", EXPOSURE),
    ("subsecond", "Capture subseconds", DATES),
    ("offset_time", "Time-zone offset", DATES),
    ("offset_time_original", "Capture time-zone offset", DATES),
    ("gps_latitude", "GPS latitude", LOCATION),
    ("gps_longitude", "GPS longitude", LOCATION),
    ("gps_altitude", "GPS altitude", LOCATION),
    ("gps_date", "GPS date", LOCATION),
    ("gps_time", "GPS time", LOCATION),
    ("gps_direction", "GPS direction", LOCATION),
    ("location", "Location", LOCATION),
    ("city", "City", LOCATION),
    ("country", "Country", LOCATION),
    ("histogram", "Histogram", COLOR),
    ("raw_rendering", "RAW rendering", COLOR),
    ("decoder", "Decoder", COLOR),
    ("rendering", "Rendering", COLOR),
    ("output_color_space", "Output color space", COLOR),
    ("components", "Color components", COLOR),
    ("gamma", "Gamma", COLOR),
    ("author", "Author", RIGHTS),
    ("creator", "Creator", RIGHTS),
    ("owner", "Owner", RIGHTS),
    ("owner_name", "Owner name", RIGHTS),
    ("comment", "Comment", RIGHTS),
    ("user_comment", "User comment", RIGHTS),
    ("rating", "Embedded rating", RIGHTS),
    ("keywords", "Keywords", RIGHTS),
    ("rights", "Rights", RIGHTS),
];

/// A summary row's name in the interface language (`info.field.<key>`).
fn label_for(key: &str, label: &str) -> String {
    crate::lang::try_t(&format!("info.field.{key}")).unwrap_or(label).to_owned()
}

/// Organize all available entries without merging aliases or discarding unknowns.
/// Whitespace-only values are hidden unless requested. Missing common fields use
/// an empty string; the presentation layer can display an em dash for them.
pub fn metadata_sections(metadata: &Metadata, show_empty: bool) -> Vec<MetadataSection> {
    let mut groups: BTreeMap<String, Vec<MetadataField>> = BTreeMap::new();
    let mut present = BTreeSet::new();
    // Keep the useful summary in a stable photographic order.
    for &(key, label, section) in COMMON_FIELDS.iter().chain(EXTRA_FIELDS.iter()) {
        if let Some(value) = metadata.get(key) {
            present.insert(key);
            if show_empty || !value.trim().is_empty() {
                push(&mut groups, section, key, label_for(key, label), value.clone());
            }
        } else if show_empty && COMMON_FIELDS.iter().any(|(common, _, _)| *common == key) {
            push(&mut groups, section, key, label_for(key, label), String::new());
        }
    }
    for (key, value) in metadata {
        if present.contains(key.as_str()) || (!show_empty && value.trim().is_empty()) {
            continue;
        }
        let (section, label) = source_field(key);
        push(&mut groups, &section, key, label, value.clone());
    }
    let mut sections = Vec::new();
    for name in SUMMARY_SECTIONS {
        if let Some(fields) = groups.remove(name) {
            sections.push(MetadataSection {
                name: name.into(),
                fields,
            });
        }
    }
    let mut remainder: Vec<_> = groups.into_iter().collect();
    remainder
        .sort_by(|(a, _), (b, _)| source_order(a).cmp(&source_order(b)).then_with(|| a.cmp(b)));
    sections.extend(
        remainder
            .into_iter()
            .map(|(name, fields)| MetadataSection { name, fields }),
    );
    sections
}

/// A readable name for any metadata key: the panel's label for summary rows,
/// or "Label (Source)" for source tags such as `EXIF/Photo/Flash`.
pub fn field_title(key: &str) -> String {
    if let Some((_, label, _)) = COMMON_FIELDS
        .iter()
        .chain(EXTRA_FIELDS.iter())
        .find(|(k, _, _)| *k == key)
    {
        return label_for(key, label);
    }
    let (section, label) = source_field(key);
    if section == ADDITIONAL || SUMMARY_SECTIONS.contains(&section.as_str()) {
        label
    } else {
        format!("{label} ({section})")
    }
}

fn push(
    groups: &mut BTreeMap<String, Vec<MetadataField>>,
    section: &str,
    key: &str,
    label: String,
    value: String,
) {
    groups
        .entry(section.into())
        .or_default()
        .push(MetadataField {
            key: key.into(),
            label,
            value,
        });
}

fn source_order(name: &str) -> u8 {
    match name {
        "EXIF · Image" => 0,
        "EXIF · Photo" => 1,
        "EXIF · Interoperability" => 2,
        "EXIF · Thumbnail" => 3,
        _ if name.starts_with("EXIF") => 4,
        "RAW" => 5,
        "XMP" => 6,
        "IPTC" => 7,
        "PNG" | "JPEG" | "Photoshop" => 8,
        ADDITIONAL => 10,
        _ => 9,
    }
}

fn source_field(key: &str) -> (String, String) {
    let parts: Vec<&str> = key.split('/').collect();
    let namespace = parts.first().copied().unwrap_or_default();
    if namespace.eq_ignore_ascii_case("EXIF") {
        let context = parts.get(1).copied().unwrap_or("Other");
        let name = if context.eq_ignore_ascii_case("GPS") {
            LOCATION.into()
        } else {
            let context = match context.to_ascii_lowercase().as_str() {
                "image" => "Image".into(),
                "photo" => "Photo".into(),
                "interop" => "Interoperability".into(),
                "thumbnail" => "Thumbnail".into(),
                _ => context.to_string(),
            };
            format!("EXIF · {context}")
        };
        let label_parts = if parts.len() > 2 {
            &parts[2..]
        } else {
            &parts[1..]
        };
        let label = label_path(label_parts);
        return (
            name,
            if label.is_empty() {
                "EXIF".into()
            } else {
                label
            },
        );
    }
    for source in ["RAW", "XMP", "IPTC", "PNG", "JPEG", "Photoshop"] {
        if namespace.eq_ignore_ascii_case(source) {
            let label = label_path(&parts[1..]);
            return (
                source.into(),
                if label.is_empty() {
                    source.into()
                } else {
                    label
                },
            );
        }
    }
    (ADDITIONAL.into(), label_path(&parts))
}

fn label_path(parts: &[&str]) -> String {
    parts
        .iter()
        .map(|part| humanize(part))
        .collect::<Vec<_>>()
        .join(" · ")
}

fn humanize(value: &str) -> String {
    // Namespaced XMP properties and numeric IPTC record:dataset identifiers are
    // more useful with their exact colon notation intact.
    if value.contains(':') {
        return value.into();
    }
    let mut words = Vec::new();
    for token in value
        .split(|c: char| c == '_' || c == '-' || c.is_whitespace())
        .filter(|s| !s.is_empty())
    {
        if token.starts_with("0x") && token[2..].chars().all(|c| c.is_ascii_hexdigit()) {
            words.push(token.to_string());
            continue;
        }
        let characters: Vec<char> = token.chars().collect();
        let mut word = String::new();
        for (index, &character) in characters.iter().enumerate() {
            let previous = index.checked_sub(1).map(|i| characters[i]);
            let next = characters.get(index + 1).copied();
            if character.is_uppercase()
                && previous.is_some_and(|c| c.is_lowercase() || c.is_ascii_digit())
                || (character.is_uppercase()
                    && previous.is_some_and(char::is_uppercase)
                    && next.is_some_and(char::is_lowercase))
            {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
            }
            word.push(character);
        }
        if !word.is_empty() {
            words.push(word);
        }
    }
    let text = words.join(" ");
    let mut characters = text.chars();
    match characters.next() {
        Some(first) => first.to_uppercase().chain(characters).collect(),
        None => value.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The panel's row and section names come from the language file; the
    /// English file says exactly what the tables here say.
    #[test]
    fn every_summary_row_and_section_is_named_in_the_language_file() {
        for (key, label, _) in COMMON_FIELDS.iter().chain(EXTRA_FIELDS.iter()) {
            assert_eq!(
                crate::lang::try_t(&format!("info.field.{key}")),
                Some(*label),
                "info.field.{key} in lang/en.toml"
            );
            assert_eq!(field_title(key), *label);
        }
        for name in SUMMARY_SECTIONS.iter().chain([&ADDITIONAL]) {
            let section = MetadataSection { name: (*name).into(), fields: vec![] };
            assert_eq!(section.title(), *name, "its info.section key in lang/en.toml");
        }
        let source = MetadataSection { name: "EXIF · Photo".into(), fields: vec![] };
        assert_eq!(source.title(), "EXIF · Photo", "source sections keep their technical names");
    }

    fn values(pairs: &[(&str, &str)]) -> Metadata {
        pairs
            .iter()
            .map(|(key, value)| ((*key).into(), (*value).into()))
            .collect()
    }

    #[test]
    fn every_supplied_field_survives_including_unknown_sources_and_aliases() {
        let metadata = values(&[
            ("camera", "Nikon D3S"),
            ("EXIF/Image/Make", "Nikon"),
            ("EXIF/Image/Model", "D3S"),
            ("EXIF/Image/Unknown_0xABCD", "42"),
            ("EXIF/Photo/ExposureTime", "1/250 s"),
            ("RAW/SensorTemperature", "22.5 °C"),
            ("XMP/dc:creator", "Photographer"),
            ("IPTC/2:80", "Author"),
            ("some_future_field", "unrecognized but useful"),
            ("arbitrary/source/value", "line 1\nline 2"),
        ]);
        let sections = metadata_sections(&metadata, false);
        let flattened: BTreeMap<_, _> = sections
            .iter()
            .flat_map(|s| s.fields.iter())
            .map(|f| (f.key.clone(), f.value.clone()))
            .collect();
        assert_eq!(flattened, metadata);
        assert_eq!(
            sections.iter().map(|s| s.fields.len()).sum::<usize>(),
            metadata.len()
        );
        assert!(sections.iter().any(|s| s.name == "Additional metadata"));
        let unknown = sections
            .iter()
            .flat_map(|s| &s.fields)
            .find(|f| f.key.ends_with("Unknown_0xABCD"))
            .unwrap();
        assert_eq!(unknown.label, "Unknown 0xABCD");
    }

    #[test]
    fn convenient_photographic_values_and_gps_have_useful_groups() {
        let sections = metadata_sections(
            &values(&[
                ("path", "D:\\Photos\\image.jpg"),
                ("camera", "Camera"),
                ("aperture", "f/2.8"),
                ("captured_at", "2026:11:12 12:00:00"),
                ("EXIF/GPS/GPSLatitude", "0 deg 0 min 0 sec"),
                ("color_profile", "ICC"),
                ("copyright", "Photographer"),
                ("EXIF/Photo/LensModel", "Lens"),
                ("EXIF/Thumbnail/Image/Orientation", "1"),
            ]),
            false,
        );
        for (key, group) in [
            ("path", FILE),
            ("camera", CAMERA),
            ("aperture", EXPOSURE),
            ("captured_at", DATES),
            ("EXIF/GPS/GPSLatitude", LOCATION),
            ("color_profile", COLOR),
            ("copyright", RIGHTS),
            ("EXIF/Photo/LensModel", "EXIF · Photo"),
            ("EXIF/Thumbnail/Image/Orientation", "EXIF · Thumbnail"),
        ] {
            assert!(
                sections.iter().any(|section| section.name == group
                    && section.fields.iter().any(|field| field.key == key)),
                "{key} should be in {group}"
            );
        }
    }

    #[test]
    fn empty_toggle_adds_common_fields_but_never_treats_zero_or_unknown_as_missing() {
        let metadata = values(&[
            ("iso", "0"),
            ("lens", "Unknown"),
            ("artist", "  "),
            ("future", ""),
        ]);
        let compact = metadata_sections(&metadata, false);
        let keys: Vec<_> = compact
            .iter()
            .flat_map(|s| s.fields.iter().map(|f| f.key.as_str()))
            .collect();
        assert_eq!(keys.len(), 2);
        assert!(keys.contains(&"iso") && keys.contains(&"lens"));
        let all = metadata_sections(&metadata, true);
        assert!(
            all.iter()
                .flat_map(|s| &s.fields)
                .any(|f| f.key == "camera" && f.value.is_empty())
        );
        assert!(
            all.iter()
                .flat_map(|s| &s.fields)
                .any(|f| f.key == "future")
        );
        for (key, value) in &metadata {
            assert!(
                all.iter()
                    .flat_map(|s| &s.fields)
                    .any(|f| &f.key == key && &f.value == value)
            );
        }
    }

    #[test]
    fn missing_metadata_is_quiet_by_default_and_empty_rows_have_stable_keys() {
        assert!(metadata_sections(&Metadata::new(), false).is_empty());
        let sections = metadata_sections(&Metadata::new(), true);
        let fields: Vec<_> = sections.iter().flat_map(|s| &s.fields).collect();
        assert!(!fields.is_empty());
        assert!(fields.iter().all(|f| f.value.is_empty()));
        assert_eq!(
            fields.iter().map(|f| &f.key).collect::<BTreeSet<_>>().len(),
            fields.len()
        );
    }
}
