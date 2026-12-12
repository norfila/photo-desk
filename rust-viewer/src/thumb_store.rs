//! Thumbnails kept on disk, so that a folder seen before shows its real
//! thumbnails at once, also after a restart, and a thumbnail pushed out of
//! memory comes back in a millisecond or two instead of being made again.
//!
//! One file per photo, beside the folder's records:
//! `<store>\<folder hash>\thumbs\<hash of the file name>.thumb`. A file is a
//! small header (the photo's name and the size and time it had when the
//! thumbnail was made, and what the decoder said about it) followed by the
//! picture: a JPEG, or a PNG where the thumbnail has transparency. A
//! thumbnail is used only while the photo's size and time are unchanged; a
//! file that cannot be read costs only time: the thumbnail is made again.

use crate::decode;
use crate::record_store;
use crate::records::FileStamp;
use crate::types::{Decoded, Metadata};
use image::{ExtendedColorType, ImageEncoder, ImageFormat};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime},
};

/// The version of what a thumbnail file holds. Raise it whenever thumbnails
/// come out differently (their size, how a format is decoded) or the
/// decoder puts other details beside them: files of another version are
/// made again.
const FORMAT: u32 = 1;
const QUALITY: u8 = 85;
const FOLDER: &str = "thumbs";
const EXTENSION: &str = "thumb";

#[derive(Serialize, Deserialize)]
struct Header {
    format: u32,
    /// The photo's file name, to tell two names with one hash apart.
    name: String,
    stamp: FileStamp,
    /// For a RAW photo, whether a sensor development was allowed.
    develop: Option<bool>,
    width: u32,
    height: u32,
    original: [u32; 2],
    preview: bool,
    kind: String,
    png: bool,
    metadata: Metadata,
}

/// What a thumbnail is made from: the photo's size and time, and for RAW
/// whether a sensor development was allowed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    stamp: FileStamp,
    develop: Option<bool>,
}

/// The key of `photo` as it is now. Taken before decoding, so that a photo
/// that changes meanwhile, or a setting changed meanwhile, is not kept with
/// the newer key.
pub fn key(photo: &Path) -> Option<Key> {
    Some(Key { stamp: FileStamp::of(photo)?, develop: develop(photo) })
}

/// The kept thumbnail of `photo`, if there is one for the photo as it is now.
pub fn load(store: &Path, photo: &Path) -> Option<Decoded> {
    let started = Instant::now();
    let now = key(photo)?;
    let bytes = fs::read(file_of(store, photo)?).ok()?;
    let length = u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?) as usize;
    let header: Header = serde_json::from_slice(bytes.get(4..4 + length)?).ok()?;
    let name = photo.file_name()?.to_str()?;
    if header.format != FORMAT
        || header.stamp != now.stamp
        || header.develop != now.develop
        || !header.name.eq_ignore_ascii_case(name)
    {
        return None;
    }
    let format = if header.png { ImageFormat::Png } else { ImageFormat::Jpeg };
    let picture = image::load_from_memory_with_format(&bytes[4 + length..], format).ok()?.into_rgba8();
    if picture.dimensions() != (header.width, header.height) {
        return None;
    }
    let pixels = picture.into_raw();
    let histogram = decode::sample_histogram(&pixels, header.width as usize, header.height as usize);
    // The access time and read-only change without the photo changing.
    let mut metadata = header.metadata;
    decode::refresh_file_fields(photo, &fs::metadata(photo).ok()?, &mut metadata);
    Some(Decoded {
        pixels: Arc::from(pixels),
        width: header.width,
        height: header.height,
        original_size: header.original,
        metadata,
        histogram,
        preview: header.preview,
        frames: Vec::new(),
        elapsed_ms: started.elapsed().as_secs_f64() * 1000.,
        format: header.kind,
    })
}

