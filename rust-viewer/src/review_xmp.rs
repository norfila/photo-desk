//! Star ratings and pick/reject flags stored with the photos, the way Lightroom
//! Classic stores them: embedded XMP for JPEG, PNG, TIFF and DNG, and an `.xmp`
//! sidecar beside camera RAW and HEIF files.
//!
//! * Stars: `xmp:Rating` (0–5).
//! * Flags: `xmpDM:pick` (1 pick, 0 none, −1 reject), as written by Lightroom
//!   Classic 13.2 and later, plus `xmpDM:good` for Lightroom (desktop/mobile).
//!   When reading, Bridge's `xmp:Rating="-1"` is also understood as a reject.
//!
//! Keywords (see `keywords.rs`) are stored the same way and travel through
//! the same rewrite, so a photo that gets a rating and a keyword is written
//! once. In a JPEG that also carries its keywords in the older IPTC block,
//! that block is updated with them.
//!
//! A position (see `gps.rs`) travels through the same rewrite. Its home is
//! the EXIF data of a JPEG or TIFF (`exif_gps.rs`), where cameras, Explorer
//! and Lightroom keep it; XMP that names a position as well is kept in step.
//! A PNG and a sidecar hold it in their XMP.
//!
//! Only the XMP packet (and those IPTC keywords) change. Image data and every
//! other metadata block are copied byte for byte, the edited packet must parse
//! as XML before anything is written, and the original is replaced atomically.

use crate::exif_gps;
use crate::gps;
use crate::iptc;
use crate::keywords::{self, KeywordSet};
use crate::library::{extension, is_raw};
use crate::platform;
use crate::xp_keywords;
use std::fs::{self, File};
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
#[cfg(any(windows, test))]
use std::sync::atomic::{AtomicU64, Ordering};

const XMP_NS: &str = "http://ns.adobe.com/xap/1.0/";
const DM_NS: &str = "http://ns.adobe.com/xmp/1.0/DynamicMedia/";
const EXIF_NS: &str = "http://ns.adobe.com/exif/1.0/";
/// The XMP fields a position consists of.
const POSITION_FIELDS: [&str; 4] = ["GPSLatitude", "GPSLongitude", "GPSAltitude", "GPSAltitudeRef"];
const JPEG_XMP_HEADER: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
const JPEG_XMP_EXTENSION: &[u8] = b"http://ns.adobe.com/xmp/extension/\0";
const PNG_XMP_KEYWORD: &[u8] = b"XML:com.adobe.xmp";
const MAX_PACKET: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Storage {
    /// Inside the image file itself.
    Embedded,
    /// In `<name>.xmp` beside the image, as Lightroom does for RAW and HEIF.
    Sidecar,
    /// Kept only in Photo Desk's own library.
    LibraryOnly,
}

pub fn storage(path: &Path) -> Storage {
    match extension(path).as_str() {
        "jpg" | "jpeg" | "jpe" | "jfif" | "png" | "tif" | "tiff" | "dng" => Storage::Embedded,
        "heic" | "heif" | "hif" | "avif" => Storage::Sidecar,
        _ if is_raw(path) => Storage::Sidecar,
        _ => Storage::LibraryOnly,
    }
}

pub fn sidecar_path(path: &Path) -> PathBuf {
    let usual = path.with_extension("xmp");
    // Some programs write its ending in capitals. Where that makes it another
    // name, the file that is there counts: a second one beside it would leave
    // each program with its own.
    if cfg!(not(windows)) && !usual.exists() {
        let capitals = path.with_extension("XMP");
        if capitals.exists() {
            return capitals;
        }
    }
    usual
}

/// Whether the photo's position is kept in XMP (a sidecar, a PNG's packet)
/// and not in EXIF data of its own that this program writes.
pub fn position_lives_in_xmp(path: &Path) -> bool {
    storage(path) == Storage::Sidecar || extension(path) == "png"
}

/// What a file says about its review. `None` fields were not recorded there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileReview {
    pub rating: Option<u8>,
    pub flag: Option<&'static str>,
}
impl FileReview {
    pub fn is_empty(&self) -> bool {
        self.rating.is_none() && self.flag.is_none()
    }
}

/// The review recorded in the file or its sidecar.
#[cfg(test)]
pub fn read_review(path: &Path) -> io::Result<FileReview> {
    read_file(path).map(|(review, _)| review)
}

/// Write the rating and flag into the photo (or its sidecar).
#[cfg(test)]
pub fn write_review(path: &Path, rating: u8, flag: &str) -> io::Result<Storage> {
    let edit = Edit { review: Some((rating, flag.to_owned())), ..Edit::default() };
    write_metadata(path, &edit).map(|written| written.storage)
}

/// What one rewrite of a photo changes. `None` leaves that part as it is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Edit {
    /// The rating (0 to 5) and the flag ("none", "pick" or "reject").
    pub review: Option<(u8, String)>,
    /// Keywords to add to and to take from the ones the photo has.
    pub keywords: Option<keywords::Change>,
    /// A new position, or taking the position away.
    pub position: Option<gps::Change>,
}

impl Edit {
    /// Take in a later edit of the same photo: its rating and its position
    /// replace this one's, its keyword steps follow this one's.
    pub fn merge(&mut self, later: Edit) {
        if later.review.is_some() {
            self.review = later.review;
        }
        if later.position.is_some() {
            self.position = later.position;
        }
        match (&mut self.keywords, later.keywords) {
            (Some(earlier), Some(later)) => earlier.0.extend(later.0),
            (None, Some(later)) => self.keywords = Some(later),
            (_, None) => {}
        }
    }
}

/// What a rewrite did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    pub storage: Storage,
    /// The photo's keywords after the edit, when it changed keywords.
    pub keywords: Option<KeywordSet>,
}

/// One of the three things an edit can change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Review,
    Keywords,
    Position,
}

/// Apply `edit` in one rewrite; where the photo refuses that, each part on
/// its own, so a photo whose keywords cannot be changed still takes its
/// rating and its position. Returns where the photo's metadata lives, when
/// anything was written, and the parts that were not.
pub fn write_parts(path: &Path, edit: &Edit) -> (Option<Storage>, Vec<(Part, io::Error)>) {
    let parts: Vec<(Part, Edit)> = [
        (Part::Review, Edit { review: edit.review.clone(), ..Default::default() }),
        (Part::Keywords, Edit { keywords: edit.keywords.clone(), ..Default::default() }),
        (Part::Position, Edit { position: edit.position, ..Default::default() }),
    ]
    .into_iter()
    .filter(|(_, alone)| *alone != Edit::default())
    .collect();
    match write_metadata(path, edit) {
        Ok(written) => (Some(written.storage), Vec::new()),
        Err(error) if parts.len() <= 1 => (None, parts.first().map(|(part, _)| (*part, error)).into_iter().collect()),
        Err(_) => {
            let mut storage = None;
            let mut failed = Vec::new();
            for (part, alone) in &parts {
                match write_metadata(path, alone) {
                    Ok(written) => storage = Some(written.storage),
                    Err(error) => failed.push((*part, error)),
                }
            }
            (storage, failed)
        }
    }
}

/// Apply `edit` to the photo (or its sidecar) in one rewrite. A photo whose
/// format holds no metadata (`Storage::LibraryOnly`) is left alone; asking
/// for keywords there is an error, since they have no other place to live.
pub fn write_metadata(path: &Path, edit: &Edit) -> io::Result<Written> {
    if let Some((rating, flag)) = &edit.review {
        if *rating > 5 || !matches!(flag.as_str(), "none" | "pick" | "reject") {
            return Err(invalid("Invalid rating or flag"));
        }
    }
    let kind = storage(path);
    let mut keywords = None;
    match kind {
        Storage::LibraryOnly => {
            if edit.keywords.is_some() || edit.position.is_some() {
                return Err(refused(Refusal::Format));
            }
        }
        Storage::Sidecar => {
            let sidecar = sidecar_path(path);
            let existing = match fs::read(&sidecar) {
                Ok(bytes) => Some(String::from_utf8(bytes).map_err(|_| {
                    invalid("The existing .xmp sidecar is not UTF-8 text; it was left unchanged")
                })?),
                Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                Err(error) => return Err(error),
            };
            let (packet, set, _) = edit_packet(existing.as_deref(), edit, &[], false, true)?;
            keywords = set;
            if let Some(packet) = packet.filter(|packet| existing.as_deref() != Some(packet.as_str())) {
                replace_file_contents(&sidecar, packet.as_bytes(), existing.is_some())?;
            }
        }
        Storage::Embedded => {
            let bytes = fs::read(path)?;
            let (updated, set) = match extension(path).as_str() {
                "png" => png_with_edit(&bytes, edit)?,
                "tif" | "tiff" | "dng" => tiff_with_edit(&bytes, edit)?,
                _ => jpeg_with_edit(&bytes, edit)?,
            };
            keywords = set;
            if updated != bytes {
                replace_file_contents(path, &updated, true)?;
            }
        }
    }
    Ok(Written { storage: kind, keywords })
}

/// The XMP packet of the photo or its sidecar and the keywords of its IPTC
/// block, reading only headers.
fn read_blocks(path: &Path) -> io::Result<(Option<Vec<u8>>, Vec<String>)> {
    Ok(match storage(path) {
        Storage::LibraryOnly => (None, Vec::new()),
        Storage::Sidecar => match fs::read(sidecar_path(path)) {
            Ok(bytes) => (Some(bytes), Vec::new()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => (None, Vec::new()),
            Err(error) => return Err(error),
        },
        Storage::Embedded => {
            let mut file = BufReader::new(File::open(path)?);
            match extension(path).as_str() {
                "png" => (read_png_packet(&mut file)?, Vec::new()),
                "tif" | "tiff" | "dng" => (read_tiff_packet(&mut file)?, Vec::new()),
                _ => {
                    let (packet, photoshop, exif) = read_jpeg_blocks(&mut file)?;
                    // For showing, an IPTC block or a Windows field that
                    // cannot be read is skipped; a write to that photo is
                    // refused instead.
                    let iptc = photoshop.and_then(|payload| iptc::keywords(&payload).ok().flatten());
                    let windows = exif.and_then(|block| xp_keywords::keywords(&block).ok().flatten());
                    (packet, flat_names(iptc.unwrap_or_default(), &windows.unwrap_or_default()))
                }
            }
        }
    })
}

/// The keywords recorded in the photo or its sidecar, reading only headers.
/// A photo without any has an empty set.
pub fn read_keywords(path: &Path) -> io::Result<KeywordSet> {
    read_file(path).map(|(_, keywords)| keywords)
}

/// The plain keyword names a photo carries outside its XMP: those of its
/// IPTC block, then those only Windows' field has.
fn flat_names(mut iptc: Vec<String>, windows: &[String]) -> Vec<String> {
    for name in windows {
        if !iptc.contains(name) {
            iptc.push(name.clone());
        }
    }
    iptc
}

/// The review and the keywords of a photo, with one look into the file.
pub fn read_file(path: &Path) -> io::Result<(FileReview, KeywordSet)> {
    let (packet, flat) = read_blocks(path)?;
    let packet = packet.map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
    let packet = packet.as_deref().unwrap_or("");
    Ok((review_from_packet(packet), keywords::read(packet, &flat)))
}

/// [`read_file`] for the pass that reads a whole folder in the background.
/// A photo that is being replaced at that moment (a rating or keyword on its
/// way into the file) is missing or locked for an instant; it is read again
/// rather than taken for a photo without keywords.
pub fn read_file_patiently(path: &Path) -> io::Result<(FileReview, KeywordSet)> {
    let mut tries = 0;
    loop {
        match read_file(path) {
            Err(error) if tries < 5 && being_replaced(&error) => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(30));
            }
            result => return result,
        }
    }
}

/// Not found, access denied, or Windows' sharing and lock violations.
fn being_replaced(error: &io::Error) -> bool {
    matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied)
        || (cfg!(windows) && matches!(error.raw_os_error(), Some(32 | 33)))
}

