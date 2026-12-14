//! Read-only image decoding. WIC does the first, reduced native decode; LibRaw
//! handles camera files in-process, without a child process.
use crate::types::{AnimationFrame, Decoded, Metadata};
use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageReader, RgbaImage};
use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

pub const RAW_EXTENSIONS: &[&str] = &[
    "3fr", "arw", "bay", "cap", "cr2", "cr3", "crw", "dcr", "dcs", "dng", "drf", "eip", "erf",
    "fff", "gpr", "iiq", "k25", "kdc", "mdc", "mef", "mos", "mrw", "nef", "nrw", "obm", "orf",
    "pef", "ptx", "pxn", "r3d", "raf", "raw", "rwl", "rw2", "rwz", "sr2", "srf", "srw", "x3f",
];

pub fn extension(path: &Path) -> String {
    path.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
}

pub fn is_raw(path: &Path) -> bool {
    RAW_EXTENSIONS.contains(&extension(path).as_str())
}

/// Preference: develop RAW sensor data when zooming past the camera preview.
pub static RAW_DEVELOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `max_edge` bounds both dimensions, preserving aspect ratio and never upscaling.
/// `detail` explicitly requests a sensor development rather than a RAW preview.
pub fn decode(path: &Path, max_edge: Option<u32>, detail: bool) -> Result<Decoded, String> {
    let started = Instant::now();
    let (mut metadata, orientation) = metadata_and_orientation(path, false)?;
    let mut frame_count = 1;
    let (mut pixels, mut width, mut height, mut original_size, format, mut preview) = if is_raw(
        path,
    ) {
        raw::decode(
            path,
            max_edge,
            detail,
            RAW_DEVELOP.load(std::sync::atomic::Ordering::Relaxed),
            orientation,
            &mut metadata,
        )?
    } else {
        let format = extension(path).to_ascii_uppercase();
        let decoded = native::decode_file(path, max_edge, &mut metadata);
        match decoded {
            Ok(value) => {
                frame_count = value.4;
                (
                    value.0,
                    value.1,
                    value.2,
                    value.3,
                    format,
                    max_edge.is_some_and(|edge| value.3[0].max(value.3[1]) > edge),
                )
            }
            Err(native_error)
                if matches!(extension(path).as_str(), "heic" | "heif" | "hif" | "avif") =>
            {
                let (pixels,width,height,original) = heif::decode(path,max_edge,&mut metadata)
                    .map_err(|error| crate::lang::tf("error.decode_heif", &[("error", &error), ("native", &native_error)]))?;
                (
                    pixels,
                    width,
                    height,
                    original,
                    format,
                    max_edge.is_some_and(|edge| original[0].max(original[1]) > edge),
                )
            }
            Err(native_error) => {
                let (image, original) =
                    decode_other(path, max_edge, &mut metadata).map_err(|e| {
                        crate::lang::tf("error.decode", &[("error", &e), ("native", &native_error)])
                    })?;
                let image = resize(image, max_edge).into_rgba8();
                let (width, height) = image.dimensions();
                (
                    image.into_raw(),
                    width,
                    height,
                    original,
                    format,
                    max_edge.is_some_and(|edge| original[0].max(original[1]) > edge),
                )
            }
        }
    };
    // LibRaw's developed pixels and HEIF's item transforms are already oriented.
    if !is_raw(path) && !matches!(extension(path).as_str(), "heic" | "heif" | "hif" | "avif") {
        (pixels, width, height) = orient(pixels, width, height, orientation);
        if orientation >= 5 && orientation <= 8 {
            original_size.swap(0, 1);
        }
    }
    let mut frames = Vec::new();
    if max_edge.is_none_or(|edge| edge > 384) {
        match extension(path).as_str() {
            "gif" => {
                if let Ok(file) = File::open(path) {
                    if let Ok(decoder) = image::codecs::gif::GifDecoder::new(BufReader::new(file)) {
                        frames =
                            collect_frames(decoder.into_frames(), max_edge, orientation, None)?;
                    }
                }
            }
            "webp" => {
                if let Ok(file) = File::open(path) {
                    if let Ok(mut decoder) =
                        image::codecs::webp::WebPDecoder::new(BufReader::new(file))
                    {
                        if decoder.has_animation() {
                            let profile = decoder.icc_profile().ok().flatten();
                            frames = collect_frames(
                                decoder.into_frames(),
                                max_edge,
                                orientation,
                                profile.as_deref(),
                            )?;
                        }
                    }
                }
            }
            "png" => {
                if let Ok(file) = File::open(path) {
                    if let Ok(mut decoder) =
                        image::codecs::png::PngDecoder::new(BufReader::new(file))
                    {
                        if decoder.is_apng().unwrap_or(false) {
                            let profile = decoder.icc_profile().ok().flatten();
                            if let Ok(animation) = decoder.apng() {
                                frames = collect_frames(
                                    animation.into_frames(),
                                    max_edge,
                                    orientation,
                                    profile.as_deref(),
                                )?;
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    if !frames.is_empty() {
        frame_count = frames.len() as u32;
    }
    if frames.len() > 1 {
        pixels = frames[0].pixels.to_vec();
        width = frames[0].width;
        height = frames[0].height;
        metadata.insert("animation".into(), "Animated".into());
    }
    // The RAW decoder knows whether its camera preview can get any sharper.
    if !is_raw(path) {
        preview |= max_edge.is_some_and(|edge| original_size[0].max(original_size[1]) > edge);
    }
    finish(
        pixels,
        width,
        height,
        original_size,
        format,
        preview,
        frames,
        frame_count,
        metadata,
        started,
    )
}

fn finish(
    pixels: Vec<u8>,
    width: u32,
    height: u32,
    original_size: [u32; 2],
    format: String,
    preview: bool,
    frames: Vec<AnimationFrame>,
    frame_count: u32,
    mut metadata: Metadata,
    started: Instant,
) -> Result<Decoded, String> {
    if width == 0 || height == 0 || pixels.len() != width as usize * height as usize * 4 {
        return Err("The decoder returned an invalid pixel buffer".into());
    }
    metadata.insert(
        "dimensions".into(),
        format!("{} × {}", original_size[0], original_size[1]),
    );
    metadata.insert("width".into(), original_size[0].to_string());
    metadata.insert("height".into(), original_size[1].to_string());
    metadata.insert(
        "orientation".into(),
        aspect(original_size[0], original_size[1]).into(),
    );
    metadata.insert("display_dimensions".into(), format!("{width} × {height}"));
    metadata.insert("format".into(), format.clone());
    metadata.insert("frame_count".into(), frame_count.to_string());
    metadata
        .entry("color_space".into())
        .or_insert_with(|| "sRGB (assumed)".into());
    metadata
        .entry("bit_depth".into())
        .or_insert_with(|| "8-bit display".into());
    metadata.insert("histogram".into(), "Display RGB (sampled)".into());
    let histogram = sample_histogram(&pixels, width as usize, height as usize);
    Ok(Decoded {
        pixels: Arc::from(pixels),
        width,
        height,
        original_size,
        metadata,
        histogram,
        preview,
        frames,
        format,
        elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
    })
}

fn resize(image: DynamicImage, max_edge: Option<u32>) -> DynamicImage {
    match max_edge.filter(|&edge| edge > 0 && image.width().max(image.height()) > edge) {
        Some(edge) => image.resize(edge, edge, image::imageops::FilterType::Triangle),
        None => image,
    }
}

fn aspect(width: u32, height: u32) -> &'static str {
    if width > height {
        "landscape"
    } else if width < height {
        "portrait"
    } else {
        "square"
    }
}

fn decode_other(
    path: &Path,
    max_edge: Option<u32>,
    metadata: &mut Metadata,
) -> Result<(DynamicImage, [u32; 2]), String> {
    let mut profile = None;
    let image = match extension(path).as_str() {
        "jp2" | "j2k" | "jpf" | "jpx" => {
            let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
            profile = jp2_profile(&bytes);
            let jpeg = jpeg2k::Image::from_bytes(&bytes).map_err(|e| e.to_string())?;
            if let Some(component) = jpeg.components().first() {
                metadata.insert("bit_depth".into(), format!("{}-bit", component.precision()));
            }
            DynamicImage::try_from(&jpeg).map_err(|e| e.to_string())?
        }
        "psd" => {
            let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
            profile = psd_profile(&bytes);
            let psd = psd::Psd::from_bytes(&bytes).map_err(|e| e.to_string())?;
            if !matches!(
                psd.color_mode(),
                psd::ColorMode::Rgb | psd::ColorMode::Grayscale
            ) {
                return Err("This Photoshop document has an unsupported color mode. Export an RGB composite to view it.".into());
            }
            DynamicImage::ImageRgba8(
                RgbaImage::from_raw(psd.width(), psd.height(), psd.rgba())
                    .ok_or("Invalid Photoshop composite")?,
            )
        }
        "pcx" => {
            let mut reader = pcx::Reader::from_file(path).map_err(|e| e.to_string())?;
            let (width, height) = (reader.width() as u32, reader.height() as u32);
            let mut pixels = vec![0u8; width as usize * height as usize * 3];
            reader
                .read_rgb_pixels(&mut pixels)
                .map_err(|e| e.to_string())?;
            DynamicImage::ImageRgb8(
                image::RgbImage::from_raw(width, height, pixels).ok_or("Invalid PCX pixels")?,
            )
        }
        _ => ImageReader::open(path)
            .and_then(|r| r.with_guessed_format())
            .map_err(|e| e.to_string())?
            .decode()
            .map_err(|e| e.to_string())?,
    };
    metadata
        .entry("color_space".into())
        .or_insert_with(|| "sRGB (assumed)".into());
    let original = [image.width(), image.height()];
    let image = resize(image, max_edge);
    if let Some(profile) = profile {
        let image = image.into_rgba8();
        let (width, height) = image.dimensions();
        match native::convert_icc(image.as_raw(), width, height, &profile) {
            Ok(pixels) => {
                metadata.insert("color_space".into(), "sRGB (ICC converted)".into());
                metadata.insert("color_profile".into(), "Embedded ICC profile".into());
                return Ok((
                    DynamicImage::ImageRgba8(
                        RgbaImage::from_raw(width, height, pixels)
                            .ok_or("Invalid color conversion dimensions")?,
                    ),
                    original,
                ));
            }
            Err(_) => {
                metadata.insert(
                    "color_profile".into(),
                    "Embedded profile could not be applied".into(),
                );
                return Ok((DynamicImage::ImageRgba8(image), original));
            }
        }
    }
    Ok((image, original))
}

fn jp2_profile(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut at = 0usize;
    while at.checked_add(8)? <= bytes.len() {
        let mut length = u32::from_be_bytes(bytes[at..at + 4].try_into().ok()?) as usize;
        let mut header = 8;
        if length == 1 {
            length = usize::try_from(u64::from_be_bytes(
                bytes.get(at + 8..at + 16)?.try_into().ok()?,
            ))
            .ok()?;
            header = 16;
        }
        if length == 0 {
            length = bytes.len() - at;
        }
        if length < header || at.checked_add(length)? > bytes.len() {
            return None;
        }
        let content = &bytes[at + header..at + length];
        match &bytes[at + 4..at + 8] {
            b"jp2h" => {
                if let Some(profile) = jp2_profile(content) {
                    return Some(profile);
                }
            }
            b"colr"
                if content.len() > 3
                    && matches!(content[0], 2 | 3)
                    && content.len() <= 32 * 1024 * 1024 =>
            {
                return Some(content[3..].to_vec());
            }
            _ => {}
        }
        at += length;
    }
    None
}

fn psd_profile(bytes: &[u8]) -> Option<Vec<u8>> {
    let be32 = |at: usize| {
        bytes
            .get(at..at + 4)
            .and_then(|v| v.try_into().ok())
            .map(u32::from_be_bytes)
            .map(|v| v as usize)
    };
    let resources = 30usize.checked_add(be32(26)?)?;
    let mut at = resources.checked_add(4)?;
    let end = at.checked_add(be32(resources)?)?.min(bytes.len());
    while at.checked_add(7)? <= end {
        if &bytes[at..at + 4] != b"8BIM" {
            return None;
        }
        let id = u16::from_be_bytes(bytes[at + 4..at + 6].try_into().ok()?);
        let name_length = bytes[at + 6] as usize + 1;
        at = at.checked_add(6 + (name_length + 1) / 2 * 2)?;
        let length = be32(at)?;
        at = at.checked_add(4)?;
        if at.checked_add(length)? > end {
            return None;
        }
        if id == 1039 && length <= 32 * 1024 * 1024 {
            return Some(bytes[at..at + length].to_vec());
        }
        at = at.checked_add((length + 1) / 2 * 2)?;
    }
    None
}

fn target(width: u32, height: u32, max_edge: Option<u32>) -> [u32; 2] {
    match max_edge.filter(|&edge| edge > 0 && width.max(height) > edge) {
        Some(edge) => {
            let ratio = edge as f64 / width.max(height) as f64;
            [
                ((width as f64 * ratio).round() as u32).max(1),
                ((height as f64 * ratio).round() as u32).max(1),
            ]
        }
        None => [width, height],
    }
}

fn orient(pixels: Vec<u8>, width: u32, height: u32, orientation: u32) -> (Vec<u8>, u32, u32) {
    if !(2..=8).contains(&orientation) {
        return (pixels, width, height);
    }
    let source = RgbaImage::from_raw(width, height, pixels).expect("validated decoder dimensions");
    use image::imageops::{flip_horizontal, flip_vertical, rotate90, rotate180, rotate270};
    let result = match orientation {
        2 => flip_horizontal(&source),
        3 => rotate180(&source),
        4 => flip_vertical(&source),
        5 => flip_horizontal(&rotate90(&source)),
        6 => rotate90(&source),
        7 => flip_vertical(&rotate90(&source)),
        8 => rotate270(&source),
        _ => unreachable!(),
    };
    let (width, height) = result.dimensions();
    (result.into_raw(), width, height)
}

fn collect_frames(
    frames: image::Frames<'_>,
    max_edge: Option<u32>,
    orientation: u32,
    profile: Option<&[u8]>,
) -> Result<Vec<AnimationFrame>, String> {
    let mut result = Vec::new();
    let mut bytes = 0usize;
    for frame in frames {
        let frame = frame.map_err(|e| format!("Could not decode animation frame: {e}"))?;
        let (numerator, denominator) = frame.delay().numer_denom_ms();
        let delay_ms = ((numerator as f64 / denominator.max(1) as f64).round() as u32).max(20);
        let image = resize(DynamicImage::ImageRgba8(frame.into_buffer()), max_edge).into_rgba8();
        let (width, height) = image.dimensions();
        let (mut pixels, width, height) = orient(image.into_raw(), width, height, orientation);
        if let Some(profile) = profile {
            if let Ok(converted) = native::convert_icc(&pixels, width, height, profile) {
                pixels = converted;
            }
        }
        bytes += pixels.len();
        // Keep animations from exhausting memory. The first frames remain viewable.
        if bytes > 256 * 1024 * 1024 || result.len() >= 1000 {
            break;
        }
        result.push(AnimationFrame {
            pixels: Arc::from(pixels),
            width,
            height,
            delay_ms,
        });
    }
    Ok(result)
}

/// EXIF-level metadata without container packets (used by tests; the
/// folder index reads everything with `read_metadata_full`).
#[cfg(test)]
pub fn read_metadata(path: &Path) -> Result<Metadata, String> {
    metadata_and_orientation(path, false).map(|v| v.0)
}

/// Extra container packets are read only for the information panel. Thumbnail
/// selection and folder filters keep the inexpensive photographic EXIF path.
/// A change to what this reads needs a new `records::FORMAT`, so that
/// details kept on disk are read again.
pub fn read_metadata_full(path: &Path) -> Result<Metadata, String> {
    let (mut metadata, _) = metadata_and_orientation(path, true)?;
    metadata_extra::scan_container(path, &mut metadata);
    // Lightroom writes RAW files' metadata, including a GPS position set in
    // its Map module, to an XMP sidecar beside the photo.
    metadata_extra::scan_sidecar(&crate::review_xmp::sidecar_path(path), &mut metadata);
    // Where a position's home is XMP (a sidecar, a PNG), one that is there
    // replaces the camera's own.
    let in_xmp = ["XMP/exif:GPSLatitude", "XMP/exif:GPSLongitude"].iter().all(|key| metadata.contains_key(*key));
    if in_xmp && crate::review_xmp::position_lives_in_xmp(path) {
        for key in ["latitude", "longitude", "altitude"] {
            metadata.remove(key);
        }
    }
    metadata_extra::summarize_embedded(&mut metadata);
    Ok(metadata)
}

/// How often each level occurs per channel, from an even grid of pixels.
///
/// Work is bounded to about 256k pixels even for a 100 MP file. The grid
/// takes every n-th row and every n-th column: stepping through the pixels
/// in one long line instead can land on the same few columns in every row
/// (whenever the step shares a divisor with the width) and then describes
/// stripes of the photo rather than the photo.
pub(crate) fn sample_histogram(pixels: &[u8], width: usize, height: usize) -> [[u32; 256]; 3] {
    let mut histogram = [[0; 256]; 3];
    let stride = (((width * height) as f64 / 262_144.).sqrt().ceil() as usize).max(1);
    for row in (0..height).step_by(stride) {
        for column in (0..width).step_by(stride) {
            let at = (row * width + column) * 4;
            let Some(pixel) = pixels.get(at..at + 4) else {
                continue;
            };
            if pixel[3] != 0 {
                for channel in 0..3 {
                    histogram[channel][pixel[channel] as usize] += 1;
                }
            }
        }
    }
    histogram
}

fn metadata_and_orientation(path: &Path, expanded: bool) -> Result<(Metadata, u32), String> {
    let stat =
        std::fs::metadata(path).map_err(|e| crate::lang::tf("error.read_file", &[("path", &path.display().to_string()), ("error", &e.to_string())]))?;
    let mut result = Metadata::new();
    result.insert(
        "file_name".into(),
        path.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
    );
    result.insert("path".into(), path.to_string_lossy().into_owned());
    result.insert(
        "file_size".into(),
        if stat.len() >= 1024 * 1024 {
            format!("{:.1} MB", stat.len() as f64 / 1_048_576.0)
        } else {
            format!("{:.1} KB", stat.len() as f64 / 1024.0)
        },
    );
    result.insert("format".into(), extension(path).to_ascii_uppercase());
    metadata_extra::add_file_fields(&stat, &mut result);
    let mut orientation = 1;
    if let Ok(file) = File::open(path) {
        let mut input = BufReader::new(file);
        let tiff = input
            .fill_buf()
            .is_ok_and(|bytes| bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*"));
        let mut reader = exif::Reader::new();
        reader.continue_on_error(true);
        let parsed = if tiff {
            // TIFF-based RAW files can be hundreds of MB. Their photographic
            // IFDs live near the header; do not read all sensor pixels for EXIF.
            let mut header = Vec::new();
            match input.take(2 * 1024 * 1024).read_to_end(&mut header) {
                Ok(_) => reader.read_raw(header),
                Err(error) => Err(exif::Error::Io(error)),
            }
        } else {
            reader.read_from_container(&mut input)
        };
        if let Ok(exif) = parsed.or_else(|error| error.distill_partial_result(|_| {})) {
            metadata_extra::add_exif_fields(&exif, &mut result, expanded);
            // A few writers put Exif-IFD tags directly in IFD0. Honor those
            // photographic values as well as the standards-compliant location.
            let field = |tag: exif::Tag| {
                exif.get_field(tag, exif::In::PRIMARY).or_else(|| {
                    exif.fields().find(|field| {
                        field.ifd_num == exif::In::PRIMARY
                            && field.tag.number() == tag.number()
                            && tag.number() >= 0x8000
                    })
                })
            };
            let text = |tag| -> String {
                field(tag)
                    .map(|field| match &field.value {
                        exif::Value::Ascii(strings) => strings
                            .first()
                            .map(|s| {
                                String::from_utf8_lossy(s)
                                    .trim_matches('\0')
                                    .trim()
                                    .to_owned()
                            })
                            .unwrap_or_default(),
                        _ => field.display_value().with_unit(&exif).to_string(),
                    })
                    .unwrap_or_default()
            };
            let number = |tag| -> Option<f64> {
                field(tag).and_then(|field| match &field.value {
                    exif::Value::Rational(v) => {
                        v.first().filter(|v| v.denom != 0).map(|v| v.to_f64())
                    }
                    exif::Value::SRational(v) => {
                        v.first().filter(|v| v.denom != 0).map(|v| v.to_f64())
                    }
                    exif::Value::Float(v) => v.first().map(|&v| v as f64),
                    exif::Value::Double(v) => v.first().copied(),
                    exif::Value::SShort(v) => v.first().map(|&v| v as f64),
                    exif::Value::SLong(v) => v.first().map(|&v| v as f64),
                    other => other.get_uint(0).map(|v| v as f64),
                })
            };
            orientation = number(exif::Tag::Orientation).unwrap_or(1.0) as u32;
            let make = text(exif::Tag::Make);
            let model = text(exif::Tag::Model);
            let camera = if model.to_lowercase().starts_with(&make.to_lowercase()) {
                model
            } else {
                format!("{make} {model}").trim().into()
            };
            if !camera.is_empty() {
                result.insert("camera".into(), camera);
            }
            // Summary rows for the information panel. The original EXIF tags
            // stay listed separately under their source sections.
            for (name, tag) in [
                ("lens", exif::Tag::LensModel),
                ("captured_at", exif::Tag::DateTimeOriginal),
                ("artist", exif::Tag::Artist),
                ("copyright", exif::Tag::Copyright),
                ("software", exif::Tag::Software),
                ("camera_make", exif::Tag::Make),
                ("camera_model", exif::Tag::Model),
                ("camera_serial", exif::Tag::BodySerialNumber),
                ("lens_make", exif::Tag::LensMake),
                ("lens_serial", exif::Tag::LensSerialNumber),
                ("digitized_at", exif::Tag::DateTimeDigitized),
                ("modified_at", exif::Tag::DateTime),
                ("description", exif::Tag::ImageDescription),
                ("exposure_program", exif::Tag::ExposureProgram),
                ("exposure_mode", exif::Tag::ExposureMode),
                ("metering_mode", exif::Tag::MeteringMode),
                ("flash", exif::Tag::Flash),
                ("white_balance", exif::Tag::WhiteBalance),
                ("focal_length_35mm", exif::Tag::FocalLengthIn35mmFilm),
                ("exposure_compensation", exif::Tag::ExposureBiasValue),
            ] {
                let value = text(tag);
                if !value.is_empty() {
                    result.insert(name.into(), value);
                }
            }
            for (name, tag, prefix, suffix) in [
                ("iso", exif::Tag::PhotographicSensitivity, "", ""),
                ("aperture", exif::Tag::FNumber, "f/", ""),
                ("focal_length", exif::Tag::FocalLength, "", " mm"),
            ] {
                if let Some(value) = number(tag) {
                    result.insert(name.into(), format!("{prefix}{value}{suffix}"));
                }
            }
            if let Some(value) = number(exif::Tag::ExposureTime).filter(|&v| v > 0.0) {
                result.insert(
                    "exposure".into(),
                    if value < 1.0 {
                        format!("1/{:.0} s", 1.0 / value)
                    } else {
                        format!("{value} s")
                    },
                );
            }
            for (key, tag) in [
                ("width", exif::Tag::PixelXDimension),
                ("height", exif::Tag::PixelYDimension),
            ] {
                if let Some(value) = number(tag) {
                    result.insert(key.into(), (value as u32).to_string());
                }
            }
            for (key, value) in gps_summary(&exif) {
                result.insert(key.into(), value);
            }
        }
    }
    if !result.contains_key("width") {
        if let Ok([width, height]) = jpeg_dimensions(path)
            .or_else(|_| image::image_dimensions(path).map(|(w, h)| [w, h]).map_err(|e| e.to_string()))
            .or_else(|_| native::dimensions(path))
            .or_else(|_| header_dimensions(path))
        {
            result.insert("width".into(), width.to_string());
            result.insert("height".into(), height.to_string());
        }
    }
    if let (Some(width), Some(height)) = (
        result.get("width").and_then(|v| v.parse::<u32>().ok()),
        result.get("height").and_then(|v| v.parse::<u32>().ok()),
    ) {
        let size = if (5..=8).contains(&orientation) {
            [height, width]
        } else {
            [width, height]
        };
        result.insert("width".into(), size[0].to_string());
        result.insert("height".into(), size[1].to_string());
        result.insert("dimensions".into(), format!("{} × {}", size[0], size[1]));
        result.insert("orientation".into(), aspect(size[0], size[1]).into());
    }
    result.insert("exif_orientation".into(), orientation.to_string());
    Ok((result, orientation))
}

/// Decimal GPS position for the Location summary, e.g. `48.858370° N`.
fn gps_summary(exif: &exif::Exif) -> Vec<(&'static str, String)> {
    let reference = |tag| -> String {
        exif.get_field(tag, exif::In::PRIMARY)
            .and_then(|field| match &field.value {
                exif::Value::Ascii(values) => values.first().map(|value| {
                    String::from_utf8_lossy(value)
                        .trim_matches('\0')
                        .trim()
                        .to_ascii_uppercase()
                }),
                _ => None,
            })
            .unwrap_or_default()
    };
    let degrees = |tag| -> Option<f64> {
        let field = exif.get_field(tag, exif::In::PRIMARY)?;
        let exif::Value::Rational(parts) = &field.value else {
            return None;
        };
        if parts.is_empty() || parts.iter().any(|part| part.denom == 0) {
            return None;
        }
        let value = parts
            .iter()
            .zip([1.0, 60.0, 3600.0])
            .map(|(part, scale)| part.to_f64() / scale)
            .sum::<f64>();
        value.is_finite().then_some(value)
    };
    let mut summary = Vec::new();
    for (key, tag, reference_tag, positive, negative, limit) in [
        (
            "latitude",
            exif::Tag::GPSLatitude,
            exif::Tag::GPSLatitudeRef,
            "N",
            "S",
            90.0,
        ),
        (
            "longitude",
            exif::Tag::GPSLongitude,
            exif::Tag::GPSLongitudeRef,
            "E",
            "W",
            180.0,
        ),
    ] {
        if let Some(value) = degrees(tag).filter(|value| *value <= limit) {
            let hemisphere = if reference(reference_tag) == negative {
                negative
            } else {
                positive
            };
            summary.push((key, crate::gps::degrees_text(value, hemisphere)));
        }
    }
    if let Some(field) = exif.get_field(exif::Tag::GPSAltitude, exif::In::PRIMARY) {
        if let exif::Value::Rational(values) = &field.value {
            if let Some(value) = values.first().filter(|value| value.denom != 0) {
                let below = exif
                    .get_field(exif::Tag::GPSAltitudeRef, exif::In::PRIMARY)
                    .and_then(|field| field.value.get_uint(0))
                    == Some(1);
                let metres = value.to_f64() * if below { -1.0 } else { 1.0 };
                summary.push(("altitude", crate::gps::altitude_text(metres)));
            }
        }
    }
    summary
}

/// A JPEG's size from its frame header, reached by skipping from marker to
/// marker. `image` reads the whole file to say it, which for a folder of
/// photos without the size in their EXIF data is most of the time spent on
/// their details.
fn jpeg_dimensions(path: &Path) -> Result<[u32; 2], String> {
    let not_found = || "No JPEG frame header was found".to_string();
    let mut file = BufReader::new(File::open(path).map_err(|e| e.to_string())?);
    let mut two = [0u8; 2];
    file.read_exact(&mut two).map_err(|e| e.to_string())?;
    if two != [0xFF, 0xD8] {
        return Err(not_found());
    }
    for _ in 0..4096 {
        file.read_exact(&mut two).map_err(|e| e.to_string())?;
        if two[0] != 0xFF {
            return Err(not_found());
        }
        // Fill bytes may stand before a marker.
        while two[1] == 0xFF {
            file.read_exact(&mut two[1..]).map_err(|e| e.to_string())?;
        }
        let marker = two[1];
        match marker {
            0x01 | 0xD0..=0xD8 => continue,
            0xD9 | 0xDA => return Err(not_found()),
            _ => {}
        }
        file.read_exact(&mut two).map_err(|e| e.to_string())?;
        let length = u16::from_be_bytes(two);
        if length < 2 {
            return Err(not_found());
        }
        // Start of frame, of any coding; C4, C8 and CC are other tables.
        if (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            let mut frame = [0u8; 5];
            file.read_exact(&mut frame).map_err(|e| e.to_string())?;
            let height = u16::from_be_bytes([frame[1], frame[2]]) as u32;
            let width = u16::from_be_bytes([frame[3], frame[4]]) as u32;
            // A height of 0 is given later in the file; `image` finds it.
            return if width > 0 && height > 0 { Ok([width, height]) } else { Err(not_found()) };
        }
        file.seek_relative(i64::from(length) - 2).map_err(|e| e.to_string())?;
    }
    Err(not_found())
}

fn header_dimensions(path: &Path) -> Result<[u32; 2], String> {
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|e| e.to_string())?
        .take(65_536)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    let be32 = |at: usize| {
        bytes
            .get(at..at + 4)
            .and_then(|v| v.try_into().ok())
            .map(u32::from_be_bytes)
    };
    match extension(path).as_str() {
        "psd" if bytes.starts_with(b"8BPS") => {
            if let (Some(width), Some(height)) = (be32(18), be32(14)) {
                return Ok([width, height]);
            }
        }
        "pcx" if bytes.len() >= 128 && bytes[0] == 10 => {
            let le = |at| u16::from_le_bytes([bytes[at], bytes[at + 1]]) as u32;
            let (width, height) = (
                le(8).checked_sub(le(4)).map(|v| v + 1),
                le(10).checked_sub(le(6)).map(|v| v + 1),
            );
            if let (Some(width), Some(height)) = (width, height) {
                return Ok([width, height]);
            }
        }
        "jp2" | "jpf" | "jpx" => {
            let mut at = 0;
            while at + 8 <= bytes.len() {
                let size = be32(at).unwrap_or(0) as usize;
                if size < 8 {
                    break;
                }
                if &bytes[at + 4..at + 8] == b"jp2h" {
                    let mut child = at + 8;
                    while child + 16 <= bytes.len().min(at + size) {
                        let length = be32(child).unwrap_or(0) as usize;
                        if length < 8 {
                            break;
                        }
                        if &bytes[child + 4..child + 8] == b"ihdr" {
                            return Ok([
                                be32(child + 12).unwrap_or(0),
                                be32(child + 8).unwrap_or(0),
                            ]);
                        }
                        child += length;
                    }
                }
                at += size;
            }
        }
        "j2k" if bytes.starts_with(&[0xff, 0x4f, 0xff, 0x51]) => {
            if let (Some(x), Some(y), Some(x0), Some(y0)) = (be32(8), be32(12), be32(16), be32(20))
            {
                if let (Some(width), Some(height)) = (x.checked_sub(x0), y.checked_sub(y0)) {
                    return Ok([width, height]);
                }
            }
        }
        _ => {}
    }
    Err("Image dimensions were not found in its header".into())
}

#[cfg(windows)]
mod native {
    use super::*;
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Foundation::GENERIC_READ;
    use windows::Win32::Graphics::Imaging::*;
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
    };
    use windows::core::{Interface, PCWSTR};

    struct Apartment(bool);
    impl Apartment {
        fn new() -> Self {
            Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
        }
    }
    impl Drop for Apartment {
        fn drop(&mut self) {
            if self.0 {
                unsafe {
                    CoUninitialize();
                }
            }
        }
    }
    pub(super) type Pixels = (Vec<u8>, u32, u32, [u32; 2], u32);

    pub(super) fn dimensions(path: &Path) -> Result<[u32; 2], String> {
        let _apartment = Apartment::new();
        unsafe {
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| e.to_string())?;
            let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
            let decoder = factory
                .CreateDecoderFromFilename(
                    PCWSTR(wide.as_ptr()),
                    None,
                    GENERIC_READ,
                    WICDecodeMetadataCacheOnDemand,
                )
                .map_err(|e| e.to_string())?;
            let frame = decoder.GetFrame(0).map_err(|e| e.to_string())?;
            let (mut width, mut height) = (0, 0);
            frame
                .GetSize(&mut width, &mut height)
                .map_err(|e| e.to_string())?;
            Ok([width, height])
        }
    }

    pub(super) fn decode_file(
        path: &Path,
        max_edge: Option<u32>,
        metadata: &mut Metadata,
    ) -> Result<Pixels, String> {
        let _apartment = Apartment::new();
        unsafe {
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| e.to_string())?;
            let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
            let decoder = factory
                .CreateDecoderFromFilename(
                    PCWSTR(wide.as_ptr()),
                    None,
                    GENERIC_READ,
                    WICDecodeMetadataCacheOnDemand,
                )
                .map_err(|e| e.to_string())?;
            decode_frame(&factory, &decoder, max_edge, metadata).map_err(|e| e.to_string())
        }
    }

    pub(super) fn decode_memory(
        bytes: &[u8],
        max_edge: Option<u32>,
        metadata: &mut Metadata,
    ) -> Result<Pixels, String> {
        let _apartment = Apartment::new();
        unsafe {
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| e.to_string())?;
            let stream = factory.CreateStream().map_err(|e| e.to_string())?;
            stream
                .InitializeFromMemory(bytes)
                .map_err(|e| e.to_string())?;
            let decoder = factory
                .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
                .map_err(|e| e.to_string())?;
            decode_frame(&factory, &decoder, max_edge, metadata).map_err(|e| e.to_string())
        }
    }

    pub(super) fn convert_icc(
        pixels: &[u8],
        width: u32,
        height: u32,
        profile: &[u8],
    ) -> Result<Vec<u8>, String> {
        let _apartment = Apartment::new();
        unsafe {
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| e.to_string())?;
            let bitmap = factory
                .CreateBitmapFromMemory(
                    width,
                    height,
                    &GUID_WICPixelFormat32bppRGBA,
                    width * 4,
                    pixels,
                )
                .map_err(|e| e.to_string())?;
            let source = factory.CreateColorContext().map_err(|e| e.to_string())?;
            source
                .InitializeFromMemory(profile)
                .map_err(|e| e.to_string())?;
            let destination = factory.CreateColorContext().map_err(|e| e.to_string())?;
            destination
                .InitializeFromExifColorSpace(1)
                .map_err(|e| e.to_string())?;
            let transform = factory
                .CreateColorTransformer()
                .map_err(|e| e.to_string())?;
            transform
                .Initialize(
                    &bitmap,
                    &source,
                    &destination,
                    &GUID_WICPixelFormat32bppRGBA,
                )
                .map_err(|e| e.to_string())?;
            let mut result = vec![0u8; pixels.len()];
            transform
                .CopyPixels(std::ptr::null(), width * 4, &mut result)
                .map_err(|e| e.to_string())?;
            Ok(result)
        }
    }

    unsafe fn decode_frame(
        factory: &IWICImagingFactory,
        decoder: &IWICBitmapDecoder,
        max_edge: Option<u32>,
        metadata: &mut Metadata,
    ) -> windows::core::Result<Pixels> {
        unsafe {
            let frame = decoder.GetFrame(0)?;
            let (mut width, mut height) = (0, 0);
            frame.GetSize(&mut width, &mut height)?;
            if let Ok(format) = frame.GetPixelFormat() {
                if let Ok(component) = factory.CreateComponentInfo(&format) {
                    if let Ok(info) = component.cast::<IWICPixelFormatInfo>() {
                        if let (Ok(bits), Ok(channels)) =
                            (info.GetBitsPerPixel(), info.GetChannelCount())
                        {
                            let depth = match bits {
                                24 | 32 => 8,
                                48 | 64 => 16,
                                96 | 128 => 32,
                                _ => bits / channels.max(1),
                            };
                            metadata.insert("bit_depth".into(), format!("{depth}-bit"));
                        }
                    }
                }
            }
            let original = [width, height];
            let requested = target(width, height, max_edge);
            let mut source: IWICBitmapSource = frame.cast()?;
            if requested != original {
                // Native JPEG DCT reduction avoids first decoding all 96 million pixels.
                if let Ok(transform) = frame.cast::<IWICBitmapSourceTransform>() {
                    let (mut reduced_w, mut reduced_h) = (requested[0], requested[1]);
                    let mut pixel_format = GUID_WICPixelFormat32bppRGBA;
                    if transform
                        .GetClosestSize(&mut reduced_w, &mut reduced_h)
                        .is_ok()
                        && transform.GetClosestPixelFormat(&mut pixel_format).is_ok()
                    {
                        let channels = if pixel_format == GUID_WICPixelFormat24bppBGR
                            || pixel_format == GUID_WICPixelFormat24bppRGB
                        {
                            3
                        } else if pixel_format == GUID_WICPixelFormat32bppRGBA
                            || pixel_format == GUID_WICPixelFormat32bppBGRA
                            || pixel_format == GUID_WICPixelFormat32bppBGR
                        {
                            4
                        } else {
                            0
                        };
                        if channels > 0 && reduced_w.max(reduced_h) < width.max(height) {
                            let stride = reduced_w
                                .checked_mul(channels)
                                .ok_or_else(|| windows::core::Error::from_win32())?;
                            let mut reduced = vec![0u8; stride as usize * reduced_h as usize];
                            if transform
                                .CopyPixels(
                                    std::ptr::null(),
                                    reduced_w,
                                    reduced_h,
                                    &pixel_format,
                                    WICBitmapTransformRotate0,
                                    stride,
                                    &mut reduced,
                                )
                                .is_ok()
                            {
                                let bitmap = factory.CreateBitmapFromMemory(
                                    reduced_w,
                                    reduced_h,
                                    &pixel_format,
                                    stride,
                                    &reduced,
                                )?;
                                source = bitmap.cast()?;
                                width = reduced_w;
                                height = reduced_h;
                            }
                        }
                    }
                }
                if [width, height] != requested {
                    let scaler = factory.CreateBitmapScaler()?;
                    scaler.Initialize(
                        &source,
                        requested[0],
                        requested[1],
                        WICBitmapInterpolationModeFant,
                    )?;
                    source = scaler.cast()?;
                }
                width = requested[0];
                height = requested[1];
            }
            let mut count = 0;
            let mut converted = false;
            if frame.GetColorContexts(&mut [], &mut count).is_ok() && count > 0 && count <= 8 {
                let mut contexts: Vec<Option<IWICColorContext>> = (0..count)
                    .map(|_| factory.CreateColorContext().ok())
                    .collect();
                if frame.GetColorContexts(&mut contexts, &mut count).is_ok() {
                    if let Some(context) = contexts.first().and_then(Option::as_ref) {
                        let destination = factory.CreateColorContext()?;
                        destination.InitializeFromExifColorSpace(1)?;
                        let transform = factory.CreateColorTransformer()?;
                        if transform
                            .Initialize(
                                &source,
                                context,
                                &destination,
                                &GUID_WICPixelFormat32bppRGBA,
                            )
                            .is_ok()
                        {
                            source = transform.cast()?;
                            converted = true;
                            metadata.insert("color_space".into(), "sRGB (ICC converted)".into());
                            metadata.insert("color_profile".into(), "Embedded ICC profile".into());
                        } else {
                            metadata.insert(
                                "color_profile".into(),
                                "Embedded profile could not be applied".into(),
                            );
                        }
                    }
                }
            }
            if !converted {
                let converter = factory.CreateFormatConverter()?;
                converter.Initialize(
                    &source,
                    &GUID_WICPixelFormat32bppRGBA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )?;
                source = converter.cast()?;
            }
            let stride = width
                .checked_mul(4)
                .ok_or_else(|| windows::core::Error::from_win32())?;
            let length = stride
                .checked_mul(height)
                .ok_or_else(|| windows::core::Error::from_win32())?;
            let mut pixels = vec![0u8; length as usize];
            source.CopyPixels(std::ptr::null(), stride, &mut pixels)?;
            Ok((
                pixels,
                width,
                height,
                original,
                decoder.GetFrameCount().unwrap_or(1),
            ))
        }
    }
}

#[cfg(not(windows))]
mod native {
    use super::*;
    pub(super) type Pixels = (Vec<u8>, u32, u32, [u32; 2], u32);
    pub(super) fn dimensions(_: &Path) -> Result<[u32; 2], String> {
        Err("WIC is available on Windows".into())
    }
    pub(super) fn decode_file(
        _: &Path,
        _: Option<u32>,
        _: &mut Metadata,
    ) -> Result<Pixels, String> {
        Err("WIC is available on Windows".into())
    }
    pub(super) fn decode_memory(
        bytes: &[u8],
        max_edge: Option<u32>,
        _: &mut Metadata,
    ) -> Result<Pixels, String> {
        let image = image::load_from_memory(bytes).map_err(|e| e.to_string())?;
        let original = [image.width(), image.height()];
        let image = resize(image, max_edge).into_rgba8();
        let (w, h) = image.dimensions();
        Ok((image.into_raw(), w, h, original, 1))
    }
    pub(super) fn convert_icc(_: &[u8], _: u32, _: u32, _: &[u8]) -> Result<Vec<u8>, String> {
        Err("WIC color conversion is available on Windows".into())
    }
}

/// Details only decoding finds (the picture's size and colour). Writing a
/// rating, keywords or a position into a photo leaves them as they were.
const DECODED_DETAILS: &[&str] = &[
    "dimensions",
    "width",
    "height",
    "orientation",
    "display_dimensions",
    "format",
    "frame_count",
    "animation",
    "color_space",
    "color_profile",
    "bit_depth",
    "histogram",
];

/// A decoded picture's details after the program wrote into its photo: what
/// the file holds now (its EXIF summary, a new position, its size and
/// times), with what decoding found taken over from `before`. `None` when
/// the photo cannot be read.
pub(crate) fn details_after_write(path: &Path, before: &Metadata) -> Option<Metadata> {
    let (mut details, _) = metadata_and_orientation(path, false).ok()?;
    for key in DECODED_DETAILS {
        if let Some(value) = before.get(*key) {
            details.insert((*key).to_owned(), value.clone());
        }
    }
    Some(details)
}

/// What the file system says about a photo now (its name, path, times and
/// whether it is read-only), over details kept from an earlier read of it.
pub(crate) fn refresh_file_fields(path: &Path, stat: &std::fs::Metadata, metadata: &mut Metadata) {
    metadata.insert("file_name".into(), path.file_name().unwrap_or_default().to_string_lossy().into_owned());
    metadata.insert("path".into(), path.to_string_lossy().into_owned());
    metadata_extra::add_file_fields(stat, metadata);
}

/// A codec DLL for a program built in the source checkout, which has no
/// `codecs` folder beside it: `rust-viewer/assets/codecs` in a folder above the
/// program (`build\rust\release`, `rust-viewer\target\release`, or the
/// decode probe's `target`). Looked up when the program runs, so no folder of
/// the computer it was built on is compiled into it; only tests, which are
/// never shipped, use the source folder they were built from.
fn codec_in_source(name: &str) -> Option<PathBuf> {
    #[cfg(test)]
    {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/codecs").join(name);
        if source.is_file() {
            return Some(source);
        }
    }
    let exe = std::env::current_exe().ok()?;
    exe.ancestors()
        .skip(1)
        .take(5)
        .flat_map(|dir| [dir.join("rust-viewer/assets/codecs").join(name), dir.join("assets/codecs").join(name)])
        .find(|path| path.is_file())
}

#[path = "decode/heif.rs"]
mod heif;
#[path = "decode/metadata_extra.rs"]
mod metadata_extra;
#[path = "decode/raw.rs"]
mod raw;
#[path = "decode/quick.rs"]
pub mod quick;

#[cfg(test)]
mod tests {
    use super::*;
    /// The frame header gives the size `image` gives, also behind metadata
    /// larger than any fixed amount read from the start.
    #[test]
    fn a_jpeg_size_is_read_from_its_frame_header() {
        let folder = std::env::temp_dir().join(format!("photo-desk-jpeg-size-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let plain = folder.join("plain.jpg");
        image::RgbImage::from_pixel(37, 21, image::Rgb([90, 120, 150])).save(&plain).unwrap();
        assert_eq!(jpeg_dimensions(&plain), Ok([37, 21]));
        assert_eq!(image::image_dimensions(&plain).unwrap(), (37, 21));

        // Two 64 KB application segments and fill bytes before the frame.
        let bytes = std::fs::read(&plain).unwrap();
        let mut padded = vec![0xFF, 0xD8];
        for _ in 0..2 {
            padded.extend([0xFF, 0xFF, 0xEF, 0xFF, 0xFF]);
            padded.extend(std::iter::repeat_n(0u8, 0xFFFF - 2));
        }
        padded.extend(&bytes[2..]);
        let large = folder.join("large.jpg");
        std::fs::write(&large, &padded).unwrap();
        assert_eq!(jpeg_dimensions(&large), Ok([37, 21]));
        assert_eq!(image::image_dimensions(&large).unwrap(), (37, 21));

        // Not a JPEG, or cut off before its frame: left to the other readers.
        let png = folder.join("other.png");
        image::RgbImage::from_pixel(5, 5, image::Rgb([1, 2, 3])).save(&png).unwrap();
        assert!(jpeg_dimensions(&png).is_err());
        let cut = folder.join("cut.jpg");
        std::fs::write(&cut, &padded[..70_000]).unwrap();
        assert!(jpeg_dimensions(&cut).is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }
    #[test]
    fn histogram_samples_an_even_grid_of_the_whole_photo() {
        // 4096 × 1024 pixels. Taking every 16th pixel in one long line would
        // visit every 16th column only, in every row, which here are exactly
        // the bright ones.
        let (width, height) = (4096usize, 1024usize);
        let mut pixels = vec![0u8; width * height * 4];
        for row in 0..height {
            for column in 0..width {
                let at = (row * width + column) * 4;
                pixels[at] = if column % 16 == 0 { 255 } else { 40 };
                pixels[at + 1] = if row < height / 2 { 10 } else { 200 };
                pixels[at + 3] = if column < 8 { 0 } else { 255 };
            }
        }
        let histogram = sample_histogram(&pixels, width, height);
        let total: u32 = histogram[0].iter().sum();
        assert!((200_000..=262_144).contains(&total), "work stays bounded: {total}");
        assert!(histogram[0][40] > 2 * histogram[0][255], "the dark columns, most of the photo, dominate");
        assert_eq!(histogram[1][10], histogram[1][200], "top and bottom halves count alike");
        assert_eq!(histogram[1][10] + histogram[1][200], total, "transparent pixels are left out");
        assert_eq!(sample_histogram(&[9, 8, 7, 255], 1, 1)[2][7], 1);
    }
    #[test]
    fn orientations_include_mirrored_transpose() {
        let pixels = vec![
            1, 0, 0, 255, 2, 0, 0, 255, 3, 0, 0, 255, 4, 0, 0, 255, 5, 0, 0, 255, 6, 0, 0, 255,
        ];
        for (orientation, expected) in [
            (1, vec![1, 2, 3, 4, 5, 6]),
            (2, vec![3, 2, 1, 6, 5, 4]),
            (3, vec![6, 5, 4, 3, 2, 1]),
            (4, vec![4, 5, 6, 1, 2, 3]),
            (5, vec![1, 4, 2, 5, 3, 6]),
            (6, vec![4, 1, 5, 2, 6, 3]),
            (7, vec![6, 3, 5, 2, 4, 1]),
            (8, vec![3, 6, 2, 5, 1, 4]),
        ] {
            let (result, w, h) = orient(pixels.clone(), 3, 2, orientation);
            assert_eq!(
                result.chunks_exact(4).map(|v| v[0]).collect::<Vec<_>>(),
                expected
            );
            assert_eq!([w, h], if orientation >= 5 { [2, 3] } else { [3, 2] });
        }
    }
    #[test]
    fn target_never_upscales_or_produces_zero() {
        assert_eq!(target(12000, 8000, Some(1920)), [1920, 1280]);
        assert_eq!(target(1, 12000, Some(384)), [1, 384]);
        assert_eq!(target(10, 20, Some(384)), [10, 20]);
    }
    fn workspace() -> PathBuf {
        let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        if manifest.join("../.benchmark-fixtures").exists() {
            manifest.join("..")
        } else {
            manifest.join("../..")
        }
    }
    #[test]
    fn real_codec_fixtures_return_owned_rgba() {
        let workspace = workspace();
        for name in [
            "sample.webp",
            "sample.jp2",
            "sample.heic",
            "sample.avif",
            "sample.bmp",
        ] {
            let path = workspace.join("artifacts/codec-fixtures").join(name);
            if !path.exists() {
                continue;
            }
            let image = decode(&path, Some(384), false).unwrap();
            assert_eq!([image.width, image.height], [384, 240], "{name}");
            assert_eq!(image.original_size, [640, 400]);
            assert_eq!(image.pixels.len(), 384 * 240 * 4);
            assert_eq!(
                image.metadata.get("orientation").map(String::as_str),
                Some("landscape")
            );
            let indexed = read_metadata(&path).unwrap();
            assert_eq!(indexed.get("width").map(String::as_str), Some("640"));
            assert_eq!(indexed.get("height").map(String::as_str), Some("400"));
        }
    }
    #[test]
    fn bundled_heif_decoder_works_without_windows_extension() {
        let path = workspace().join("artifacts/codec-fixtures/sample.heic");
        if !path.exists() {
            return;
        }
        let (mut metadata, _) = metadata_and_orientation(&path, false).unwrap();
        let (pixels, width, height, original) =
            heif::decode(&path, Some(384), &mut metadata).unwrap();
        assert_eq!([width, height], [384, 240]);
        assert_eq!(original, [640, 400]);
        assert_eq!(pixels.len(), 384 * 240 * 4);
    }
    #[test]
    fn real_raw_keeps_the_camera_rendering_unless_development_is_enabled() {
        let path = workspace().join("tests/local-fixtures/iss030e122639.NEF");
        if !path.exists() {
            return;
        }
        let before = std::fs::read(&path).unwrap();
        let preview = decode(&path, Some(384), false).unwrap();
        let full = decode(&path, None, true).unwrap();
        let rendering = |data: &Decoded| data.metadata.get("raw_rendering").cloned().unwrap_or_default();
        eprintln!(
            "preview {}x{} full {}x{} original {:?} · {}",
            preview.width, preview.height, full.width, full.height, full.original_size, rendering(&full)
        );
        // Every stage shows the same camera rendering; the full stage is final.
        assert!(preview.preview);
        assert!(!full.preview);
        assert_eq!(preview.original_size, full.original_size);
        assert!(rendering(&preview).starts_with("Camera embedded preview"));
        assert!(rendering(&full).starts_with("Camera embedded preview"));
        // Opting in develops sensor data when the camera preview is not full size.
        let (mut metadata, orientation) = metadata_and_orientation(&path, false).unwrap();
        let (_, width, height, original, _, sharper) =
            raw::decode(&path, None, true, true, orientation, &mut metadata).unwrap();
        assert!(!sharper);
        if !rendering(&full).contains("full size") {
            assert_eq!(metadata["raw_rendering"], "Developed sensor data");
            assert_eq!([width, height], original);
        }
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
    /// Timing probe: `cargo test --release -- --ignored --nocapture screen_preview`.
    #[test]
    #[ignore]
    fn screen_preview_decode_times() {
        let root = workspace();
        for name in [
            ".benchmark-fixtures/v1-jpeg-24mp.jpg",
            ".benchmark-fixtures/v1-jpeg-48mp.jpg",
            ".benchmark-fixtures/v1-png-6mp.png",
            ".benchmark-fixtures/v1-tiff-24mp.tif",
            "tests/local-fixtures/iss030e122639.NEF",
        ] {
            let path = root.join(name);
            if !path.exists() {
                continue;
            }
            for edge in [1920, 2880] {
                let _ = decode(&path, Some(edge), false);
                let started = Instant::now();
                let data = decode(&path, Some(edge), false).unwrap();
                eprintln!(
                    "{name} @{edge}: {:.0} ms -> {}x{}",
                    started.elapsed().as_secs_f64() * 1000.,
                    data.width,
                    data.height
                );
            }
        }
    }
    #[test]
    fn large_jpeg_reduced_decode_keeps_original_size() {
        let path = workspace().join(".benchmark-fixtures/v1-jpeg-96mp.jpg");
        if !path.exists() {
            return;
        }
        let image = decode(&path, Some(384), false).unwrap();
        assert_eq!([image.width, image.height], [384, 256]);
        assert_eq!(image.original_size, [12000, 8000]);
        assert!(image.preview);
    }
}
