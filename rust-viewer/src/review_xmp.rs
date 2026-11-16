//! Star ratings and pick/reject flags stored with the photos, the way Lightroom
//! Classic stores them: embedded XMP for JPEG, PNG, TIFF and DNG, and an `.xmp`
//! sidecar beside camera RAW and HEIF files.
//!
//! * Stars: `xmp:Rating` (0–5).
//! * Flags: `xmpDM:pick` (1 pick, 0 none, −1 reject), as written by Lightroom
//!   Classic 13.2 and later, plus `xmpDM:good` for Lightroom (desktop/mobile).
//!   When reading, Bridge's `xmp:Rating="-1"` is also understood as a reject.
//!
//! Only the XMP packet changes. Image data and every other metadata block are
//! copied byte for byte, the edited packet must parse as XML before anything is
//! written, and the original is replaced atomically.

use crate::library::{extension, is_raw};
use std::fs::{self, File};
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const XMP_NS: &str = "http://ns.adobe.com/xap/1.0/";
const DM_NS: &str = "http://ns.adobe.com/xmp/1.0/DynamicMedia/";
const JPEG_XMP_HEADER: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
const PNG_XMP_KEYWORD: &[u8] = b"XML:com.adobe.xmp";
const MAX_PACKET: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Storage {
    /// Inside the image file itself.
    Embedded,
    /// In `<name>.xmp` beside the image, as Lightroom does for RAW and HEIF.
    Sidecar,
    /// Kept only in Photo viewer's own library.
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
    path.with_extension("xmp")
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

/// Read the review recorded in the file or its sidecar, reading only headers.
pub fn read_review(path: &Path) -> io::Result<FileReview> {
    let packet = match storage(path) {
        Storage::LibraryOnly => None,
        Storage::Sidecar => match fs::read(sidecar_path(path)) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        },
        Storage::Embedded => read_embedded_packet(path)?,
    };
    Ok(packet
        .map(|bytes| review_from_packet(&String::from_utf8_lossy(&bytes)))
        .unwrap_or_default())
}