/// What `edit` makes of a packet: the packet to store, or `None` when the
/// edit leaves the photo as it is; the photo's keywords afterwards, if the
/// edit is about keywords; and whether those changed. `flat` are keywords
/// found outside the packet (IPTC); they count as the photo's keywords too,
/// so that none is lost. `position_home` says the packet is where this
/// photo's position lives (a sidecar, a PNG); elsewhere the EXIF data is,
/// and the packet only follows if it names a position already.
fn edit_packet(
    existing: Option<&str>,
    edit: &Edit,
    flat: &[String],
    wrapper: bool,
    position_home: bool,
) -> io::Result<(Option<String>, Option<KeywordSet>, bool)> {
    let existing = existing.filter(|p| !p.trim_matches(|c: char| c.is_whitespace() || c == '\0').is_empty());
    let mut packet = match &edit.review {
        Some((rating, flag)) => Some(apply_review(existing, *rating, flag, wrapper)?),
        None => None,
    };
    let (mut set, mut changed) = (None, false);
    if let Some(change) = &edit.keywords {
        let fresh;
        let base = match (packet.as_deref(), existing) {
            (Some(packet), _) | (None, Some(packet)) => packet,
            (None, None) => {
                fresh = new_packet(0, "0", None, wrapper);
                &fresh
            }
        };
        let (updated, keywords) = keywords::apply(base, change, flat)?;
        if let Some(updated) = updated {
            validate(&updated)?;
            packet = Some(updated);
            changed = true;
        }
        set = Some(keywords);
    }
    if let Some(change) = edit.position {
        let updated = match (packet.as_deref().or(existing), change) {
            (Some(base), _) => apply_position(base, change, position_home)?,
            (None, gps::Change::Set(_)) if position_home => apply_position(&new_packet(0, "0", None, wrapper), change, true)?,
            (None, _) => None,
        };
        if updated.is_some() {
            packet = updated;
        }
    }
    Ok((packet, set, changed))
}

/// Whether a packet names a position field.
fn names_position(bytes: &[u8]) -> bool {
    POSITION_FIELDS[..3].iter().any(|name| {
        let marker = format!(":{name}");
        bytes.windows(marker.len()).any(|window| window == marker.as_bytes())
    })
}

/// A stored packet as text. Editing keywords or a position in it needs it to
/// be exact; the review fields are plain ASCII and have always tolerated
/// stray bytes.
fn packet_text(bytes: &[u8], edit: &Edit, position_home: bool) -> io::Result<String> {
    let position = edit.position.is_some() && (position_home || names_position(bytes));
    if edit.keywords.is_some() || position {
        String::from_utf8(bytes.to_vec())
            .map_err(|_| refused(Refusal::XmpUnreadable))
    } else {
        Ok(String::from_utf8_lossy(bytes).into_owned())
    }
}

// ---------------------------------------------------------------------------
// XMP packet editing

/// Return `packet` with the review applied, or a new packet when there is none.
/// Existing properties are edited where they are; new ones go into their own
/// `rdf:Description`, which keeps every namespace declaration in scope.
pub fn apply_review(packet: Option<&str>, rating: u8, flag: &str, wrapper: bool) -> io::Result<String> {
    let rating_text = rating.to_string();
    let (pick, good) = match flag {
        "pick" => ("1", Some("true")),
        "reject" => ("-1", Some("false")),
        _ => ("0", None),
    };
    let Some(packet) = packet.filter(|p| !p.trim_matches(|c: char| c.is_whitespace() || c == '\0').is_empty()) else {
        return Ok(new_packet(rating, pick, good, wrapper));
    };
    if !packet.contains("</rdf:RDF>") {
        return Err(invalid(
            "The existing XMP could not be understood; it was left unchanged",
        ));
    }
    let mut xml = packet.to_owned();
    let mut additions: Vec<(&str, &str, &str, String)> = Vec::new();
    let xmp_prefixes = prefixes(&xml, XMP_NS, &["xmp", "xap"]);
    let dm_prefixes = prefixes(&xml, DM_NS, &["xmpDM"]);
    // Bridge writes -1 into xmp:Rating for rejects; stars and flags are separate here.
    if !set_property(&mut xml, &xmp_prefixes, "Rating", Some(&rating_text)) && rating > 0 {
        additions.push(("xmp", XMP_NS, "Rating", rating_text.clone()));
    }
    if !set_property(&mut xml, &dm_prefixes, "pick", Some(pick)) && flag != "none" {
        additions.push(("xmpDM", DM_NS, "pick", pick.into()));
    }
    let good_present = set_property(&mut xml, &dm_prefixes, "good", good);
    if !good_present {
        if let Some(good) = good {
            additions.push(("xmpDM", DM_NS, "good", good.into()));
        }
    }
    add_description(&mut xml, &additions)?;
    validate(&xml)?;
    Ok(xml)
}

/// Put properties the packet does not have yet into an `rdf:Description`
/// of their own, which keeps every namespace declaration in scope.
fn add_description(xml: &mut String, additions: &[(&str, &str, &str, String)]) -> io::Result<()> {
    if additions.is_empty() {
        return Ok(());
    }
    let end = xml
        .rfind("</rdf:RDF>")
        .ok_or_else(|| invalid("The existing XMP has no rdf:RDF element; it was left unchanged"))?;
    let mut description = String::from("<rdf:Description rdf:about=\"\"");
    let mut declared: Vec<&str> = Vec::new();
    for (prefix, namespace, _, _) in additions {
        if !declared.contains(prefix) {
            description.push_str(&format!(" xmlns:{prefix}=\"{namespace}\""));
            declared.push(prefix);
        }
    }
    for (prefix, _, name, value) in additions {
        description.push_str(&format!(" {prefix}:{name}=\"{value}\""));
    }
    description.push_str("/>\n ");
    xml.insert_str(end, &description);
    Ok(())
}

/// The position a packet names, if it names a usable one.
pub fn position_from_packet(xml: &str) -> Option<gps::Position> {
    let exif = prefixes(xml, EXIF_NS, &["exif"]);
    let field = |name: &str| property(xml, &exif, name);
    gps::Position::from_xmp(
        &field("GPSLatitude")?,
        &field("GPSLongitude")?,
        field("GPSAltitude").as_deref(),
        field("GPSAltitudeRef").as_deref(),
    )
}

/// The packet with the position changed, or `None` when that changes
/// nothing. A packet that names no position gets one only with `add`.
fn apply_position(packet: &str, change: gps::Change, add: bool) -> io::Result<Option<String>> {
    let exif = prefixes(packet, EXIF_NS, &["exif"]);
    let present = POSITION_FIELDS[..2].iter().any(|name| property(packet, &exif, name).is_some());
    let mut xml = packet.to_owned();
    let mut additions = Vec::new();
    match change {
        gps::Change::Remove => {
            for name in POSITION_FIELDS {
                set_property(&mut xml, &exif, name, None);
            }
        }
        gps::Change::Set(position) => {
            // The same place written another way is left as it is.
            if (!present && !add) || position_from_packet(packet) == Some(position) {
                return Ok(None);
            }
            let (altitude, below) = position.xmp_altitude().unzip();
            let values = [
                Some(position.xmp_latitude()),
                Some(position.xmp_longitude()),
                altitude,
                below.map(str::to_owned),
            ];
            for (name, value) in POSITION_FIELDS.into_iter().zip(values) {
                if !set_property(&mut xml, &exif, name, value.as_deref()) {
                    if let Some(value) = value {
                        additions.push(("exif", EXIF_NS, name, value));
                    }
                }
            }
        }
    }
    add_description(&mut xml, &additions)?;
    if xml == packet {
        return Ok(None);
    }
    validate(&xml)?;
    Ok(Some(xml))
}

fn new_packet(rating: u8, pick: &str, good: Option<&str>, wrapper: bool) -> String {
    let mut attributes = String::new();
    if rating > 0 {
        attributes.push_str(&format!("\n    xmp:Rating=\"{rating}\""));
    }
    if pick != "0" {
        attributes.push_str(&format!("\n    xmpDM:pick=\"{pick}\""));
    }
    if let Some(good) = good {
        attributes.push_str(&format!("\n    xmpDM:good=\"{good}\""));
    }
    let body = format!(
        "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\" x:xmptk=\"Photo Desk\">\n <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n  <rdf:Description rdf:about=\"\"\n    xmlns:xmp=\"{XMP_NS}\"\n    xmlns:xmpDM=\"{DM_NS}\"{attributes}/>\n </rdf:RDF>\n</x:xmpmeta>\n"
    );
    if wrapper {
        // Padding lets other editors update the packet in place later.
        let padding = format!("{}\n", " ".repeat(99)).repeat(20);
        format!(
            "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n{body}{padding}<?xpacket end=\"w\"?>"
        )
    } else {
        body
    }
}

/// Namespace prefixes bound to `namespace`, plus conventional fallbacks.
pub(crate) fn prefixes(xml: &str, namespace: &str, fallback: &[&str]) -> Vec<String> {
    let mut found: Vec<String> = fallback.iter().map(|p| (*p).to_owned()).collect();
    for quote in ['"', '\''] {
        let needle = format!("={quote}{namespace}{quote}");
        let mut from = 0;
        while let Some(index) = xml[from..].find(&needle) {
            let at = from + index;
            let head = &xml[..at];
            if let Some(start) = head.rfind("xmlns:") {
                let prefix = head[start + 6..].trim();
                if !prefix.is_empty()
                    && prefix.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-' || c == '.')
                    && !found.iter().any(|p| p == prefix)
                {
                    found.push(prefix.to_owned());
                }
            }
            from = at + needle.len();
        }
    }
    found
}

/// Replace (or with `None` remove) every attribute or simple element named
/// `prefix:name`. Returns whether the property was present.
pub(crate) fn set_property(xml: &mut String, prefixes: &[String], name: &str, value: Option<&str>) -> bool {
    let mut present = false;
    for prefix in prefixes {
        let qualified = format!("{prefix}:{name}");
        // Attributes: whitespace, name, optional spaces, '=', quoted value.
        let mut from = 0;
        while let Some((start, value_start, value_end, quote_end)) = find_attribute(xml, &qualified, from) {
            present = true;
            match value {
                Some(value) => {
                    xml.replace_range(value_start..value_end, value);
                    from = value_start + value.len() + 1;
                }
                None => {
                    xml.replace_range(start..quote_end, "");
                    from = start;
                }
            }
        }
        // Simple elements: <prefix:name>value</prefix:name>
        let open = format!("<{qualified}>");
        let close = format!("</{qualified}>");
        let mut from = 0;
        while let Some(index) = xml[from..].find(&open) {
            let start = from + index;
            let content = start + open.len();
            let Some(end) = xml[content..].find(&close).map(|i| content + i) else {
                break;
            };
            present = true;
            match value {
                Some(value) => {
                    xml.replace_range(content..end, value);
                    from = content + value.len() + close.len();
                }
                None => {
                    xml.replace_range(start..end + close.len(), "");
                    from = start;
                }
            }
        }
    }
    present
}

/// (attribute start incl. leading whitespace, value start, value end, end after quote)
fn find_attribute(xml: &str, qualified: &str, from: usize) -> Option<(usize, usize, usize, usize)> {
    let mut search = from;
    while let Some(index) = xml[search..].find(qualified) {
        let at = search + index;
        search = at + qualified.len();
        let before = xml[..at].chars().next_back();
        if !before.is_some_and(char::is_whitespace) {
            continue;
        }
        let rest = &xml[search..];
        let trimmed = rest.trim_start();
        let Some(after_equals) = trimmed.strip_prefix('=') else {
            continue;
        };
        let after_equals = after_equals.trim_start();
        let Some(quote) = after_equals.chars().next().filter(|c| *c == '"' || *c == '\'') else {
            continue;
        };
        let value_start = xml.len() - after_equals.len() + 1;
        let value_end = value_start + xml[value_start..].find(quote)?;
        let start = xml[..at].trim_end().len();
        return Some((start, value_start, value_end, value_end + 1));
    }
    None
}

pub(crate) fn property(xml: &str, prefixes: &[String], name: &str) -> Option<String> {
    for prefix in prefixes {
        let qualified = format!("{prefix}:{name}");
        if let Some((_, start, end, _)) = find_attribute(xml, &qualified, 0) {
            return Some(xml[start..end].trim().to_owned());
        }
        let open = format!("<{qualified}>");
        if let Some(index) = xml.find(&open) {
            let content = index + open.len();
            if let Some(end) = xml[content..].find(&format!("</{qualified}>")) {
                return Some(xml[content..content + end].trim().to_owned());
            }
        }
    }
    None
}