/// Keeps a thumbnail just made of `photo`, which had `made` before it was
/// decoded. Animations are not kept.
pub fn save(store: &Path, photo: &Path, made: Key, data: &Decoded) -> io::Result<()> {
    let (width, height) = (data.width, data.height);
    if !data.frames.is_empty() || data.pixels.len() != width as usize * height as usize * 4 {
        return Ok(());
    }
    let (Some(file), Some(name)) = (file_of(store, photo), photo.file_name().and_then(|name| name.to_str())) else {
        return Ok(());
    };
    let png = data.pixels.chunks_exact(4).any(|pixel| pixel[3] < 255);
    let mut picture = Vec::new();
    if png {
        image::codecs::png::PngEncoder::new(&mut picture)
            .write_image(&data.pixels, width, height, ExtendedColorType::Rgba8)
            .map_err(io::Error::other)?;
    } else {
        let rgb: Vec<u8> = data.pixels.chunks_exact(4).flat_map(|pixel| [pixel[0], pixel[1], pixel[2]]).collect();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut picture, QUALITY)
            .encode(&rgb, width, height, ExtendedColorType::Rgb8)
            .map_err(io::Error::other)?;
    }
    let header = Header {
        format: FORMAT,
        name: name.to_owned(),
        stamp: made.stamp,
        develop: made.develop,
        width,
        height,
        original: data.original_size,
        preview: data.preview,
        kind: data.format.clone(),
        png,
        metadata: data.metadata.clone(),
    };
    let header = serde_json::to_vec(&header).map_err(io::Error::other)?;
    let mut bytes = Vec::with_capacity(4 + header.len() + picture.len());
    bytes.extend_from_slice(&(header.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&header);
    bytes.extend_from_slice(&picture);
    write_replacing(&file, &bytes)
}