/// Write the rating and flag into the photo (or its sidecar).
pub fn write_review(path: &Path, rating: u8, flag: &str) -> io::Result<Storage> {
    if rating > 5 || !matches!(flag, "none" | "pick" | "reject") {
        return Err(invalid("Invalid rating or flag"));
    }
    let kind = storage(path);
    match kind {
        Storage::LibraryOnly => {}
        Storage::Sidecar => {
            let sidecar = sidecar_path(path);
            let existing = match fs::read(&sidecar) {
                Ok(bytes) => Some(String::from_utf8(bytes).map_err(|_| {
                    invalid("The existing .xmp sidecar is not UTF-8 text; it was left unchanged")
                })?),
                Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                Err(error) => return Err(error),
            };
            let packet = apply_review(existing.as_deref(), rating, flag, false)?;
            replace_file_contents(&sidecar, packet.as_bytes(), existing.is_some())?;
        }
        Storage::Embedded => {
            let bytes = fs::read(path)?;
            let updated = match extension(path).as_str() {
                "png" => png_with_review(&bytes, rating, flag)?,
                "tif" | "tiff" | "dng" => tiff_with_review(&bytes, rating, flag)?,
                _ => jpeg_with_review(&bytes, rating, flag)?,
            };
            if updated != bytes {
                replace_file_contents(path, &updated, true)?;
            }
        }
    }
    Ok(kind)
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
    if !additions.is_empty() {
        let end = xml
            .rfind("</rdf:RDF>")
            .ok_or_else(|| invalid("The existing XMP has no rdf:RDF element; it was left unchanged"))?;
        let mut description = String::from("<rdf:Description rdf:about=\"\"");
        let mut declared: Vec<&str> = Vec::new();
        for (prefix, namespace, _, _) in &additions {
            if !declared.contains(prefix) {
                description.push_str(&format!(" xmlns:{prefix}=\"{namespace}\""));
                declared.push(prefix);
            }
        }
        for (prefix, _, name, value) in &additions {
            description.push_str(&format!(" {prefix}:{name}=\"{value}\""));
        }
        description.push_str("/>\n ");
        xml.insert_str(end, &description);
    }
    validate(&xml)?;
    Ok(xml)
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
        "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\" x:xmptk=\"Photo viewer\">\n <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n  <rdf:Description rdf:about=\"\"\n    xmlns:xmp=\"{XMP_NS}\"\n    xmlns:xmpDM=\"{DM_NS}\"{attributes}/>\n </rdf:RDF>\n</x:xmpmeta>\n"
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
fn prefixes(xml: &str, namespace: &str, fallback: &[&str]) -> Vec<String> {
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
fn set_property(xml: &mut String, prefixes: &[String], name: &str, value: Option<&str>) -> bool {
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

fn property(xml: &str, prefixes: &[String], name: &str) -> Option<String> {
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

fn validate(xml: &str) -> io::Result<()> {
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

fn read_embedded_packet(path: &Path) -> io::Result<Option<Vec<u8>>> {
    let mut file = BufReader::new(File::open(path)?);
    match extension(path).as_str() {
        "png" => read_png_packet(&mut file),
        "tif" | "tiff" | "dng" => read_tiff_packet(&mut file),
        _ => read_jpeg_packet(&mut file),
    }
}

fn read_jpeg_packet(file: &mut BufReader<File>) -> io::Result<Option<Vec<u8>>> {
    let mut marker = [0u8; 2];
    file.read_exact(&mut marker)?;
    if marker != [0xFF, 0xD8] {
        return Err(invalid("Not a JPEG file"));
    }
    for _ in 0..1024 {
        file.read_exact(&mut marker)?;
        if marker[0] != 0xFF {
            return Ok(None);
        }
        while marker[1] == 0xFF {
            file.read_exact(&mut marker[1..2])?;
        }
        if matches!(marker[1], 0xD9 | 0xDA) {
            return Ok(None);
        }
        if marker[1] == 0x01 || (0xD0..=0xD7).contains(&marker[1]) {
            continue;
        }
        let mut size = [0u8; 2];
        file.read_exact(&mut size)?;
        let length = (u16::from_be_bytes(size) as usize).saturating_sub(2);
        if marker[1] == 0xE1 && length > JPEG_XMP_HEADER.len() {
            let mut payload = vec![0u8; length];
            file.read_exact(&mut payload)?;
            if payload.starts_with(JPEG_XMP_HEADER) {
                return Ok(Some(payload[JPEG_XMP_HEADER.len()..].to_vec()));
            }
        } else {
            file.seek(SeekFrom::Current(length as i64))?;
        }
    }
    Ok(None)
}

struct JpegLayout {
    xmp: Option<(usize, usize)>,
    insert_at: usize,
}
fn jpeg_layout(bytes: &[u8]) -> io::Result<JpegLayout> {
    if !bytes.starts_with(&[0xFF, 0xD8]) {
        return Err(invalid("Not a JPEG file"));
    }
    let mut at = 2;
    let mut layout = JpegLayout { xmp: None, insert_at: 2 };
    let mut leading_app = true;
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
        if marker == 0xE1 && payload.starts_with(JPEG_XMP_HEADER) && layout.xmp.is_none() {
            layout.xmp = Some((at, end));
        }
        if leading_app && matches!(marker, 0xE0 | 0xE1) {
            layout.insert_at = end;
        } else {
            leading_app = false;
        }
        at = end;
    }
    Ok(layout)
}

fn jpeg_with_review(bytes: &[u8], rating: u8, flag: &str) -> io::Result<Vec<u8>> {
    let layout = jpeg_layout(bytes)?;
    let existing = layout
        .xmp
        .map(|(start, end)| String::from_utf8_lossy(&bytes[start + 4 + JPEG_XMP_HEADER.len()..end]).into_owned());
    let packet = apply_review(existing.as_deref(), rating, flag, true)?;
    let payload_length = 2 + JPEG_XMP_HEADER.len() + packet.len();
    if payload_length > 0xFFFF {
        return Err(invalid("The photo's XMP is too large to update inside a JPEG"));
    }
    let mut segment = Vec::with_capacity(payload_length + 2);
    segment.extend_from_slice(&[0xFF, 0xE1]);
    segment.extend_from_slice(&(payload_length as u16).to_be_bytes());
    segment.extend_from_slice(JPEG_XMP_HEADER);
    segment.extend_from_slice(packet.as_bytes());
    let (start, end) = layout.xmp.unwrap_or((layout.insert_at, layout.insert_at));
    let mut output = Vec::with_capacity(bytes.len() + segment.len());
    output.extend_from_slice(&bytes[..start]);
    output.extend_from_slice(&segment);
    output.extend_from_slice(&bytes[end..]);
    Ok(output)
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

fn png_with_review(bytes: &[u8], rating: u8, flag: &str) -> io::Result<Vec<u8>> {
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
    let previous = existing
        .as_ref()
        .map(|(_, _, text)| String::from_utf8_lossy(text).into_owned());
    let packet = apply_review(previous.as_deref(), rating, flag, true)?;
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
    Ok(output)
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
/// and repoint to it. All existing offsets stay valid because nothing moves.
fn tiff_with_review(bytes: &[u8], rating: u8, flag: &str) -> io::Result<Vec<u8>> {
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
        if tiff.u16(bytes, at)? == 700 {
            let length = tiff.u32(bytes, at + 4)? as usize;
            let offset = tiff.u32(bytes, at + 8)? as usize;
            if length > 4 && length <= MAX_PACKET {
                if let Some(packet) = bytes.get(offset..offset + length) {
                    existing = Some(String::from_utf8_lossy(packet).into_owned());
                }
            }
            xmp_entry = Some(at);
        }
    }
    let packet = apply_review(existing.as_deref(), rating, flag, true)?;
    let mut output = bytes.to_vec();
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
    if output.len() > u32::MAX as usize {
        return Err(invalid("The TIFF file is too large to update"));
    }
    Ok(output)
}

// ---------------------------------------------------------------------------
// Atomic replacement

static UNIQUE: AtomicU64 = AtomicU64::new(0);

/// Write beside the destination, then swap it in. An existing file keeps its
/// creation time, attributes, and permissions (Windows ReplaceFile).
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
            replace_existing(destination, &temporary)
        } else {
            fs::rename(&temporary, destination)
        }
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

#[cfg(windows)]
fn replace_existing(destination: &Path, replacement: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Storage::FileSystem::{
        REPLACE_FILE_FLAGS, REPLACEFILE_IGNORE_MERGE_ERRORS, REPLACEFILE_WRITE_THROUGH, ReplaceFileW,
    };
    use windows::core::PCWSTR;
    let wide = |p: &Path| -> Vec<u16> { p.as_os_str().encode_wide().chain(Some(0)).collect() };
    let (target, source) = (wide(destination), wide(replacement));
    let flags = REPLACE_FILE_FLAGS(REPLACEFILE_WRITE_THROUGH.0 | REPLACEFILE_IGNORE_MERGE_ERRORS.0);
    // A decoder may briefly hold the photo open; retry before giving up.
    let mut last = None;
    for attempt in 0..6 {
        match unsafe {
            ReplaceFileW(PCWSTR(target.as_ptr()), PCWSTR(source.as_ptr()), PCWSTR::null(), flags, None, None)
        } {
            Ok(()) => return Ok(()),
            Err(error) => last = Some(error),
        }
        std::thread::sleep(std::time::Duration::from_millis(100 * (attempt + 1)));
    }
    Err(io::Error::other(
        last.map_or_else(|| "Replace failed".to_string(), |e| e.to_string()),
    ))
}
#[cfg(not(windows))]
fn replace_existing(destination: &Path, replacement: &Path) -> io::Result<()> {
    fs::rename(replacement, destination)
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temporary(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "photo-viewer-xmp-{}-{}",
            std::process::id(),
            UNIQUE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    fn encoded(format: image::ImageFormat) -> Vec<u8> {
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

    #[test]
    fn malformed_containers_are_left_unchanged() {
        let path = temporary("broken.jpg");
        fs::write(&path, [0xFF, 0xD8, 0xFF, 0xE1, 0xFF]).unwrap();
        assert!(write_review(&path, 3, "none").is_err());
        assert_eq!(fs::read(&path).unwrap(), [0xFF, 0xD8, 0xFF, 0xE1, 0xFF]);
    }
}