pub fn review_from_packet(xml: &str) -> FileReview {
    let xmp = prefixes(xml, XMP_NS, &["xmp", "xap"]);
    let dm = prefixes(xml, DM_NS, &["xmpDM"]);
    let raw_rating = property(xml, &xmp, "Rating").and_then(|v| v.parse::<f64>().ok());
    let mut review = FileReview {
        rating: raw_rating
            .filter(|v| (0.0..=5.0).contains(v))
            .map(|v| v.round() as u8),
        flag: None,
    };
    review.flag = match property(xml, &dm, "pick").and_then(|v| v.parse::<i32>().ok()) {
        Some(1) => Some("pick"),
        Some(-1) => Some("reject"),
        Some(0) => Some("none"),
        _ => None,
    };
    if review.flag.is_none() {
        if raw_rating.is_some_and(|v| v < 0.0) {
            review.flag = Some("reject");
        } else if let Some(good) = property(xml, &dm, "good") {
            review.flag = Some(if good.eq_ignore_ascii_case("true") { "pick" } else { "none" });
        }
    }
    review
}

pub(crate) fn validate(xml: &str) -> io::Result<()> {
    let mut reader = quick_xml::Reader::from_str(xml);
    let mut depth: i64 = 0;
    loop {
        match reader.read_event() {
            Ok(quick_xml::events::Event::Start(_)) => depth += 1,
            Ok(quick_xml::events::Event::End(_)) => depth -= 1,
            Ok(quick_xml::events::Event::Eof) => break,
            Ok(_) => {}
            Err(error) => {
                return Err(invalid(&format!(
                    "The updated XMP would not be valid ({error}); the file was left unchanged"
                )));
            }
        }
    }
    if depth != 0 {
        return Err(invalid("The XMP elements are unbalanced; the file was left unchanged"));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Containers

struct JpegLayout {
    xmp: Option<(usize, usize)>,
    insert_at: usize,
    /// How many segments hold an XMP packet; a photo should have one.
    xmp_segments: usize,
    /// The "extension" segments, which hold what did not fit the packet
    /// (a phone's depth map, for example): where the data of each starts
    /// and ends, after the segment's name.
    extension: Vec<(usize, usize)>,
    /// The "Photoshop 3.0" segments: where each starts, where its resources
    /// start, and where it ends.
    photoshop: Vec<(usize, usize, usize)>,
    /// The (first) EXIF segment: where it starts, where its block starts,
    /// and where it ends.
    exif: Option<(usize, usize, usize)>,
    /// Where an EXIF segment goes in a photo that has none: at the start,
    /// behind the JFIF segment if there is one.
    exif_insert_at: usize,
}
fn jpeg_layout(bytes: &[u8]) -> io::Result<JpegLayout> {
    if !bytes.starts_with(&[0xFF, 0xD8]) {
        return Err(invalid("Not a JPEG file"));
    }
    let mut at = 2;
    let mut layout = JpegLayout {
        xmp: None,
        insert_at: 2,
        xmp_segments: 0,
        extension: Vec::new(),
        photoshop: Vec::new(),
        exif: None,
        exif_insert_at: 2,
    };
    let mut leading_app = true;
    let mut leading_jfif = true;
    loop {
        if at + 4 > bytes.len() || bytes[at] != 0xFF {
            return Err(invalid("The JPEG structure could not be read; it was left unchanged"));
        }
        let mut marker_at = at + 1;
        while bytes.get(marker_at) == Some(&0xFF) {
            marker_at += 1;
        }
        let marker = *bytes
            .get(marker_at)
            .ok_or_else(|| invalid("Truncated JPEG"))?;
        if matches!(marker, 0xD9 | 0xDA) {
            break;
        }
        if marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            at = marker_at + 1;
            continue;
        }
        let length = u16::from_be_bytes([
            *bytes.get(marker_at + 1).ok_or_else(|| invalid("Truncated JPEG"))?,
            *bytes.get(marker_at + 2).ok_or_else(|| invalid("Truncated JPEG"))?,
        ]) as usize;
        let end = marker_at + 1 + length;
        if length < 2 || end > bytes.len() {
            return Err(invalid("The JPEG structure could not be read; it was left unchanged"));
        }
        let payload = &bytes[marker_at + 3..end];
        if marker == 0xE1 && payload.starts_with(JPEG_XMP_HEADER) {
            layout.xmp_segments += 1;
            if layout.xmp.is_none() {
                layout.xmp = Some((at, end));
            }
        }
        if marker == 0xE1 && payload.starts_with(JPEG_XMP_EXTENSION) {
            layout.extension.push((marker_at + 3 + JPEG_XMP_EXTENSION.len(), end));
        }
        if marker == 0xE1 && layout.exif.is_none() && payload.starts_with(xp_keywords::SEGMENT_HEADER) {
            layout.exif = Some((at, marker_at + 3 + xp_keywords::SEGMENT_HEADER.len(), end));
        }
        if marker == 0xED && payload.starts_with(iptc::SEGMENT_HEADER) {
            layout.photoshop.push((at, marker_at + 3 + iptc::SEGMENT_HEADER.len(), end));
        }
        if leading_app && matches!(marker, 0xE0 | 0xE1) {
            layout.insert_at = end;
        } else {
            leading_app = false;
        }
        if leading_jfif && marker == 0xE0 {
            layout.exif_insert_at = end;
        } else {
            leading_jfif = false;
        }
        at = end;
    }
    Ok(layout)
}

/// A JPEG segment holds at most this many bytes after its marker.
const JPEG_SEGMENT_LIMIT: usize = 0xFFFF;

/// The packet, with some of its trailing padding given up if that is what
/// it takes to fit a JPEG segment. Editors leave that padding for this.
fn fit_jpeg_packet(packet: String) -> io::Result<String> {
    let room = JPEG_SEGMENT_LIMIT - 2 - JPEG_XMP_HEADER.len();
    if packet.len() <= room {
        return Ok(packet);
    }
    let too_large = || refused(Refusal::TooLarge);
    let excess = packet.len() - room;
    let end = packet.rfind("<?xpacket end").ok_or_else(too_large)?;
    let padding = packet[..end].len() - packet[..end].trim_end_matches([' ', '\n', '\r', '\t']).len();
    // One line break stays before the closing instruction.
    if padding <= excess {
        return Err(too_large());
    }
    let mut fitted = packet;
    fitted.replace_range(end - 1 - excess..end - 1, "");
    Ok(fitted)
}

fn jpeg_segment(marker: u8, header: &[u8], payload: &[u8]) -> io::Result<Vec<u8>> {
    let length = 2 + header.len() + payload.len();
    if length > JPEG_SEGMENT_LIMIT {
        return Err(refused(Refusal::TooLarge));
    }
    let mut segment = Vec::with_capacity(length + 2);
    segment.extend_from_slice(&[0xFF, marker]);
    segment.extend_from_slice(&(length as u16).to_be_bytes());
    segment.extend_from_slice(header);
    segment.extend_from_slice(payload);
    Ok(segment)
}

/// Whether the part of a photo's XMP that lies outside its packet names one
/// of the fields (`:subject`, `:GPSLatitude`). It normally holds only large
/// data, and then the packet is all there is to edit; if it does name one,
/// editing the packet alone could leave the photo saying two things.
fn extension_names(bytes: &[u8], parts: &[(usize, usize)], fields: &[String]) -> bool {
    let mut chunks: Vec<(u32, &[u8])> = Vec::new();
    for &(start, end) in parts {
        // An identifier (32 bytes), the full length, this part's place, data.
        let part = &bytes[start..end];
        let Some(place) = part.get(36..40) else {
            return true;
        };
        chunks.push((u32::from_be_bytes(place.try_into().unwrap()), &part[40..]));
    }
    chunks.sort_by_key(|(place, _)| *place);
    let whole: Vec<u8> = chunks.iter().flat_map(|(_, data)| data.iter().copied()).collect();
    fields.iter().any(|marker| whole.windows(marker.len()).any(|window| window == marker.as_bytes()))
}

fn jpeg_with_edit(bytes: &[u8], edit: &Edit) -> io::Result<(Vec<u8>, Option<KeywordSet>)> {
    let layout = jpeg_layout(bytes)?;
    let photoshop = layout.photoshop.first().map(|&(_, resources, end)| &bytes[resources..end]);
    let exif = layout.exif.map(|(_, block, end)| &bytes[block..end]);
    let (mut in_iptc, mut in_windows) = (Vec::new(), Vec::new());
    if edit.keywords.is_some() {
        // Keywords may be anywhere in such a photo's XMP; where is not known
        // without reading all of it, so nothing is added that could contradict it.
        if layout.xmp_segments > 1 || extension_names(bytes, &layout.extension, &keywords::field_markers()) {
            return Err(refused(Refusal::XmpInParts));
        }
        if layout.photoshop.len() > 1 {
            return Err(refused(Refusal::IptcUnreadable));
        }
        if let Some(payload) = photoshop {
            in_iptc = iptc::keywords(payload)?.unwrap_or_default();
        }
        if let Some(block) = exif {
            in_windows = xp_keywords::keywords(block)?.unwrap_or_default();
        }
    }
    if edit.position.is_some() {
        let fields: Vec<String> = POSITION_FIELDS[..3].iter().map(|name| format!(":{name}")).collect();
        if layout.xmp_segments > 1 || extension_names(bytes, &layout.extension, &fields) {
            return Err(refused(Refusal::XmpInParts));
        }
    }
    let flat = flat_names(in_iptc.clone(), &in_windows);
    let existing = layout
        .xmp
        .map(|(start, end)| packet_text(&bytes[start + 4 + JPEG_XMP_HEADER.len()..end], edit, false))
        .transpose()?;
    let (packet, set, keywords_changed) = edit_packet(existing.as_deref(), edit, &flat, true, false)?;
    // What replaces what: where it starts and ends in the photo, an order
    // for two things at one place, and the new segment.
    let mut replacements: Vec<(usize, usize, u8, Vec<u8>)> = Vec::new();
    if let Some(packet) = packet {
        let packet = fit_jpeg_packet(packet)?;
        let (start, end) = layout.xmp.unwrap_or((layout.insert_at, layout.insert_at));
        replacements.push((start, end, 1, jpeg_segment(0xE1, JPEG_XMP_HEADER, packet.as_bytes())?));
    }
    let changed = set.as_ref().filter(|_| keywords_changed);
    if let (Some(set), Some(payload), Some(&(start, _, end))) = (changed, photoshop, layout.photoshop.first()) {
        // The names the block has keep their place, as in the XMP lists.
        if let Some(updated) = iptc::with_keywords(payload, &keywords::merged(&in_iptc, &set.names()))? {
            if updated != payload {
                replacements.push((start, end, 1, jpeg_segment(0xED, iptc::SEGMENT_HEADER, &updated)?));
            }
        }
    }
    // The EXIF data: Windows' keyword field, then the position.
    let mut block: Option<Vec<u8>> = None;
    if let (Some(set), Some(old)) = (changed, exif) {
        if let Some(updated) = xp_keywords::with_keywords(old, &keywords::merged(&in_windows, &set.names()))? {
            if updated != old {
                block = Some(updated);
            }
        }
    }
    if let Some(change) = edit.position {
        match (block.as_deref().or(exif), change) {
            (Some(current), _) => {
                let updated = exif_gps::with_position(current, change)?;
                if updated != current {
                    block = Some(updated);
                }
            }
            (None, gps::Change::Set(position)) => block = Some(exif_gps::new_block(position)),
            (None, gps::Change::Remove) => {}
        }
    }
    if let Some(block) = block {
        if 2 + xp_keywords::SEGMENT_HEADER.len() + block.len() > JPEG_SEGMENT_LIMIT {
            return Err(refused(if edit.position.is_some() { Refusal::ExifFull } else { Refusal::TooLarge }));
        }
        let (start, end) = match layout.exif {
            Some((start, _, end)) => (start, end),
            None => (layout.exif_insert_at, layout.exif_insert_at),
        };
        replacements.push((start, end, 0, jpeg_segment(0xE1, xp_keywords::SEGMENT_HEADER, &block)?));
    }
    if replacements.is_empty() {
        return Ok((bytes.to_vec(), set));
    }
    replacements.sort_by_key(|(start, _, order, _)| (*start, *order));
    let mut output = Vec::with_capacity(bytes.len() + 4096);
    let mut copied = 0;
    for (start, end, _, segment) in &replacements {
        output.extend_from_slice(&bytes[copied..*start]);
        output.extend_from_slice(segment);
        copied = *end;
    }
    output.extend_from_slice(&bytes[copied..]);
    Ok((output, set))
}

/// The XMP packet, the "Photoshop 3.0" resources and the EXIF block of a
/// JPEG, reading only its headers.
type JpegBlocks = (Option<Vec<u8>>, Option<Vec<u8>>, Option<Vec<u8>>);
fn read_jpeg_blocks(file: &mut BufReader<File>) -> io::Result<JpegBlocks> {
    let mut marker = [0u8; 2];
    file.read_exact(&mut marker)?;
    if marker != [0xFF, 0xD8] {
        return Err(invalid("Not a JPEG file"));
    }
    let (mut packet, mut photoshop, mut exif) = (None, None, None);
    for _ in 0..1024 {
        if file.read_exact(&mut marker).is_err() || marker[0] != 0xFF {
            break;
        }
        while marker[1] == 0xFF {
            file.read_exact(&mut marker[1..2])?;
        }
        if matches!(marker[1], 0xD9 | 0xDA) {
            break;
        }
        if marker[1] == 0x01 || (0xD0..=0xD7).contains(&marker[1]) {
            continue;
        }
        let mut size = [0u8; 2];
        file.read_exact(&mut size)?;
        let length = (u16::from_be_bytes(size) as usize).saturating_sub(2);
        if matches!(marker[1], 0xE1 | 0xED) {
            let mut payload = vec![0u8; length];
            file.read_exact(&mut payload)?;
            if marker[1] == 0xE1 && packet.is_none() && payload.starts_with(JPEG_XMP_HEADER) {
                packet = Some(payload[JPEG_XMP_HEADER.len()..].to_vec());
            } else if marker[1] == 0xE1 && exif.is_none() && payload.starts_with(xp_keywords::SEGMENT_HEADER) {
                exif = Some(payload[xp_keywords::SEGMENT_HEADER.len()..].to_vec());
            } else if marker[1] == 0xED && photoshop.is_none() && payload.starts_with(iptc::SEGMENT_HEADER) {
                photoshop = Some(payload[iptc::SEGMENT_HEADER.len()..].to_vec());
            }
        } else {
            file.seek(SeekFrom::Current(length as i64))?;
        }
    }
    Ok((packet, photoshop, exif))
}

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

fn png_text(data: &[u8]) -> Option<Vec<u8>> {
    let keyword_end = data.iter().position(|&b| b == 0)?;
    if &data[..keyword_end] != PNG_XMP_KEYWORD {
        return None;
    }
    let rest = &data[keyword_end + 1..];
    let (compressed, rest) = (*rest.first()? == 1, rest.get(2..)?);
    let language_end = rest.iter().position(|&b| b == 0)?;
    let rest = &rest[language_end + 1..];
    let translated_end = rest.iter().position(|&b| b == 0)?;
    let text = &rest[translated_end + 1..];
    if compressed {
        let mut output = Vec::new();
        flate2::read::ZlibDecoder::new(text)
            .take(MAX_PACKET as u64 + 1)
            .read_to_end(&mut output)
            .ok()?;
        (output.len() <= MAX_PACKET).then_some(output)
    } else {
        Some(text.to_vec())
    }
}

fn read_png_packet(file: &mut BufReader<File>) -> io::Result<Option<Vec<u8>>> {
    let mut signature = [0u8; 8];
    file.read_exact(&mut signature)?;
    if signature != PNG_SIGNATURE {
        return Err(invalid("Not a PNG file"));
    }
    for _ in 0..100_000 {
        let mut header = [0u8; 8];
        if file.read_exact(&mut header).is_err() {
            return Ok(None);
        }
        let length = u32::from_be_bytes(header[..4].try_into().unwrap()) as usize;
        let kind = &header[4..8];
        if kind == b"IEND" {
            return Ok(None);
        }
        if kind == b"iTXt" && length <= MAX_PACKET + 1024 {
            let mut data = vec![0u8; length];
            file.read_exact(&mut data)?;
            file.seek(SeekFrom::Current(4))?;
            if let Some(text) = png_text(&data) {
                return Ok(Some(text));
            }
        } else {
            file.seek(SeekFrom::Current(length as i64 + 4))?;
        }
    }
    Ok(None)
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in bytes {
        crc ^= byte as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

fn png_with_edit(bytes: &[u8], edit: &Edit) -> io::Result<(Vec<u8>, Option<KeywordSet>)> {
    if !bytes.starts_with(PNG_SIGNATURE) {
        return Err(invalid("Not a PNG file"));
    }
    let mut at = PNG_SIGNATURE.len();
    let mut existing: Option<(usize, usize, Vec<u8>)> = None;
    let mut after_header = None;
    while at + 12 <= bytes.len() {
        let length = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        let end = at + 12 + length;
        if end > bytes.len() {
            return Err(invalid("The PNG structure could not be read; it was left unchanged"));
        }
        let kind = &bytes[at + 4..at + 8];
        if kind == b"IHDR" {
            after_header = Some(end);
        }
        if kind == b"iTXt" && existing.is_none() {
            if let Some(text) = png_text(&bytes[at + 8..at + 8 + length]) {
                existing = Some((at, end, text));
            }
        }
        at = end;
        if kind == b"IEND" {
            break;
        }
    }
    let insert = after_header.ok_or_else(|| invalid("The PNG has no header chunk"))?;
    let previous = existing.as_ref().map(|(_, _, text)| packet_text(text, edit, true)).transpose()?;
    let (packet, set, _) = edit_packet(previous.as_deref(), edit, &[], true, true)?;
    let Some(packet) = packet else {
        return Ok((bytes.to_vec(), set));
    };
    let mut data = Vec::new();
    data.extend_from_slice(PNG_XMP_KEYWORD);
    data.extend_from_slice(&[0, 0, 0, 0, 0]);
    data.extend_from_slice(packet.as_bytes());
    let mut chunk = Vec::with_capacity(data.len() + 12);
    chunk.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let mut body = b"iTXt".to_vec();
    body.extend_from_slice(&data);
    chunk.extend_from_slice(&body);
    chunk.extend_from_slice(&crc32(&body).to_be_bytes());
    let (start, end) = existing.map(|(s, e, _)| (s, e)).unwrap_or((insert, insert));
    let mut output = Vec::with_capacity(bytes.len() + chunk.len());
    output.extend_from_slice(&bytes[..start]);
    output.extend_from_slice(&chunk);
    output.extend_from_slice(&bytes[end..]);
    Ok((output, set))
}

#[derive(Clone, Copy)]
struct Tiff {
    little: bool,
}
impl Tiff {
    fn u16(self, bytes: &[u8], at: usize) -> io::Result<u16> {
        let b: [u8; 2] = bytes
            .get(at..at + 2)
            .ok_or_else(|| invalid("Truncated TIFF"))?
            .try_into()
            .unwrap();
        Ok(if self.little { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) })
    }
    fn u32(self, bytes: &[u8], at: usize) -> io::Result<u32> {
        let b: [u8; 4] = bytes
            .get(at..at + 4)
            .ok_or_else(|| invalid("Truncated TIFF"))?
            .try_into()
            .unwrap();
        Ok(if self.little { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) })
    }
    fn put16(self, value: u16) -> [u8; 2] {
        if self.little { value.to_le_bytes() } else { value.to_be_bytes() }
    }
    fn put32(self, value: u32) -> [u8; 4] {
        if self.little { value.to_le_bytes() } else { value.to_be_bytes() }
    }
}
fn tiff_header(bytes: &[u8]) -> io::Result<Tiff> {
    match bytes.get(..4) {
        Some(b"II*\0") => Ok(Tiff { little: true }),
        Some(b"MM\0*") => Ok(Tiff { little: false }),
        Some(b"II+\0") | Some(b"MM\0+") => Err(invalid("BigTIFF files are not updated")),
        _ => Err(invalid("Not a TIFF file")),
    }
}

fn read_tiff_packet(file: &mut BufReader<File>) -> io::Result<Option<Vec<u8>>> {
    let mut header = [0u8; 8];
    file.read_exact(&mut header)?;
    let tiff = tiff_header(&header)?;
    let ifd = tiff.u32(&header, 4)? as u64;
    file.seek(SeekFrom::Start(ifd))?;
    let mut count = [0u8; 2];
    file.read_exact(&mut count)?;
    let count = tiff.u16(&count, 0)? as usize;
    let mut entries = vec![0u8; count * 12];
    file.read_exact(&mut entries)?;
    for entry in entries.chunks_exact(12) {
        if tiff.u16(entry, 0)? == 700 {
            let length = tiff.u32(entry, 4)? as usize;
            if length > MAX_PACKET {
                return Ok(None);
            }
            if length <= 4 {
                return Ok(Some(entry[8..8 + length].to_vec()));
            }
            file.seek(SeekFrom::Start(tiff.u32(entry, 8)? as u64))?;
            let mut packet = vec![0u8; length];
            file.read_exact(&mut packet)?;
            return Ok(Some(packet));
        }
    }
    Ok(None)
}

/// Append the new packet (and, when needed, a copy of IFD0 with an XMP entry)
/// and repoint to it; then the position, the same way. All existing offsets
/// stay valid because nothing moves.
fn tiff_with_edit(bytes: &[u8], edit: &Edit) -> io::Result<(Vec<u8>, Option<KeywordSet>)> {
    let tiff = tiff_header(bytes)?;
    let ifd = tiff.u32(bytes, 4)? as usize;
    let count = tiff.u16(bytes, ifd)? as usize;
    let entries_start = ifd + 2;
    let next_at = entries_start + count * 12;
    let next = tiff.u32(bytes, next_at)?;
    let mut xmp_entry = None;
    let mut existing = None;
    for index in 0..count {
        let at = entries_start + index * 12;
        let tag = tiff.u16(bytes, at)?;
        if tag == 700 {
            let length = tiff.u32(bytes, at + 4)? as usize;
            let offset = tiff.u32(bytes, at + 8)? as usize;
            if length > 4 && length <= MAX_PACKET {
                if let Some(packet) = bytes.get(offset..offset + length) {
                    existing = Some(packet_text(packet, edit, false)?);
                }
            }
            xmp_entry = Some(at);
        }
        // 33723 is an IPTC block, 34377 Photoshop's resources. Their
        // keywords are not rewritten in a TIFF, so a photo that has some
        // there keeps saying one thing: its keywords are not changed.
        if edit.keywords.is_some() && matches!(tag, 33723 | 34377) {
            let size = match tiff.u16(bytes, at + 2)? {
                4 => 4,
                _ => 1,
            };
            let length = tiff.u32(bytes, at + 4)? as usize * size;
            let offset = if length <= 4 { at + 8 } else { tiff.u32(bytes, at + 8)? as usize };
            let block = bytes.get(offset..offset + length).ok_or_else(|| invalid("Truncated TIFF"))?;
            let found = if tag == 33723 { iptc::block_keywords(block) } else { iptc::keywords(block) };
            if !matches!(found, Ok(None)) {
                return Err(refused(Refusal::TiffIptc));
            }
        }
        // Windows' own keyword field, which is not rewritten in a TIFF either.
        if edit.keywords.is_some() && tag == 0x9C9E && tiff.u32(bytes, at + 4)? > 2 {
            return Err(refused(Refusal::TiffIptc));
        }
    }
    let (packet, set, _) = edit_packet(existing.as_deref(), edit, &[], true, false)?;
    let mut output = bytes.to_vec();
    if let Some(packet) = packet {
        while output.len() % 4 != 0 {
            output.push(0);
        }
        let packet_offset = output.len();
        output.extend_from_slice(packet.as_bytes());
        if let Some(at) = xmp_entry {
            // TIFF type 1 (BYTE) or 7 (UNDEFINED) both hold the packet bytes.
            output[at + 4..at + 8].copy_from_slice(&tiff.put32(packet.len() as u32));
            output[at + 8..at + 12].copy_from_slice(&tiff.put32(packet_offset as u32));
        } else {
            while output.len() % 4 != 0 {
                output.push(0);
            }
            let new_ifd = output.len();
            let mut entries: Vec<[u8; 12]> = (0..count)
                .map(|i| bytes[entries_start + i * 12..entries_start + i * 12 + 12].try_into().unwrap())
                .collect();
            let mut entry = [0u8; 12];
            entry[0..2].copy_from_slice(&tiff.put16(700));
            entry[2..4].copy_from_slice(&tiff.put16(1));
            entry[4..8].copy_from_slice(&tiff.put32(packet.len() as u32));
            entry[8..12].copy_from_slice(&tiff.put32(packet_offset as u32));
            let position = entries
                .iter()
                .position(|e| tiff.u16(e, 0).unwrap_or(0) > 700)
                .unwrap_or(entries.len());
            entries.insert(position, entry);
            output.extend_from_slice(&tiff.put16(entries.len() as u16));
            for entry in &entries {
                output.extend_from_slice(entry);
            }
            output.extend_from_slice(&tiff.put32(next));
            output[4..8].copy_from_slice(&tiff.put32(new_ifd as u32));
        }
    }
    // The position lives in the file's own directories, as in a JPEG's EXIF data.
    if let Some(change) = edit.position {
        output = exif_gps::in_tiff_file(&output, change)?;
    }
    if output.len() > u32::MAX as usize {
        return Err(invalid("The TIFF file is too large to update"));
    }
    Ok((output, set))
}

// ---------------------------------------------------------------------------
// Atomic replacement

#[cfg(not(windows))]
use platform::save as replace_file_contents;

#[cfg(any(windows, test))]
static UNIQUE: AtomicU64 = AtomicU64::new(0);

/// Write beside the destination, then swap it in. An existing file keeps its
/// creation time, attributes, and permissions (Windows ReplaceFile).
#[cfg(windows)]
fn replace_file_contents(destination: &Path, bytes: &[u8], exists: bool) -> io::Result<()> {
    use std::io::Write;
    let temporary = destination.with_file_name(format!(
        ".{}.{}-{}.photo-viewer-tmp",
        destination.file_name().unwrap_or_default().to_string_lossy(),
        std::process::id(),
        UNIQUE.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        if exists {
            platform::replace_existing(destination, &temporary)
        } else {
            fs::rename(&temporary, destination)
        }
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}


/// Why a photo's keywords were not changed. The app says it in the user's
/// language; the text here is for tests and logs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The file format has no place for keywords.
    Format,
    /// A keyword name is empty or holds `/` or `|`.
    Name,
    /// The XMP is spread over several segments of the JPEG.
    XmpInParts,
    /// The XMP is not UTF-8 text, not well-formed, or lists a field twice.
    XmpUnreadable,
    /// The metadata would no longer fit where the format keeps it.
    TooLarge,
    /// The IPTC block is damaged or spread over several segments.
    IptcUnreadable,
    /// The IPTC block does not name its character set (or names one that is
    /// not written here) and its keywords are not plain ASCII.
    IptcCharacterSet,
    /// A TIFF that keeps keywords in an IPTC block or in Windows' field,
    /// neither of which is updated in a TIFF.
    TiffIptc,
    /// Windows' keyword field in the EXIF block cannot be read, or cannot
    /// hold a name (one with a semicolon).
    ExifKeywords,
    /// The photo's EXIF data cannot be followed to its GPS directory.
    ExifGps,
    /// The photo's EXIF data has no room for a position.
    ExifFull,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Format => "This file format cannot hold keywords",
            Self::Name => "A keyword name is empty or contains / or |",
            Self::XmpInParts => "The photo's XMP is spread over several segments; it was left unchanged",
            Self::XmpUnreadable => "The photo's XMP could not be understood; it was left unchanged",
            Self::TooLarge => "The photo's metadata would become too large for the file; it was left unchanged",
            Self::IptcUnreadable => "The photo's IPTC block could not be read; the file was left unchanged",
            Self::IptcCharacterSet => {
                "The photo's IPTC keywords use a character set that is not named in the file; it was left unchanged"
            }
            Self::TiffIptc => "This TIFF also keeps keywords in a second place; the file was left unchanged",
            Self::ExifKeywords => "The photo's Windows keyword field could not be changed; the file was left unchanged",
            Self::ExifGps => "The photo's EXIF data could not be followed to its position; the file was left unchanged",
            Self::ExifFull => "The photo's EXIF data has no room for a position; the file was left unchanged",
        })
    }
}

