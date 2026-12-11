//! The small picture a camera puts into a JPEG's EXIF block. It sits in the
//! first few kilobytes, so it can be shown long before the whole photo (often
//! 15 MB or more) has come off the disk. It only stands in until the real
//! thumbnail is decoded, and only for photos large enough to take a while.
use crate::types::{Decoded, Metadata};
use image::RgbaImage;
use std::{fs::File, io::Read, path::Path, sync::Arc, time::Instant};

/// Smaller photos are read and decoded quickly enough by themselves.
pub const MIN_BYTES: u64 = 3 * 1024 * 1024;
/// How much of the file is read. The EXIF block is at most 64 KB; other
/// blocks (a colour profile, say) may come before it.
const HEAD: u64 = 192 * 1024;

/// Whether a photo of this kind can carry such a picture at all; the file
/// itself is not opened.
pub fn worth_trying(path: &Path) -> bool {
    matches!(super::extension(path).as_str(), "jpg" | "jpeg" | "jpe" | "jfif")
}

/// The embedded picture, upright and without the bars that pad it, or `None`
/// when the photo is small, has none, or the one it has does not show the
/// photo as it is now.
pub fn embedded(path: &Path) -> Option<Decoded> {
    let started = Instant::now();
    let file = File::open(path).ok()?;
    if file.metadata().ok()?.len() < MIN_BYTES {
        return None;
    }
    let mut head = Vec::with_capacity(HEAD as usize);
    file.take(HEAD).read_to_end(&mut head).ok()?;
    from_head(&head, started)
}

fn from_head(head: &[u8], started: Instant) -> Option<Decoded> {
    let (tiff, frame) = segments(head)?;
    let exif = exif::Reader::new().read_raw(tiff.to_vec()).ok()?;
    let number = |tag, ifd| exif.get_field(tag, ifd).and_then(|field| field.value.get_uint(0));
    let offset = number(exif::Tag::JPEGInterchangeFormat, exif::In::THUMBNAIL)? as usize;
    let length = number(exif::Tag::JPEGInterchangeFormatLength, exif::In::THUMBNAIL)? as usize;
    let bytes = tiff.get(offset..offset.checked_add(length)?)?;
    let orientation = number(exif::Tag::Orientation, exif::In::PRIMARY).unwrap_or(1);
    let size = frame.or_else(|| {
        Some([
            number(exif::Tag::PixelXDimension, exif::In::PRIMARY)?,
            number(exif::Tag::PixelYDimension, exif::In::PRIMARY)?,
        ])
    })?;
    let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg).ok()?.into_rgba8();
    let image = framed(image, size)?;
    let (width, height) = image.dimensions();
    let (pixels, width, height) = super::orient(image.into_raw(), width, height, orientation);
    let mut original_size = size;
    if (5..=8).contains(&orientation) {
        original_size.swap(0, 1);
    }
    let histogram = super::sample_histogram(&pixels, width as usize, height as usize);
    Some(Decoded {
        pixels: Arc::from(pixels),
        width,
        height,
        original_size,
        metadata: Metadata::new(),
        histogram,
        preview: true,
        frames: Vec::new(),
        elapsed_ms: started.elapsed().as_secs_f64() * 1000.,
        format: "JPEG".into(),
    })
}

/// The EXIF block's TIFF data, and the photo's own size from its frame
/// header if that is within `head`.
fn segments(head: &[u8]) -> Option<(&[u8], Option<[u32; 2]>)> {
    if !head.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let (mut at, mut tiff, mut frame) = (2, None, None);
    while at + 4 <= head.len() && head[at] == 0xFF {
        let marker = head[at + 1];
        // Fill bytes, and markers without a length.
        if marker == 0xFF {
            at += 1;
            continue;
        }
        if marker == 0x01 || (0xD0..=0xD8).contains(&marker) {
            at += 2;
            continue;
        }
        let length = u16::from_be_bytes([head[at + 2], head[at + 3]]) as usize;
        if length < 2 {
            break;
        }
        let body = &head[at + 4..(at + 2 + length).min(head.len())];
        match marker {
            0xE1 if tiff.is_none() && body.len() == length - 2 && body.starts_with(b"Exif\0\0") => {
                tiff = Some(&body[6..]);
            }
            // Start of frame (not the Huffman, arithmetic or JPEG-LS tables).
            0xC0..=0xCF if !matches!(marker, 0xC4 | 0xC8 | 0xCC) => {
                if body.len() >= 5 {
                    let height = u16::from_be_bytes([body[1], body[2]]) as u32;
                    let width = u16::from_be_bytes([body[3], body[4]]) as u32;
                    frame = Some([width, height]);
                }
                break;
            }
            0xDA => break,
            _ => {}
        }
        at += 2 + length;
    }
    Some((tiff?, frame))
}