/// Deletes the thumbnails of photos no longer in `folder`, given its file
/// names (`None` when it could not be listed: then nothing is deleted), and
/// files left half written by a program that was closed meanwhile.
pub fn prune(store: &Path, folder: &Path, present: Option<&HashSet<OsString>>) {
    let Some(present) = present else {
        return;
    };
    let Ok(entries) = fs::read_dir(record_store::folder_dir(store, folder).join(FOLDER)) else {
        return;
    };
    let wanted: HashSet<String> =
        present.iter().filter_map(|name| Some(thumb_name(name.to_str()?))).collect();
    let old = SystemTime::now() - Duration::from_secs(3600);
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let gone = if name.ends_with(".tmp") {
            entry.metadata().and_then(|data| data.modified()).is_ok_and(|modified| modified < old)
        } else {
            !wanted.contains(&name)
        };
        if gone {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn file_of(store: &Path, photo: &Path) -> Option<PathBuf> {
    let folder = photo.parent().filter(|folder| !folder.as_os_str().is_empty())?;
    let name = photo.file_name()?.to_str()?;
    Some(record_store::folder_dir(store, folder).join(FOLDER).join(thumb_name(name)))
}

/// A photo's thumbnail file name: the hash of its name in lower case, so
/// that names of any length or character fit.
fn thumb_name(photo_name: &str) -> String {
    format!("{:016x}.{EXTENSION}", record_store::hash(&photo_name.to_lowercase()))
}

fn develop(photo: &Path) -> Option<bool> {
    decode::is_raw(photo).then(|| decode::RAW_DEVELOP.load(Ordering::Relaxed))
}

/// Writes beside the file and puts it in place at once. Without flushing to
/// the disk: a thumbnail lost to a power cut is only made again.
fn write_replacing(file: &Path, bytes: &[u8]) -> io::Result<()> {
    static UNIQUE: AtomicU64 = AtomicU64::new(0);
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent)?;
    }
    let temporary = file.with_extension(format!(
        "{}-{}.tmp",
        std::process::id(),
        UNIQUE.fetch_add(1, Ordering::Relaxed)
    ));
    let result = fs::write(&temporary, bytes).and_then(|()| fs::rename(&temporary, file));
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("photo-viewer-thumbs-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("photos")).unwrap();
        folder
    }
    fn thumbnail(width: u32, height: u32, alpha: u8) -> Decoded {
        // A smooth picture, as thumbnails are.
        let pixels: Vec<u8> =
            (0..width * height).flat_map(|i| [(i % width * 4) as u8, (i / width * 6) as u8, 200, alpha]).collect();
        Decoded {
            histogram: decode::sample_histogram(&pixels, width as usize, height as usize),
            pixels: Arc::from(pixels),
            width,
            height,
            original_size: [width * 10, height * 10],
            metadata: Metadata::from([("camera".into(), "Sony".into())]),
            preview: true,
            frames: Vec::new(),
            elapsed_ms: 40.,
            format: "JPEG".into(),
        }
    }

    #[test]
    fn a_thumbnail_comes_back_while_its_photo_is_unchanged() {
        let root = folder("round-trip");
        let (store, photo) = (root.join("store"), root.join("photos").join("a.jpg"));
        image::RgbImage::from_pixel(8, 8, image::Rgb([1, 2, 3])).save(&photo).unwrap();
        let made = thumbnail(48, 32, 255);
        save(&store, &photo, key(&photo).unwrap(), &made).unwrap();
        let kept = load(&store, &photo).expect("kept");
        assert_eq!((kept.width, kept.height, kept.original_size), (48, 32, [480, 320]));
        assert!(kept.preview);
        assert_eq!(kept.format, "JPEG");
        assert_eq!(kept.metadata.get("camera").map(String::as_str), Some("Sony"));
        // What the file system says is read now, not kept.
        assert_eq!(kept.metadata.get("file_name").map(String::as_str), Some("a.jpg"));
        assert!(kept.metadata.contains_key("file_accessed_at") && kept.metadata.contains_key("read_only"));
        // JPEG is close, not exact.
        let difference: u32 = kept.pixels.iter().zip(made.pixels.iter()).map(|(a, b)| u32::from(a.abs_diff(*b))).sum();
        assert!(difference / (48 * 32 * 4) <= 3, "the picture is the thumbnail's");

        // The photo changes: the thumbnail is not used. (Each change gives
        // the photo another size: file times move in steps of a few
        // milliseconds, too coarse for two writes in a row.)
        let noisy = |size: u32| image::RgbImage::from_fn(size, size, |x, y| image::Rgb([(x * 37 + y * 11) as u8, (x * y) as u8, 7]));
        noisy(32).save(&photo).unwrap();
        assert!(load(&store, &photo).is_none());
        // Made from an older state of the photo: not used either.
        let before = key(&photo).unwrap();
        noisy(64).save(&photo).unwrap();
        save(&store, &photo, before, &made).unwrap();
        assert!(load(&store, &photo).is_none());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_raw_thumbnail_of_the_other_develop_setting_or_another_version_is_not_used() {
        let root = folder("key");
        let (store, photo) = (root.join("store"), root.join("photos").join("a.arw"));
        fs::write(&photo, b"raw").unwrap();
        let now = key(&photo).unwrap();
        assert!(now.develop.is_some(), "a RAW photo's key holds the setting");
        let other = Key { develop: now.develop.map(|develop| !develop), ..now };
        save(&store, &photo, other, &thumbnail(8, 8, 255)).unwrap();
        assert!(load(&store, &photo).is_none(), "made with the other setting");
        save(&store, &photo, now, &thumbnail(8, 8, 255)).unwrap();
        assert!(load(&store, &photo).is_some());
        let file = file_of(&store, &photo).unwrap();
        let older = String::from_utf8_lossy(&fs::read(&file).unwrap()).replacen("\"format\":1,", "\"format\":0,", 1);
        fs::write(&file, older.as_bytes()).unwrap();
        assert!(load(&store, &photo).is_none(), "another version");
        assert_eq!(key(&root.join("photos").join("a.jpg")), None, "no such photo");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn transparency_is_kept_and_a_damaged_file_is_not_used() {
        let root = folder("alpha");
        let (store, photo) = (root.join("store"), root.join("photos").join("logo.png"));
        image::RgbaImage::from_pixel(8, 8, image::Rgba([1, 2, 3, 0])).save(&photo).unwrap();
        let made = thumbnail(20, 10, 100);
        save(&store, &photo, key(&photo).unwrap(), &made).unwrap();
        let kept = load(&store, &photo).expect("kept");
        assert_eq!(kept.pixels, made.pixels, "PNG keeps every pixel");

        let file = file_of(&store, &photo).unwrap();
        let mut bytes = fs::read(&file).unwrap();
        bytes.truncate(bytes.len() - 20);
        fs::write(&file, &bytes).unwrap();
        assert!(load(&store, &photo).is_none(), "cut short");
        fs::write(&file, b"\xff\xff\xff\x7fnot a thumbnail").unwrap();
        assert!(load(&store, &photo).is_none(), "nonsense");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn thumbnails_of_gone_photos_are_deleted_unless_the_folder_cannot_be_listed() {
        let root = folder("prune");
        let (store, photos) = (root.join("store"), root.join("photos"));
        let (a, b) = (photos.join("a.jpg"), photos.join("B.jpg"));
        for photo in [&a, &b] {
            image::RgbImage::from_pixel(8, 8, image::Rgb([1, 2, 3])).save(photo).unwrap();
            save(&store, photo, key(photo).unwrap(), &thumbnail(8, 8, 255)).unwrap();
        }
        let names = |list: &[&str]| -> HashSet<OsString> { list.iter().map(OsString::from).collect() };
        prune(&store, &photos, None);
        assert!(load(&store, &a).is_some() && load(&store, &b).is_some(), "not listed: all stay");
        prune(&store, &photos, Some(&names(&["a.jpg", "b.jpg", "notes.txt"])));
        assert!(load(&store, &a).is_some() && load(&store, &b).is_some(), "names compare in any case");
        prune(&store, &photos, Some(&names(&["a.jpg"])));
        assert!(load(&store, &a).is_some());
        assert!(!file_of(&store, &b).unwrap().exists(), "the gone photo's thumbnail is deleted");
        let _ = fs::remove_dir_all(root);
    }
}