impl std::error::Error for Refusal {}

pub(crate) fn refused(reason: Refusal) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

/// The reason, if `error` is a refusal to change keywords.
pub fn refusal(error: &io::Error) -> Option<Refusal> {
    error.get_ref().and_then(|inner| inner.downcast_ref::<Refusal>()).copied()
}

pub(crate) fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[cfg(test)]
#[path = "position_tests.rs"]
mod position_tests;

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn temporary(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "photo-desk-xmp-{}-{}",
            std::process::id(),
            UNIQUE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    pub(super) fn encoded(format: image::ImageFormat) -> Vec<u8> {
        let mut image = image::RgbImage::new(16, 8);
        for (x, y, pixel) in image.enumerate_pixels_mut() {
            *pixel = image::Rgb([x as u8 * 12, y as u8 * 30, 90]);
        }
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(image)
            .write_to(&mut bytes, format)
            .unwrap();
        bytes.into_inner()
    }

    #[test]
    fn new_packets_follow_lightroom_fields() {
        let packet = apply_review(None, 4, "pick", true).unwrap();
        validate(&packet).unwrap();
        assert!(packet.contains("xmp:Rating=\"4\""));
        assert!(packet.contains("xmpDM:pick=\"1\""));
        assert!(packet.contains("xmpDM:good=\"true\""));
        assert_eq!(
            review_from_packet(&packet),
            FileReview { rating: Some(4), flag: Some("pick") }
        );
        let rejected = apply_review(None, 2, "reject", false).unwrap();
        assert_eq!(
            review_from_packet(&rejected),
            FileReview { rating: Some(2), flag: Some("reject") }
        );
    }

    #[test]
    fn existing_lightroom_sidecar_keeps_develop_settings() {
        let sidecar = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/" x:xmptk="Adobe XMP Core 7.0">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about=""
    xmlns:xmp="http://ns.adobe.com/xap/1.0/"
    xmlns:crs="http://ns.adobe.com/camera-raw-settings/1.0/"
   xmp:Rating="2"
   crs:Exposure2012="+0.35"
   crs:Contrast2012="+12">
   <crs:ToneCurvePV2012><rdf:Seq><rdf:li>0, 0</rdf:li></rdf:Seq></crs:ToneCurvePV2012>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>
"#;
        let updated = apply_review(Some(sidecar), 5, "reject", false).unwrap();
        assert!(updated.contains("xmp:Rating=\"5\""));
        assert!(updated.contains("crs:Exposure2012=\"+0.35\""));
        assert!(updated.contains("<rdf:li>0, 0</rdf:li>"));
        assert!(updated.contains("xmpDM:pick=\"-1\""));
        assert_eq!(updated.matches("xmp:Rating").count(), 1);
        assert_eq!(
            review_from_packet(&updated),
            FileReview { rating: Some(5), flag: Some("reject") }
        );
        // Clearing the flag edits the same properties rather than adding more.
        let cleared = apply_review(Some(&updated), 0, "none", false).unwrap();
        assert_eq!(cleared.matches("xmpDM:pick").count(), 1);
        assert!(!cleared.contains("xmpDM:good"));
        assert_eq!(
            review_from_packet(&cleared),
            FileReview { rating: Some(0), flag: Some("none") }
        );
    }

    #[test]
    fn element_form_old_prefixes_and_bridge_rejects_are_read() {
        let xml = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about="" xmlns:xap="http://ns.adobe.com/xap/1.0/"><xap:Rating>-1</xap:Rating></rdf:Description></rdf:RDF></x:xmpmeta>"#;
        assert_eq!(review_from_packet(xml), FileReview { rating: None, flag: Some("reject") });
        let updated = apply_review(Some(xml), 3, "none", false).unwrap();
        assert!(updated.contains("<xap:Rating>3</xap:Rating>"));
        assert_eq!(review_from_packet(&updated).rating, Some(3));
    }

    #[test]
    fn jpeg_review_round_trips_and_keeps_image_data() {
        let path = temporary("photo.jpg");
        let original = encoded(image::ImageFormat::Jpeg);
        fs::write(&path, &original).unwrap();
        assert_eq!(read_review(&path).unwrap(), FileReview::default());
        assert_eq!(write_review(&path, 3, "pick").unwrap(), Storage::Embedded);
        let first = fs::read(&path).unwrap();
        assert_eq!(read_review(&path).unwrap(), FileReview { rating: Some(3), flag: Some("pick") });
        write_review(&path, 1, "reject").unwrap();
        let second = fs::read(&path).unwrap();
        assert_eq!(read_review(&path).unwrap(), FileReview { rating: Some(1), flag: Some("reject") });
        // One XMP segment is replaced in place; scan data is untouched.
        assert!(second.len().abs_diff(first.len()) < 8);
        assert_eq!(second.windows(JPEG_XMP_HEADER.len()).filter(|w| *w == JPEG_XMP_HEADER).count(), 1);
        let scan = |b: &[u8]| b[b.windows(2).position(|w| w == [0xFF, 0xDA]).unwrap()..].to_vec();
        assert_eq!(scan(&second), scan(&original));
        assert!(image::load_from_memory(&second).is_ok());
    }

    #[test]
    fn png_review_round_trips_with_valid_crc() {
        let path = temporary("photo.png");
        let original = encoded(image::ImageFormat::Png);
        fs::write(&path, &original).unwrap();
        write_review(&path, 5, "none").unwrap();
        write_review(&path, 4, "pick").unwrap();
        let bytes = fs::read(&path).unwrap();
        assert_eq!(read_review(&path).unwrap(), FileReview { rating: Some(4), flag: Some("pick") });
        let decoded = image::load_from_memory(&bytes).unwrap().to_rgb8();
        assert_eq!(decoded, image::load_from_memory(&original).unwrap().to_rgb8());
        assert_eq!(bytes.windows(4).filter(|w| *w == b"iTXt").count(), 1);
    }

    #[test]
    fn tiff_review_adds_an_ifd_entry_then_updates_it() {
        let path = temporary("photo.tif");
        let original = encoded(image::ImageFormat::Tiff);
        fs::write(&path, &original).unwrap();
        write_review(&path, 2, "none").unwrap();
        assert_eq!(read_review(&path).unwrap().rating, Some(2));
        write_review(&path, 5, "pick").unwrap();
        let bytes = fs::read(&path).unwrap();
        assert_eq!(read_review(&path).unwrap(), FileReview { rating: Some(5), flag: Some("pick") });
        assert_eq!(
            image::load_from_memory(&bytes).unwrap().to_rgb8(),
            image::load_from_memory(&original).unwrap().to_rgb8()
        );
        let exif = exif::Reader::new().read_raw(bytes).unwrap();
        assert!(exif.fields().any(|f| f.tag.number() == 700));
    }

    #[test]
    fn raw_files_use_a_sidecar_and_never_change() {
        let path = temporary("DSC_0001.NEF");
        fs::write(&path, b"not really raw data").unwrap();
        assert_eq!(write_review(&path, 3, "reject").unwrap(), Storage::Sidecar);
        assert_eq!(fs::read(&path).unwrap(), b"not really raw data");
        let sidecar = fs::read_to_string(sidecar_path(&path)).unwrap();
        assert!(sidecar.starts_with("<x:xmpmeta"));
        assert_eq!(read_review(&path).unwrap(), FileReview { rating: Some(3), flag: Some("reject") });
        assert_eq!(storage(Path::new("a.bmp")), Storage::LibraryOnly);
        assert_eq!(write_review(Path::new("missing.bmp"), 3, "none").unwrap(), Storage::LibraryOnly);
    }

    /// A sidecar another program wrote as `.XMP` is the photo's own: it is
    /// read and changed, and no second one appears beside it.
    #[test]
    fn a_sidecar_in_capitals_is_the_photos_own() {
        let photo = temporary("DSC_0002.NEF");
        fs::write(&photo, b"not really raw data").unwrap();
        write_review(&photo, 3, "none").unwrap();
        fs::rename(photo.with_extension("xmp"), photo.with_extension("XMP")).unwrap();
        assert_eq!(read_review(&photo).unwrap().rating, Some(3));
        write_review(&photo, 5, "none").unwrap();
        assert_eq!(read_review(&photo).unwrap().rating, Some(5));
        let beside = fs::read_dir(photo.parent().unwrap()).unwrap().filter_map(|entry| entry.ok()?.file_name().into_string().ok());
        let stem = photo.file_stem().unwrap().to_str().unwrap();
        let sidecars: Vec<String> = beside.filter(|name| name.starts_with(stem) && name.to_lowercase().ends_with(".xmp")).collect();
        assert_eq!(sidecars.len(), 1, "{sidecars:?}");
        fs::remove_file(photo.with_file_name(&sidecars[0])).unwrap();
        fs::remove_file(photo).unwrap();
    }

    #[test]
    fn malformed_containers_are_left_unchanged() {
        let path = temporary("broken.jpg");
        fs::write(&path, [0xFF, 0xD8, 0xFF, 0xE1, 0xFF]).unwrap();
        assert!(write_review(&path, 3, "none").is_err());
        assert_eq!(fs::read(&path).unwrap(), [0xFF, 0xD8, 0xFF, 0xE1, 0xFF]);
    }

    // -----------------------------------------------------------------------
    // Keywords

    use crate::keywords::tests::{add, digikam, path as keyword, remove, set, BIRDS, BIRD_TAGS};
    use crate::keywords::{Change, Step};

    pub(super) fn keyword_edit(change: Change) -> Edit {
        Edit { keywords: Some(change), ..Edit::default() }
    }

    /// The segments of a JPEG before its image data, and the image data.
    pub(super) fn segments(bytes: &[u8]) -> (Vec<(u8, Vec<u8>)>, Vec<u8>) {
        let mut found = Vec::new();
        let mut at = 2;
        loop {
            assert_eq!(bytes[at], 0xFF);
            let marker = bytes[at + 1];
            if marker == 0xDA {
                return (found, bytes[at..].to_vec());
            }
            let length = u16::from_be_bytes([bytes[at + 2], bytes[at + 3]]) as usize;
            found.push((marker, bytes[at + 4..at + 2 + length].to_vec()));
            at += 2 + length;
        }
    }
    pub(super) fn is_xmp(segment: &(u8, Vec<u8>)) -> bool {
        segment.0 == 0xE1 && segment.1.starts_with(JPEG_XMP_HEADER)
    }
    fn is_photoshop(segment: &(u8, Vec<u8>)) -> bool {
        segment.0 == 0xED && segment.1.starts_with(iptc::SEGMENT_HEADER)
    }
    pub(super) fn is_exif(segment: &(u8, Vec<u8>)) -> bool {
        segment.0 == 0xE1 && segment.1.starts_with(xp_keywords::SEGMENT_HEADER)
    }
    /// The EXIF block of a JPEG.
    pub(super) fn exif_of(bytes: &[u8]) -> Vec<u8> {
        let (segments, _) = segments(bytes);
        segments.iter().find(|s| is_exif(s)).unwrap().1[xp_keywords::SEGMENT_HEADER.len()..].to_vec()
    }
    fn exif_segment(keywords: &[&str]) -> Vec<u8> {
        jpeg_segment(0xE1, xp_keywords::SEGMENT_HEADER, &xp_keywords::tests::block(true, keywords, false)).unwrap()
    }
    pub(super) fn packet_of(bytes: &[u8]) -> String {
        let (segments, _) = segments(bytes);
        let xmp = segments.iter().find(|s| is_xmp(s)).unwrap();
        String::from_utf8(xmp.1[JPEG_XMP_HEADER.len()..].to_vec()).unwrap()
    }

    /// A JPEG with `extra` segments placed after its first one.
    pub(super) fn jpeg_with(extra: &[Vec<u8>]) -> Vec<u8> {
        let plain = encoded(image::ImageFormat::Jpeg);
        let first_end = 4 + u16::from_be_bytes([plain[4], plain[5]]) as usize;
        let mut bytes = plain[..first_end].to_vec();
        for segment in extra {
            bytes.extend_from_slice(segment);
        }
        bytes.extend_from_slice(&plain[first_end..]);
        bytes
    }
    pub(super) fn xmp_segment(packet: &str) -> Vec<u8> {
        jpeg_segment(0xE1, JPEG_XMP_HEADER, packet.as_bytes()).unwrap()
    }
    pub(super) fn photoshop_segment(keywords: &[&str]) -> Vec<u8> {
        jpeg_segment(0xED, iptc::SEGMENT_HEADER, &iptc::tests::segment(true, keywords).0).unwrap()
    }
    pub(super) fn other_segment() -> Vec<u8> {
        jpeg_segment(0xE2, b"ICC_PROFILE\0", &[1, 2, 3, 4, 5]).unwrap()
    }
    pub(super) const BARE_PACKET: &str = "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description rdf:about=\"\" xmlns:xmpNote=\"http://ns.adobe.com/xmp/note/\" xmpNote:HasExtendedXMP=\"0123456789ABCDEF0123456789ABCDEF\"/></rdf:RDF></x:xmpmeta>";
    const BIRD_NAMES: [&str; 3] = ["Leuchtturm", "Bauwerk", "Scheune"];

    #[test]
    fn later_edits_of_a_photo_merge_into_one() {
        let mut edit = Edit { review: Some((2, "none".into())), ..Edit::default() };
        edit.merge(keyword_edit(add(&["Bauwerk"])));
        edit.merge(Edit { review: Some((4, "pick".into())), keywords: Some(remove(&["Wald"])), position: None });
        edit.merge(Edit::default());
        assert_eq!(edit.review, Some((4, "pick".into())));
        assert_eq!(
            edit.keywords,
            Some(Change(vec![Step::Add(keyword("Bauwerk")), Step::Remove(keyword("Wald"))]))
        );
    }

    #[test]
    fn jpeg_keywords_change_in_the_xmp_and_the_iptc_block_and_nowhere_else() {
        for xmp_first in [true, false] {
            let file = temporary("tagged.jpg");
            let xmp = xmp_segment(&digikam(&BIRD_TAGS, BIRDS));
            let original = jpeg_with(&if xmp_first {
                [xmp, other_segment(), photoshop_segment(&BIRD_NAMES)]
            } else {
                [photoshop_segment(&BIRD_NAMES), other_segment(), xmp]
            });
            fs::write(&file, &original).unwrap();
            assert_eq!(read_keywords(&file).unwrap(), set(&BIRD_TAGS));

            // A change that changes nothing leaves the file as it is.
            let written = write_metadata(&file, &keyword_edit(add(&["Bauwerk/Scheune"]))).unwrap();
            assert_eq!(written.keywords, Some(set(&BIRD_TAGS)));
            assert_eq!(fs::read(&file).unwrap(), original);

            let change = Change(vec![Step::Add(keyword("Bauwerk/Mühle")), Step::Remove(keyword("Bauwerk/Scheune"))]);
            let written = write_metadata(&file, &keyword_edit(change)).unwrap();
            let tags = ["Bauwerk/Leuchtturm", "Bauwerk", "Bauwerk/Mühle"];
            assert_eq!(written, Written { storage: Storage::Embedded, keywords: Some(set(&tags)) });
            assert_eq!(read_keywords(&file).unwrap(), set(&tags));
            let updated = fs::read(&file).unwrap();
            let (before, scan_before) = segments(&original);
            let (after, scan_after) = segments(&updated);
            assert_eq!(scan_after, scan_before);
            assert_eq!(after.len(), before.len());
            for (old, new) in before.iter().zip(&after) {
                if is_xmp(old) {
                    // The packet digiKam would have left with these keywords.
                    let categories = BIRDS
                        .replace("&lt;Category Assigned=&quot;1&quot;&gt;Scheune&lt;/Category&gt;", "")
                        .replace(
                            "Leuchtturm&lt;/Category&gt;",
                            "Leuchtturm&lt;/Category&gt;&lt;Category Assigned=&quot;1&quot;&gt;Mühle&lt;/Category&gt;",
                        );
                    assert_eq!(packet_of(&updated), digikam(&tags, &categories));
                } else if is_photoshop(old) {
                    let expected = iptc::tests::segment(true, &["Leuchtturm", "Bauwerk", "Mühle"]).0;
                    assert_eq!(new.1[iptc::SEGMENT_HEADER.len()..], expected);
                } else {
                    assert_eq!(new, old);
                }
            }
            assert!(image::load_from_memory(&updated).is_ok());

            // A rating and a keyword change travel in one rewrite.
            let both = Edit { review: Some((4, "pick".into())), keywords: Some(remove(&["Bauwerk"])), position: None };
            assert_eq!(write_metadata(&file, &both).unwrap().keywords, Some(KeywordSet::default()));
            assert_eq!(read_review(&file).unwrap(), FileReview { rating: Some(4), flag: Some("pick") });
            assert!(read_keywords(&file).unwrap().is_empty());
            let (after, scan_after) = segments(&fs::read(&file).unwrap());
            assert_eq!(scan_after, scan_before);
            let block = after.iter().find(|s| is_photoshop(s)).unwrap();
            assert_eq!(block.1[iptc::SEGMENT_HEADER.len()..], iptc::tests::segment(true, &[]).0);
        }
    }

    #[test]
    fn a_keyword_only_in_the_iptc_block_is_kept_and_joins_the_xmp() {
        let file = temporary("iptc-only.jpg");
        fs::write(&file, jpeg_with(&[photoshop_segment(&["Wald", "Herbst"])])).unwrap();
        assert_eq!(read_keywords(&file).unwrap(), set(&["Wald", "Herbst"]));
        write_metadata(&file, &keyword_edit(add(&["Bauwerk/Turm"]))).unwrap();
        let tags = ["Wald", "Herbst", "Bauwerk", "Bauwerk/Turm"];
        assert_eq!(read_keywords(&file).unwrap(), set(&tags));
        let updated = fs::read(&file).unwrap();
        assert_eq!(keywords::read(&packet_of(&updated), &[]), set(&tags), "all four are in the XMP");
        let (after, _) = segments(&updated);
        let block = after.iter().find(|s| is_photoshop(s)).unwrap();
        let names = iptc::keywords(&block.1[iptc::SEGMENT_HEADER.len()..]).unwrap().unwrap();
        assert_eq!(names, ["Wald", "Herbst", "Bauwerk", "Turm"]);
    }

    #[test]
    fn a_photo_without_metadata_gets_one_xmp_segment_and_no_iptc_block() {
        let file = temporary("plain.jpg");
        let original = encoded(image::ImageFormat::Jpeg);
        fs::write(&file, &original).unwrap();
        assert!(read_keywords(&file).unwrap().is_empty());
        write_metadata(&file, &keyword_edit(add(&["Bauwerk/Turm", "Wald"]))).unwrap();
        let tags = ["Bauwerk", "Bauwerk/Turm", "Wald"];
        assert_eq!(read_keywords(&file).unwrap(), set(&tags));
        let updated = fs::read(&file).unwrap();
        let (after, scan) = segments(&updated);
        assert_eq!(scan, segments(&original).1);
        assert_eq!(after.iter().filter(|s| is_xmp(s)).count(), 1);
        assert!(!after.iter().any(is_photoshop));
        let packet = packet_of(&updated);
        for field in ["<dc:subject>", "<digiKam:TagsList>", "<lr:hierarchicalSubject>"] {
            assert_eq!(packet.matches(field).count(), 1, "{field}");
        }
        assert!(!packet.contains("xmp:Rating"), "no rating was asked for");
        // A rating afterwards leaves the keywords, and the other way round.
        write_review(&file, 3, "none").unwrap();
        assert_eq!(read_keywords(&file).unwrap(), set(&tags));
        write_metadata(&file, &keyword_edit(remove(&["Bauwerk", "Wald"]))).unwrap();
        assert!(read_keywords(&file).unwrap().is_empty());
        assert_eq!(read_review(&file).unwrap().rating, Some(3));
    }

    #[test]
    fn photos_whose_keywords_cannot_be_trusted_are_refused_and_left_alone() {
        let packet = digikam(&BIRD_TAGS, BIRDS);
        let mut not_text = packet.clone().into_bytes();
        let at = packet.find("Scheune").unwrap();
        not_text[at] = 0xFF;
        let mut latin = iptc::tests::segment(false, &["Bauwerk"]).0;
        let at = latin.windows(7).position(|w| w == b"Bauwerk").unwrap();
        latin[at + 1] = 0xF6;
        for (case, segments) in [
            ("two XMP segments", vec![xmp_segment(&packet), xmp_segment(&packet)]),
            (
                "a damaged XMP extension",
                vec![xmp_segment(&packet), jpeg_segment(0xE1, JPEG_XMP_EXTENSION, b"0123456789").unwrap()],
            ),
            ("an XMP extension that names a keyword field", vec![xmp_segment(&packet), extension_segment(b"<digiKam:TagsList>")]),
            ("two IPTC segments", vec![photoshop_segment(&BIRD_NAMES), photoshop_segment(&BIRD_NAMES)]),
            ("XMP that is not text", vec![jpeg_segment(0xE1, JPEG_XMP_HEADER, &not_text).unwrap()]),
            (
                "IPTC text in an unnamed character set",
                vec![xmp_segment(&packet), jpeg_segment(0xED, iptc::SEGMENT_HEADER, &latin).unwrap()],
            ),
            ("a damaged IPTC block", vec![jpeg_segment(0xED, iptc::SEGMENT_HEADER, b"8BIM\x04\x04").unwrap()]),
        ] {
            let file = temporary("refused.jpg");
            let original = jpeg_with(&segments);
            fs::write(&file, &original).unwrap();
            assert!(write_metadata(&file, &keyword_edit(add(&["Wald"]))).is_err(), "{case}");
            assert_eq!(fs::read(&file).unwrap(), original, "{case}");
            // Ratings do not depend on any of this, as before.
            write_review(&file, 2, "none").unwrap();
            assert_eq!(read_review(&file).unwrap().rating, Some(2), "{case}");
        }
        assert!(write_metadata(Path::new("missing.bmp"), &keyword_edit(add(&["Wald"]))).is_err());
        assert!(read_keywords(Path::new("missing.bmp")).unwrap().is_empty());
    }

    /// Photos tagged in Windows Explorer carry the names in an EXIF field of
    /// Windows' own, with or without XMP beside it.
    #[test]
    fn a_photo_tagged_by_windows_keeps_its_own_field_in_step() {
        let names = |bytes: &[u8]| xp_keywords::keywords(&exif_of(bytes)).unwrap().unwrap();
        let file = temporary("windows.jpg");
        let original = jpeg_with(&[exif_segment(&["Ausflug"]), other_segment()]);
        fs::write(&file, &original).unwrap();
        // The name counts as the photo's keyword although no XMP has it.
        assert_eq!(read_keywords(&file).unwrap(), set(&["Ausflug"]));

        // A rating leaves the field alone, byte for byte.
        write_review(&file, 4, "none").unwrap();
        assert_eq!(exif_of(&fs::read(&file).unwrap()), exif_of(&original));
        assert_eq!(read_keywords(&file).unwrap(), set(&["Ausflug"]));

        // A new keyword goes into the XMP and into Windows' field.
        let written = write_metadata(&file, &keyword_edit(add(&["Ort/Hafen"]))).unwrap();
        assert_eq!(written.keywords.unwrap(), set(&["Ausflug", "Ort", "Ort/Hafen"]));
        let tagged = fs::read(&file).unwrap();
        assert_eq!(names(&tagged), ["Ausflug", "Ort", "Hafen"]);
        assert_eq!(read_keywords(&file).unwrap(), set(&["Ausflug", "Ort", "Ort/Hafen"]));
        assert!(xp_keywords::tests::rest_is_untouched(&exif_of(&original), &exif_of(&tagged)));
        assert_eq!(xp_keywords::tests::maker(&exif_of(&tagged)), b"Kamera AG\0");
        assert_eq!(read_review(&file).unwrap().rating, Some(4));

        // Taking the old name away takes it out of Windows' field too, so
        // that no program finds it again.
        write_metadata(&file, &keyword_edit(remove(&["Ausflug"]))).unwrap();
        assert_eq!(names(&fs::read(&file).unwrap()), ["Ort", "Hafen"]);
        write_metadata(&file, &keyword_edit(remove(&["Ort"]))).unwrap();
        let emptied = fs::read(&file).unwrap();
        assert!(names(&emptied).is_empty());
        assert!(read_keywords(&file).unwrap().is_empty());
        let (before, scan_before) = segments(&original);
        let (after, scan_after) = segments(&emptied);
        assert_eq!(scan_after, scan_before);
        assert!(before.iter().zip(after.iter().filter(|s| !is_xmp(s))).all(|(old, new)| is_exif(old) || old == new));
        assert!(image::open(&file).is_ok());

        // A name the field cannot hold: the photo is left as it is.
        let error = write_metadata(&file, &keyword_edit(add(&["Tor; Turm"]))).unwrap_err();
        assert_eq!(refusal(&error), Some(Refusal::ExifKeywords));
        assert_eq!(fs::read(&file).unwrap(), emptied);
    }

    /// One part of an XMP extension, as phones write it for large data.
    pub(super) fn extension_segment(data: &[u8]) -> Vec<u8> {
        let mut payload = b"0123456789ABCDEF0123456789ABCDEF".to_vec();
        payload.extend_from_slice(&(data.len() as u32).to_be_bytes());
        payload.extend_from_slice(&0u32.to_be_bytes());
        payload.extend_from_slice(data);
        jpeg_segment(0xE1, JPEG_XMP_EXTENSION, &payload).unwrap()
    }

    #[test]
    fn a_phone_photo_with_an_xmp_extension_takes_keywords_in_its_packet() {
        let file = temporary("phone.jpg");
        let extension = extension_segment(b"<x:xmpmeta><GDepth:Data>AAAA</GDepth:Data></x:xmpmeta>");
        let original = jpeg_with(&[xmp_segment(BARE_PACKET), extension.clone()]);
        fs::write(&file, &original).unwrap();
        write_metadata(&file, &keyword_edit(add(&["Ort/Hafen"]))).unwrap();
        assert_eq!(read_keywords(&file).unwrap(), set(&["Ort", "Ort/Hafen"]));
        let (before, scan_before) = segments(&original);
        let (after, scan_after) = segments(&fs::read(&file).unwrap());
        assert_eq!(scan_after, scan_before);
        assert_eq!(after.len(), before.len());
        assert!(before.iter().zip(&after).all(|(old, new)| is_xmp(old) || old == new), "the extension is untouched");
    }

    #[test]
    fn a_full_jpeg_packet_gives_up_padding_before_the_write_is_refused() {
        let room = JPEG_SEGMENT_LIMIT - 2 - JPEG_XMP_HEADER.len();
        let filled = |packet: String, length: usize| {
            let filler = "x".repeat(length - packet.len() - " crs:Filler=\"\"".len());
            packet.replace("crs:HasCrop=\"False\"", &format!("crs:HasCrop=\"False\" crs:Filler=\"{filler}\""))
        };
        // Fifty bytes short of the limit, with the usual padding.
        let file = temporary("full.jpg");
        let packet = filled(digikam(&BIRD_TAGS, BIRDS), room - 50);
        assert_eq!(packet.len(), room - 50);
        fs::write(&file, jpeg_with(&[xmp_segment(&packet)])).unwrap();
        write_metadata(&file, &keyword_edit(add(&["Bauwerk/Mühle"]))).unwrap();
        let updated = packet_of(&fs::read(&file).unwrap());
        assert_eq!(updated.len(), room);
        assert!(updated.ends_with("  <?xpacket end=\"w\"?>"), "the rest of the padding stays");
        validate(&updated).unwrap();
        assert_eq!(read_keywords(&file).unwrap().paths().len(), 4);
        assert!(updated.matches(' ').count() < packet.matches(' ').count());
        // The same without padding to give up.
        let file = temporary("full-no-padding.jpg");
        let packet = filled(digikam(&BIRD_TAGS, BIRDS).replace(&" ".repeat(2049), " "), room - 50);
        let original = jpeg_with(&[xmp_segment(&packet)]);
        fs::write(&file, &original).unwrap();
        let error = write_metadata(&file, &keyword_edit(add(&["Bauwerk/Mühle"]))).unwrap_err();
        assert_eq!(refusal(&error), Some(Refusal::TooLarge));
        assert_eq!(fs::read(&file).unwrap(), original);
    }

    #[test]
    fn png_tiff_and_sidecar_hold_keywords_beside_ratings() {
        for (name, format) in [
            ("photo.png", Some(image::ImageFormat::Png)),
            ("photo.tif", Some(image::ImageFormat::Tiff)),
            ("DSC_0002.NEF", None),
        ] {
            let file = temporary(name);
            let original = format.map_or_else(|| b"not really raw data".to_vec(), encoded);
            fs::write(&file, &original).unwrap();
            assert!(read_keywords(&file).unwrap().is_empty(), "{name}");
            let written = write_metadata(&file, &keyword_edit(add(&["Bauwerk/Turm"]))).unwrap();
            let tags = ["Bauwerk", "Bauwerk/Turm"];
            assert_eq!(written.keywords, Some(set(&tags)), "{name}");
            assert_eq!(read_keywords(&file).unwrap(), set(&tags), "{name}");
            write_review(&file, 2, "pick").unwrap();
            let both = Edit { review: Some((5, "none".into())), keywords: Some(add(&["Wald"])), position: None };
            write_metadata(&file, &both).unwrap();
            assert_eq!(read_keywords(&file).unwrap(), set(&["Bauwerk", "Bauwerk/Turm", "Wald"]), "{name}");
            assert_eq!(read_review(&file).unwrap(), FileReview { rating: Some(5), flag: Some("none") }, "{name}");
            let bytes = fs::read(&file).unwrap();
            match format {
                Some(_) => assert_eq!(
                    image::load_from_memory(&bytes).unwrap().to_rgb8(),
                    image::load_from_memory(&original).unwrap().to_rgb8(),
                    "{name}"
                ),
                None => assert_eq!(bytes, original, "the raw file itself never changes"),
            }
            write_metadata(&file, &keyword_edit(remove(&["Bauwerk", "Wald"]))).unwrap();
            assert!(read_keywords(&file).unwrap().is_empty(), "{name}");
        }
    }

    #[test]
    fn a_tiff_that_keeps_keywords_in_an_iptc_block_is_refused() {
        // The smallest TIFF with an IPTC block (tag 33723) holding a keyword.
        let block = [&[0x1C, 2, 25, 0, 4][..], b"Wald"].concat();
        let mut bytes = b"II*\0".to_vec();
        bytes.extend_from_slice(&8u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&33723u16.to_le_bytes());
        bytes.extend_from_slice(&7u16.to_le_bytes());
        bytes.extend_from_slice(&(block.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&26u32.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&block);
        let file = temporary("iptc.tif");
        fs::write(&file, &bytes).unwrap();
        assert!(write_metadata(&file, &keyword_edit(add(&["Bauwerk"]))).is_err());
        assert_eq!(fs::read(&file).unwrap(), bytes);
        // Without keywords in that block the XMP is all there is to update.
        let position = bytes.windows(3).position(|w| w == [0x1C, 2, 25]).unwrap();
        bytes[position + 2] = 5;
        fs::write(&file, &bytes).unwrap();
        write_metadata(&file, &keyword_edit(add(&["Bauwerk"]))).unwrap();
        assert_eq!(read_keywords(&file).unwrap(), set(&["Bauwerk"]));
    }

    #[test]
    fn a_change_that_changes_nothing_writes_nothing() {
        let absent = remove(&["Nicht/Da"]);
        for (name, bytes) in [
            ("plain.jpg", encoded(image::ImageFormat::Jpeg)),
            ("plain.png", encoded(image::ImageFormat::Png)),
            ("plain.tif", encoded(image::ImageFormat::Tiff)),
            ("DSC_0003.NEF", b"not really raw data".to_vec()),
            ("iptc-only.jpg", jpeg_with(&[photoshop_segment(&["Wald", "Herbst"])])),
            // The IPTC block and the XMP disagree; that alone is no reason to write.
            ("disagreeing.jpg", jpeg_with(&[photoshop_segment(&["Wald"]), xmp_segment(&digikam(&BIRD_TAGS, BIRDS))])),
        ] {
            let file = temporary(name);
            fs::write(&file, &bytes).unwrap();
            let had = read_keywords(&file).unwrap();
            let again = Change(had.paths().iter().cloned().map(Step::Add).collect());
            for change in [absent.clone(), again, Change::default()] {
                let written = write_metadata(&file, &keyword_edit(change)).unwrap();
                assert_eq!(written.keywords.as_ref(), Some(&had), "{name}");
                assert_eq!(fs::read(&file).unwrap(), bytes, "{name}");
                assert!(!sidecar_path(&file).exists(), "{name}");
            }
        }
    }

    /// How the checks on one real photo ended.
    enum Outcome {
        Tagged,
        Untagged,
        Refused(Refusal),
    }

    fn keywords_in(bytes: &[u8]) -> KeywordSet {
        let (segments, _) = segments(bytes);
        let packet = segments
            .iter()
            .find(|s| is_xmp(s))
            .map(|s| String::from_utf8_lossy(&s.1[JPEG_XMP_HEADER.len()..]).into_owned())
            .unwrap_or_default();
        let flat = segments
            .iter()
            .find(|s| is_photoshop(s))
            .and_then(|s| iptc::keywords(&s.1[iptc::SEGMENT_HEADER.len()..]).ok().flatten())
            .unwrap_or_default();
        keywords::read(&packet, &flat_names(flat, &windows_names(&segments).unwrap_or_default()))
    }

    /// Whether every further picture that a JPEG's multi-picture index names
    /// (a camera's large preview, an HDR gain map) starts where the index
    /// says. `None` for a photo without such an index. The places are counted
    /// from the index itself, so a block that grows behind it would push the
    /// pictures away from them.
    pub(super) fn picture_index_is_right(bytes: &[u8]) -> Option<bool> {
        let mut at = 2;
        loop {
            let marker = *bytes.get(at + 1)?;
            if bytes[at] != 0xFF || matches!(marker, 0xD9 | 0xDA) {
                return None;
            }
            let length = u16::from_be_bytes([*bytes.get(at + 2)?, *bytes.get(at + 3)?]) as usize;
            let payload = bytes.get(at + 4..at + 2 + length)?;
            if marker == 0xE2 && payload.starts_with(b"MPF\0") {
                let (base, block) = (at + 8, &payload[4..]);
                let little = block.starts_with(b"II");
                let u16_at = |i: usize| {
                    let b: [u8; 2] = block.get(i..i + 2)?.try_into().ok()?;
                    Some(if little { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) } as usize)
                };
                let u32_at = |i: usize| {
                    let b: [u8; 4] = block.get(i..i + 4)?.try_into().ok()?;
                    Some(if little { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) } as usize)
                };
                let directory = u32_at(4)?;
                for index in 0..u16_at(directory)? {
                    let entry = directory + 2 + index * 12;
                    if u16_at(entry)? == 0xB002 {
                        let (size, list) = (u32_at(entry + 4)?, u32_at(entry + 8)?);
                        return Some((0..size / 16).all(|picture| match u32_at(list + picture * 16 + 8) {
                            Some(0) => true,
                            Some(offset) => bytes.get(base + offset..base + offset + 2) == Some(&[0xFF, 0xD8][..]),
                            None => false,
                        }));
                    }
                }
                return None;
            }
            at += 2 + length;
        }
    }

    #[test]
    fn a_picture_index_before_the_metadata_is_told_from_one_behind_it() {
        // An index that names one further picture, 60 bytes on.
        let mut index = b"MPF\0II*\0\x08\0\0\0\x01\0".to_vec();
        index.extend_from_slice(&[0x02, 0xB0, 7, 0, 32, 0, 0, 0, 26, 0, 0, 0, 0, 0, 0, 0]);
        index.extend_from_slice(&[0; 16]);
        index.extend_from_slice(&[0, 0, 0, 0, 2, 0, 0, 0, 60, 0, 0, 0, 0, 0, 0, 0]);
        let mut bytes = vec![0xFF, 0xD8, 0xFF, 0xE2];
        bytes.extend_from_slice(&(index.len() as u16 + 2).to_be_bytes());
        bytes.extend_from_slice(&index);
        bytes.extend_from_slice(&[0xFF, 0xDA]);
        bytes.resize(10 + 60, 0);
        bytes.extend_from_slice(&[0xFF, 0xD8]);
        assert_eq!(picture_index_is_right(&bytes), Some(true));
        bytes.insert(10 + 59, 0);
        assert_eq!(picture_index_is_right(&bytes), Some(false));
        assert_eq!(picture_index_is_right(&encoded(image::ImageFormat::Jpeg)), None);
    }

    /// The names in Windows' field of the first EXIF segment, if it has one.
    fn windows_names(segments: &[(u8, Vec<u8>)]) -> Option<Vec<String>> {
        let exif = segments.iter().find(|s| is_exif(s))?;
        xp_keywords::keywords(&exif.1[xp_keywords::SEGMENT_HEADER.len()..]).ok().flatten()
    }

    /// What must hold for any photo, tried on its bytes in memory: the photo
    /// itself is only read. `Err` says what did not hold.
    fn check_real_photo(source: &Path, original: &[u8], keep: Option<&Path>) -> Result<Outcome, String> {
        macro_rules! ensure {
            ($condition:expr, $what:expr) => {
                if !$condition {
                    return Err($what.to_string());
                }
            };
        }
        macro_rules! edited {
            ($bytes:expr, $change:expr) => {
                match jpeg_with_edit($bytes, &keyword_edit($change)) {
                    Ok((bytes, set)) => (bytes, set.unwrap()),
                    Err(error) => {
                        return match refusal(&error) {
                            Some(reason) => Ok(Outcome::Refused(reason)),
                            None => Err(error.to_string()),
                        }
                    }
                }
            };
        }
        let probe = ["Zz Probe/Zz Über"];
        let had = read_keywords(source).map_err(|e| e.to_string())?;

        // Writing back what was read changes nothing.
        let same = Change(had.paths().iter().cloned().map(Step::Add).collect());
        let (bytes, set) = edited!(original, same);
        ensure!(set == had, "a write sees other keywords than the reading for display");
        ensure!(bytes == original, "a write of the same keywords changed the file");

        // A new keyword: only the XMP packet and the IPTC keywords differ.
        let mut expected = had.clone();
        expected.add(&keyword(probe[0]));
        let (tagged, set) = edited!(original, add(&probe));
        ensure!(set == expected, "the write reports other keywords than meant");
        ensure!(keywords_in(&tagged) == expected, "the tagged photo reads differently than meant");
        let (before, scan_before) = segments(original);
        let (after, scan_after) = segments(&tagged);
        ensure!(scan_after == scan_before, "the image data changed");
        let index_was_right = picture_index_is_right(original) == Some(true);
        ensure!(!index_was_right || picture_index_is_right(&tagged) == Some(true), "the index of further pictures no longer fits");
        // A photo without XMP gets one segment for it; nothing else moves.
        let had_xmp = before.iter().any(is_xmp);
        let mut after = after;
        if !had_xmp {
            let added = after.iter().position(is_xmp).ok_or("no XMP segment was added")?;
            after.remove(added);
        }
        ensure!(after.len() == before.len(), "the number of segments changed");
        let in_windows = windows_names(&before);
        let first_exif = before.iter().position(is_exif);
        for (index, (old, new)) in before.iter().zip(&after).enumerate() {
            let block = &old.1[iptc::SEGMENT_HEADER.len().min(old.1.len())..];
            if let (Some(names), true) = (&in_windows, Some(index) == first_exif) {
                let (old, new) = (&old.1[xp_keywords::SEGMENT_HEADER.len()..], &new.1[xp_keywords::SEGMENT_HEADER.len()..]);
                ensure!(xp_keywords::tests::rest_is_untouched(old, new), "other EXIF data changed");
                let names = keywords::merged(names, &expected.names());
                ensure!(xp_keywords::keywords(new).ok().flatten() == Some(names), "Windows' keyword field is not as meant");
            } else if is_xmp(old) {
                ensure!(is_xmp(new), "the XMP segment moved");
                ensure!(validate(&packet_of(&tagged)).is_ok(), "the XMP is no longer well-formed");
            } else if is_photoshop(old) && matches!(iptc::keywords(block), Ok(Some(_))) {
                let updated = &new.1[iptc::SEGMENT_HEADER.len()..];
                ensure!(iptc::tests::others(updated) == iptc::tests::others(block), "other IPTC data changed");
                ensure!(
                    iptc::tests::digest_is_right(updated) == iptc::tests::digest_is_right(block),
                    "the IPTC digest no longer fits (or fits now, having been stale)"
                );
                let names = keywords::merged(&iptc::keywords(block).unwrap().unwrap(), &expected.names());
                ensure!(iptc::keywords(updated).unwrap() == Some(names), "the IPTC keywords are not as meant");
            } else {
                ensure!(new == old, "a segment that holds no keywords changed");
            }
        }
        if let Some(folder) = keep {
            fs::create_dir_all(folder).map_err(|e| e.to_string())?;
            fs::write(folder.join(source.file_name().unwrap()), &tagged).map_err(|e| e.to_string())?;
        }

        // Taking it away again: a photo that had keywords is, byte for byte,
        // the file it was.
        let (restored, set) = edited!(&tagged, remove(&["Zz Probe"]));
        ensure!(set == had, "removing the keyword left other keywords than before");
        ensure!(
            !index_was_right || picture_index_is_right(&restored) == Some(true),
            "the index of further pictures no longer fits"
        );
        // A photo that lacked one of the three standard fields has it now.
        let complete = had_xmp && {
            let packet = packet_of(original);
            [":subject", ":TagsList", ":hierarchicalSubject"].iter().all(|field| packet.contains(field))
        };
        // Windows' field does not always go back to the very same bytes: a
        // value that had to move stays where it moved to.
        if had.is_empty() || !complete || in_windows.is_some() {
            let (after, scan_after) = segments(&restored);
            ensure!(scan_after == scan_before, "the image data changed");
            ensure!(keywords_in(&restored).same_keywords(&had), "the keywords are not what they were");
            let after: Vec<_> = after.into_iter().filter(|segment| had_xmp || !is_xmp(segment)).collect();
            ensure!(after.len() == before.len(), "the number of segments changed");
            for (index, (old, new)) in before.iter().zip(&after).enumerate() {
                if let (Some(names), true) = (&in_windows, Some(index) == first_exif) {
                    let (old, new) =
                        (&old.1[xp_keywords::SEGMENT_HEADER.len()..], &new.1[xp_keywords::SEGMENT_HEADER.len()..]);
                    ensure!(xp_keywords::tests::rest_is_untouched(old, new), "other EXIF data changed");
                    let names = keywords::merged(names, &had.names());
                    ensure!(xp_keywords::keywords(new).ok().flatten() == Some(names), "Windows' keyword field is not as it was");
                } else if is_photoshop(old) && in_windows.is_some() {
                    // Names that only Windows' field had are in the IPTC block now.
                    let (old, new) = (&old.1[iptc::SEGMENT_HEADER.len()..], &new.1[iptc::SEGMENT_HEADER.len()..]);
                    ensure!(iptc::tests::others(new) == iptc::tests::others(old), "other IPTC data changed");
                } else {
                    ensure!(is_xmp(old) || old == new, "a segment that holds no keywords changed");
                }
            }
            Ok(if had.is_empty() { Outcome::Untagged } else { Outcome::Tagged })
        } else {
            ensure!(restored == original, "adding and removing a keyword did not restore the file");
            Ok(Outcome::Tagged)
        }
    }

    /// Real photos, kept out of the repository: the copies in
    /// `tests/local-fixtures/keywords`, and every folder named in
    /// PHOTO_DESK_KEYWORD_FOLDERS (with its subfolders). Without either
    /// this test does nothing. The photos are only read; edits happen in
    /// memory. PHOTO_DESK_KEYWORD_COPIES names a folder that receives a
    /// tagged copy of each, for a look with other programs.
    #[test]
    fn real_photos_keep_everything_but_their_keywords() {
        let mut folders = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/local-fixtures/keywords")];
        if let Some(more) = std::env::var_os("PHOTO_DESK_KEYWORD_FOLDERS") {
            folders.extend(std::env::split_paths(&more));
        }
        let keep = std::env::var_os("PHOTO_DESK_KEYWORD_COPIES").map(PathBuf::from);
        let (mut tagged, mut untagged) = (0, 0);
        let (mut refused, mut failed): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
        while let Some(folder) = folders.pop() {
            let Ok(entries) = fs::read_dir(&folder) else {
                continue;
            };
            for source in entries.flatten().map(|entry| entry.path()) {
                if source.is_dir() {
                    folders.push(source);
                    continue;
                }
                if !matches!(extension(&source).as_str(), "jpg" | "jpeg") {
                    continue;
                }
                let outcome = fs::read(&source).map_err(|e| e.to_string()).and_then(|original| {
                    let check = || check_real_photo(&source, &original, keep.as_deref());
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(check))
                        .unwrap_or_else(|_| Err("the check itself could not read the file".into()))
                });
                match outcome {
                    Ok(Outcome::Tagged) => tagged += 1,
                    Ok(Outcome::Untagged) => untagged += 1,
                    Ok(Outcome::Refused(reason)) => refused.push(format!("{}: {reason:?}", source.display())),
                    Err(what) => failed.push(format!("{}: {what}", source.display())),
                }
            }
        }
        println!(
            "real photos: {tagged} with keywords, {untagged} without, {} refused, {} failed",
            refused.len(),
            failed.len()
        );
        for line in &refused {
            println!("refused: {line}");
        }
        assert!(failed.is_empty(), "{}", failed.join("\n"));
    }
}