/// The picture as the photo is framed. Cameras pad a 3:2 photo's picture to
/// 4:3 with black bars, which are cut off. `None` when the picture does not
/// match the photo: what would be cut off is not black (an editor cropped
/// the photo and left the camera's picture), or it is too small to show.
fn framed(image: RgbaImage, [width, height]: [u32; 2]) -> Option<RgbaImage> {
    let (w, h) = image.dimensions();
    if w < 64 || h < 64 || width == 0 || height == 0 {
        return None;
    }
    let photo = width as f32 / height as f32;
    let picture = w as f32 / h as f32;
    if (picture / photo - 1.).abs() < 0.03 {
        return Some(image);
    }
    let (inner_w, inner_h) = if picture > photo {
        ((h as f32 * photo).round() as u32, h)
    } else {
        (w, (w as f32 / photo).round() as u32)
    };
    if inner_w < 48 || inner_h < 48 {
        return None;
    }
    let (x, y) = ((w - inner_w) / 2, (h - inner_h) / 2);
    // The rows or columns next to the picture may be blurred into it.
    let outside = |px: u32, py: u32| {
        px + 1 < x || px > x + inner_w || py + 1 < y || py > y + inner_h
    };
    let (mut bars, mut black) = (0usize, 0usize);
    for (px, py, pixel) in image.enumerate_pixels() {
        if outside(px, py) {
            bars += 1;
            black += usize::from(pixel[0] < 40 && pixel[1] < 40 && pixel[2] < 40);
        }
    }
    if bars == 0 || black * 100 < bars * 95 {
        return None;
    }
    Some(image::imageops::crop_imm(&image, x, y, inner_w, inner_h).to_image())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageEncoder, Rgba};

    fn jpeg(image: &RgbaImage) -> Vec<u8> {
        let rgb = image::DynamicImage::ImageRgba8(image.clone()).into_rgb8();
        let mut bytes = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 90)
            .write_image(rgb.as_raw(), rgb.width(), rgb.height(), image::ExtendedColorType::Rgb8)
            .unwrap();
        bytes
    }

    /// A JPEG head as a camera writes it: an EXIF block with the picture in
    /// its second directory, then the photo's frame header.
    fn camera_head(picture: &[u8], size: [u32; 2], orientation: u16) -> Vec<u8> {
        let mut tiff = b"MM\0\x2A\0\0\0\x08".to_vec();
        let entry = |tiff: &mut Vec<u8>, tag: u16, kind: u16, value: u32| {
            tiff.extend(tag.to_be_bytes());
            tiff.extend(kind.to_be_bytes());
            tiff.extend(1u32.to_be_bytes());
            if kind == 3 {
                tiff.extend((value as u16).to_be_bytes());
                tiff.extend([0, 0]);
            } else {
                tiff.extend(value.to_be_bytes());
            }
        };
        // IFD0: the orientation; the next directory follows at once.
        tiff.extend(1u16.to_be_bytes());
        entry(&mut tiff, 0x0112, 3, orientation as u32);
        let ifd1 = tiff.len() as u32 + 4;
        tiff.extend(ifd1.to_be_bytes());
        // IFD1: where the picture is, and how long.
        tiff.extend(2u16.to_be_bytes());
        let data = ifd1 + 2 + 2 * 12 + 4;
        entry(&mut tiff, 0x0201, 4, data);
        entry(&mut tiff, 0x0202, 4, picture.len() as u32);
        tiff.extend(0u32.to_be_bytes());
        tiff.extend(picture);
        let mut head = vec![0xFF, 0xD8, 0xFF, 0xE1];
        head.extend(((tiff.len() + 8) as u16).to_be_bytes());
        head.extend(b"Exif\0\0");
        head.extend(&tiff);
        head.extend([0xFF, 0xC0, 0, 17, 8]);
        head.extend((size[1] as u16).to_be_bytes());
        head.extend((size[0] as u16).to_be_bytes());
        head.extend([3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1]);
        head
    }

    /// A 160 × 120 picture of a 3:2 photo: grey, between black bars.
    fn padded(bar_colour: u8) -> RgbaImage {
        RgbaImage::from_fn(160, 120, |_, y| {
            if (6..113).contains(&y) { Rgba([150, 150, 150, 255]) } else { Rgba([bar_colour, bar_colour, bar_colour, 255]) }
        })
    }

    #[test]
    fn a_camera_picture_is_taken_without_its_bars_and_upright() {
        let head = camera_head(&jpeg(&padded(0)), [6000, 4000], 1);
        let quick = from_head(&head, Instant::now()).expect("the embedded picture");
        assert_eq!((quick.width, quick.height), (160, 107));
        assert_eq!(quick.original_size, [6000, 4000]);
        assert!(quick.preview && quick.metadata.is_empty());
        // Its top is the picture's grey, not a bar.
        assert!(quick.pixels[(160 + 80) * 4] > 120);

        // Turned a quarter: upright, and the photo's size turns with it.
        let head = camera_head(&jpeg(&padded(0)), [6000, 4000], 6);
        let quick = from_head(&head, Instant::now()).unwrap();
        assert_eq!((quick.width, quick.height, quick.original_size), (107, 160, [4000, 6000]));

        // Already of the photo's shape: taken as it is.
        let whole = RgbaImage::from_pixel(256, 171, Rgba([90, 120, 150, 255]));
        let quick = from_head(&camera_head(&jpeg(&whole), [6000, 4000], 1), Instant::now()).unwrap();
        assert_eq!((quick.width, quick.height), (256, 171));
    }

    /// For a check on real photos: the folder named by
    /// `PHOTO_VIEWER_QUICK_FOLDER`. Prints counts and sizes only.
    #[test]
    #[ignore]
    fn embedded_pictures_of_a_folder() {
        let Some(folder) = std::env::var_os("PHOTO_VIEWER_QUICK_FOLDER") else { return };
        let mut sizes = std::collections::BTreeMap::new();
        let (mut tried, mut none, mut slowest) = (0, 0, 0f64);
        for entry in std::fs::read_dir(folder).unwrap().flatten() {
            let path = entry.path();
            if !worth_trying(&path) || entry.metadata().map_or(0, |m| m.len()) < MIN_BYTES {
                continue;
            }
            tried += 1;
            match embedded(&path) {
                Some(quick) => {
                    *sizes.entry((quick.width, quick.height)).or_insert(0) += 1;
                    slowest = slowest.max(quick.elapsed_ms);
                }
                None => none += 1,
            }
        }
        println!("large JPEGs {tried}, without a picture {none}, slowest {slowest:.1} ms, sizes {sizes:?}");
    }

    #[test]
    fn a_picture_that_does_not_match_the_photo_is_not_used() {
        // Cropped to a square in an editor, the camera's picture kept: what
        // would be cut off is part of the picture, not a bar.
        let stale = RgbaImage::from_pixel(160, 120, Rgba([150, 150, 150, 255]));
        assert!(from_head(&camera_head(&jpeg(&stale), [3000, 3000], 1), Instant::now()).is_none());
        assert!(from_head(&camera_head(&jpeg(&padded(128)), [6000, 4000], 1), Instant::now()).is_none());
        // No picture in the block, or no EXIF block at all.
        assert!(from_head(&[0xFF, 0xD8, 0xFF, 0xDA, 0, 2], Instant::now()).is_none());
        let tiny = RgbaImage::from_pixel(40, 30, Rgba([150, 150, 150, 255]));
        assert!(from_head(&camera_head(&jpeg(&tiny), [4000, 3000], 1), Instant::now()).is_none());
    }
}
