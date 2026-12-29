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
use crate::library;
use crate::record_store;
use crate::records::FileStamp;
use crate::types::{Decoded, Metadata};
use image::{ExtendedColorType, ImageEncoder, ImageFormat};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    ffi::OsString,
    fs,
    io::{self, Read},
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
const FORMAT: u32 = 2;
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
    if !header.fits(photo, &now) {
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

/// After the program itself wrote into `photo` (a rating, keywords or a
/// position), which changes its size and time but not its picture: the
/// thumbnail kept for the photo as it was before (`before`) is kept for the
/// photo as it is now, with its details read again. True when there was
/// one to keep. A thumbnail made meanwhile from the new photo is left alone.
pub fn restamp(store: &Path, photo: &Path, before: Key) -> bool {
    let Some(now) = key(photo).filter(|now| *now != before) else {
        return false;
    };
    let Some(file) = file_of(store, photo) else {
        return false;
    };
    let Ok(bytes) = fs::read(&file) else {
        return false;
    };
    let parts = || -> Option<(Header, &[u8])> {
        let length = u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?) as usize;
        Some((serde_json::from_slice(bytes.get(4..4 + length)?).ok()?, bytes.get(4 + length..)?))
    };
    let Some((mut header, picture)) = parts().filter(|(header, _)| header.fits(photo, &before)) else {
        return false;
    };
    let Some(details) = decode::details_after_write(photo, &header.metadata) else {
        return false;
    };
    header.stamp = now.stamp;
    header.metadata = details;
    let Ok(header) = serde_json::to_vec(&header) else {
        return false;
    };
    let mut rewritten = Vec::with_capacity(4 + header.len() + picture.len());
    rewritten.extend_from_slice(&(header.len() as u32).to_le_bytes());
    rewritten.extend_from_slice(&header);
    rewritten.extend_from_slice(picture);
    write_replacing(&file, &rewritten).is_ok()
}

/// Whether `photo` has a kept thumbnail for the photo as it is now. Reads
/// only the file's header, not the picture: for checking many photos
/// quickly. (A picture damaged behind a sound header is found on loading,
/// and the thumbnail is then made again.)
pub fn is_current(store: &Path, photo: &Path) -> bool {
    let header = || -> Option<Header> {
        let mut file = fs::File::open(file_of(store, photo)?).ok()?;
        let mut length = [0; 4];
        file.read_exact(&mut length).ok()?;
        let mut header = vec![0; u32::from_le_bytes(length) as usize];
        file.read_exact(&mut header).ok()?;
        serde_json::from_slice(&header).ok()
    };
    key(photo).is_some_and(|now| header().is_some_and(|header| header.fits(photo, &now)))
}

impl Header {
    /// Made by this version, of `photo` as `now` says it is.
    fn fits(&self, photo: &Path, now: &Key) -> bool {
        let name = photo.file_name().and_then(|name| name.to_str());
        self.format == FORMAT
            && self.stamp == now.stamp
            && self.develop == now.develop
            && name.is_some_and(|name| library::same_place(&self.name, name))
    }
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

/// Where `photo`'s thumbnail is kept; `None` for a name it keeps none for.
pub(crate) fn file_of(store: &Path, photo: &Path) -> Option<PathBuf> {
    let folder = photo.parent().filter(|folder| !folder.as_os_str().is_empty())?;
    let name = photo.file_name()?.to_str()?;
    Some(record_store::folder_dir(store, folder).join(FOLDER).join(thumb_name(name)))
}

/// A photo's thumbnail file name: the hash of its name (on Windows in lower
/// case), so that names of any length or character fit.
fn thumb_name(photo_name: &str) -> String {
    format!("{:016x}.{EXTENSION}", record_store::hash(&library::compared(photo_name)))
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
        let folder = std::env::temp_dir().join(format!("photo-desk-thumbs-{name}-{}", std::process::id()));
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
        assert!(is_current(&store, &photo));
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
        assert!(load(&store, &photo).is_none() && !is_current(&store, &photo));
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
        let older = String::from_utf8_lossy(&fs::read(&file).unwrap()).replacen(&format!("\"format\":{FORMAT},"), "\"format\":0,", 1);
        fs::write(&file, older.as_bytes()).unwrap();
        assert!(load(&store, &photo).is_none() && !is_current(&store, &photo), "another version");
        assert_eq!(key(&root.join("photos").join("a.jpg")), None, "no such photo");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_rating_written_by_the_program_keeps_the_thumbnail() {
        let root = folder("restamp");
        let (store, photo) = (root.join("store"), root.join("photos").join("a.jpg"));
        image::RgbImage::from_fn(64, 48, |x, y| image::Rgb([(x * 3) as u8, (y * 5) as u8, 90])).save(&photo).unwrap();
        let before = key(&photo).unwrap();
        let mut made = thumbnail(48, 36, 255);
        made.metadata.insert("bit_depth".into(), "8-bit".into());
        save(&store, &photo, before, &made).unwrap();
        let size_before = load(&store, &photo).unwrap().metadata["file_bytes"].clone();

        crate::review_xmp::write_review(&photo, 4, "pick").unwrap();
        assert!(load(&store, &photo).is_none(), "the photo changed");
        assert!(restamp(&store, &photo, before));
        let kept = load(&store, &photo).expect("kept for the photo as it is now");
        assert_eq!((kept.width, kept.height), (48, 36));
        assert_ne!(kept.metadata["file_bytes"], size_before, "the new size");
        assert_eq!(kept.metadata.get("bit_depth").map(String::as_str), Some("8-bit"), "what decoding found stays");
        assert!(!kept.metadata.contains_key("camera"), "what the file holds is read from it");
        // Only once, and not over a thumbnail of the new photo.
        assert!(!restamp(&store, &photo, before));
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
        let listed = if cfg!(windows) { ["a.jpg", "b.jpg", "notes.txt"] } else { ["a.jpg", "B.jpg", "notes.txt"] };
        prune(&store, &photos, Some(&names(&listed)));
        assert!(load(&store, &a).is_some() && load(&store, &b).is_some(), "on Windows names compare in any case");
        prune(&store, &photos, Some(&names(&["a.jpg"])));
        assert!(load(&store, &a).is_some());
        assert!(!file_of(&store, &b).unwrap().exists(), "the gone photo's thumbnail is deleted");
        let _ = fs::remove_dir_all(root);
    }
}
