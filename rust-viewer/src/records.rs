//! What the program reads from each photo file, read once per session: the
//! details that filters, the map, the charts and sorting use, and the
//! rating, flag and keywords the file holds. A photo is read again only when
//! it or its sidecar changed size or modification time since.

use crate::filters;
use crate::keywords::KeywordSet;
use crate::review_xmp::{self, FileReview, Storage};
use crate::types::Metadata;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

/// A file's size and modification time, in nanoseconds since 1970
/// (negative before), as the file system keeps it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileStamp {
    size: u64,
    modified: Option<i64>,
}

impl FileStamp {
    /// `None` when there is no such file.
    pub fn of(path: &Path) -> Option<Self> {
        let data = fs::metadata(path).ok()?;
        data.is_file().then(|| Self { size: data.len(), modified: data.modified().ok().and_then(nanoseconds) })
    }
}

fn nanoseconds(time: SystemTime) -> Option<i64> {
    match time.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_nanos()).ok(),
        Err(before) => i64::try_from(before.duration().as_nanos()).ok().map(|n| -n),
    }
}

/// How a photo was when it was read: the photo itself and its XMP sidecar
/// (`None` without one). The details take a sidecar into account for every
/// kind of photo, so a change to it counts for each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp {
    photo: FileStamp,
    sidecar: Option<FileStamp>,
}

impl Stamp {
    /// `None` when the photo cannot be found.
    pub fn of(path: &Path) -> Option<Self> {
        Some(Self { photo: FileStamp::of(path)?, sidecar: FileStamp::of(&review_xmp::sidecar_path(path)) })
    }
}

/// What is kept of a photo besides its details and keywords: how it was
/// when it was read, and the rating and flag its file holds (`None` when
/// files are not read or its format holds none). The file's own rating is
/// kept even while ratings are not written to files, so that switching that
/// on takes them in without reading the files again.
#[derive(Clone, Debug)]
pub struct Known {
    pub stamp: Stamp,
    pub file: Option<FileReview>,
    /// Changed by the program itself (keywords, a position) since it was
    /// read: memory no longer holds what the file held at `stamp`, so the
    /// record is not written to disk. It still answers for the photo, so a
    /// pass before the change reaches the file does not undo it.
    pub edited: bool,
}

/// One photo of a pass, with the stamp it was read with before, if what was
/// read then is still complete.
pub struct Job {
    pub path: PathBuf,
    pub known: Option<Stamp>,
}

pub enum Answer {
    /// The photo is as it was when it was read.
    Unchanged,
    /// What the photo holds now. `file` is the rating, flag and keywords of
    /// its file, when the pass reads files and its format holds them.
    Read { details: Metadata, file: Option<(FileReview, KeywordSet)> },
}

/// A pass's answer for one photo. `stamp` is `None` when the photo could
/// not be found or read: it is not kept, so the next pass tries again.
/// `counted` says the photo was unknown when the pass began, so the pass's
/// progress counts it.
pub struct Found {
    pub path: PathBuf,
    pub stamp: Option<Stamp>,
    pub counted: bool,
    pub answer: Answer,
}

/// Answers every job once, in batches of up to 48 that are sent at least
/// every tenth of a second. The last batch says so, even when there are no
/// jobs. Stops without a last batch when `current` turns false (a newer pass
/// took over) or a batch cannot be sent.
pub fn run(
    jobs: Vec<Job>,
    files: bool,
    current: impl Fn() -> bool,
    mut send: impl FnMut(Vec<Found>, bool) -> bool,
) {
    let total = jobs.len();
    let mut batch = Vec::new();
    let mut sent = Instant::now();
    if total == 0 {
        send(batch, true);
        return;
    }
    for (index, job) in jobs.into_iter().enumerate() {
        if !current() {
            return;
        }
        // The stamp is taken before the photo is read: a photo that changes
        // while it is read keeps the older stamp and is read again.
        let stamp = Stamp::of(&job.path);
        let counted = job.known.is_none();
        let (answer, stamp) = if stamp.is_some() && stamp == job.known {
            (Answer::Unchanged, stamp)
        } else {
            let (answer, complete) = read(&job.path, files);
            (answer, stamp.filter(|_| complete))
        };
        batch.push(Found { path: job.path, stamp, counted, answer });
        let last = index + 1 == total;
        if last || batch.len() >= 48 || sent.elapsed() >= Duration::from_millis(100) {
            if !send(std::mem::take(&mut batch), last) {
                return;
            }
            sent = Instant::now();
        }
    }
}

/// Reads one photo; the flag says every part could be read.
fn read(path: &Path, files: bool) -> (Answer, bool) {
    let mut complete = true;
    let details = match crate::decode::read_metadata_full(path) {
        Ok(details) => kept(details),
        Err(_) => {
            complete = false;
            Metadata::new()
        }
    };
    let file = (files && review_xmp::storage(path) != Storage::LibraryOnly).then(|| {
        review_xmp::read_file_patiently(path).unwrap_or_else(|_| {
            complete = false;
            Default::default()
        })
    });
    (Answer::Read { details, file }, complete)
}

/// The version of what a record holds. Raise it whenever `kept`, the fields a
/// filter can offer (`filters::filterable`, `LIGHTROOM_FACTS`) or the details
/// reader (`decode::read_metadata_full`) change what a record holds: records
/// kept on disk by another version are not used, and their photos are read
/// again.
pub const FORMAT: u32 = 1;

/// The details worth keeping for every photo of the session: the summary
/// fields, and the source tags a filter can offer (short values, no binary
/// data, nothing unique per photo or about how it is rendered). A Lightroom
/// photo's full details are some 25 to 35 KB, most of it editing history;
/// what is kept is a few KB. The information panel reads the full details
/// of the photo it shows.
pub fn kept(details: Metadata) -> Metadata {
    details
        .into_iter()
        .filter(|(key, value)| {
            !key.contains('/')
                || (filters::filterable(key) && value.len() <= 100 && !value.starts_with("Opaque binary"))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("photo-viewer-records-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }
    fn photo(path: &Path) {
        image::RgbImage::from_pixel(8, 8, image::Rgb([90, 120, 150])).save(path).unwrap();
    }
    /// Runs a pass and returns its batches.
    fn pass(jobs: Vec<Job>, files: bool) -> Vec<(Vec<Found>, bool)> {
        let mut batches = Vec::new();
        run(jobs, files, || true, |found, last| {
            batches.push((found, last));
            true
        });
        batches
    }
    fn job(path: &Path, known: Option<Stamp>) -> Job {
        Job { path: path.to_path_buf(), known }
    }

    #[test]
    fn a_pass_reads_unknown_photos_and_only_changed_known_ones() {
        let folder = folder("pass");
        let (a, b) = (folder.join("a.jpg"), folder.join("b.jpg"));
        photo(&a);
        photo(&b);
        let first = pass(vec![job(&a, None), job(&b, None)], true);
        assert_eq!(first.len(), 1, "one batch for two photos");
        let (found, last) = &first[0];
        assert!(*last);
        assert!(found.iter().all(|f| f.counted && f.stamp.is_some()));
        assert!(found.iter().all(|f| matches!(&f.answer, Answer::Read { file: Some(_), .. })));
        let stamp_a = found[0].stamp;
        let stamp_b = found[1].stamp;

        // Back in the folder: nothing is read again.
        let again = pass(vec![job(&a, stamp_a), job(&b, stamp_b)], true);
        assert!(again[0].0.iter().all(|f| matches!(f.answer, Answer::Unchanged) && !f.counted));

        // A changed photo, or a sidecar that appears beside it, is read again.
        image::RgbImage::from_pixel(16, 16, image::Rgb([1, 2, 3])).save(&a).unwrap();
        fs::write(folder.join("b.xmp"), "<x:xmpmeta xmlns:x='adobe:ns:meta/'/>").unwrap();
        let changed = pass(vec![job(&a, stamp_a), job(&b, stamp_b)], true);
        assert!(changed[0].0.iter().all(|f| matches!(f.answer, Answer::Read { .. }) && !f.counted));
        assert_ne!(changed[0].0[0].stamp, stamp_a);
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn a_missing_photo_is_answered_once_and_not_kept() {
        let folder = folder("missing");
        let gone = folder.join("gone.jpg");
        let batches = pass(vec![job(&gone, None)], true);
        assert_eq!(batches.len(), 1);
        let (found, last) = &batches[0];
        assert!(*last);
        assert_eq!(found.len(), 1);
        assert!(found[0].stamp.is_none());
        // A photo that was known and is gone is read (and found missing), not
        // taken as unchanged.
        let photo_path = folder.join("was.jpg");
        photo(&photo_path);
        let stamp = Stamp::of(&photo_path);
        fs::remove_file(&photo_path).unwrap();
        let batches = pass(vec![job(&photo_path, stamp)], true);
        assert!(matches!(batches[0].0[0].answer, Answer::Read { .. }));
        assert!(batches[0].0[0].stamp.is_none());
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn a_pass_without_photos_still_ends_and_a_replaced_pass_stops() {
        let batches = pass(vec![], true);
        assert_eq!(batches.len(), 1);
        assert!(batches[0].0.is_empty() && batches[0].1);

        let folder = folder("replaced");
        let paths: Vec<PathBuf> = (0..3).map(|i| folder.join(format!("{i}.jpg"))).collect();
        paths.iter().for_each(|path| photo(path));
        // A newer pass takes over after the first photo.
        let checks = AtomicUsize::new(0);
        let mut last_sent = false;
        run(
            paths.iter().map(|path| job(path, None)).collect(),
            false,
            || checks.fetch_add(1, Ordering::Relaxed) == 0,
            |_, last| {
                last_sent |= last;
                true
            },
        );
        assert!(!last_sent, "a replaced pass sends no last batch");
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn without_file_reading_only_the_details_are_read() {
        let folder = folder("details");
        let a = folder.join("a.jpg");
        photo(&a);
        let batches = pass(vec![job(&a, None)], false);
        assert!(matches!(&batches[0].0[0].answer, Answer::Read { file: None, .. }));
        // A format without a place for keywords has no file part either.
        let bitmap = folder.join("b.bmp");
        photo(&bitmap);
        let batches = pass(vec![job(&bitmap, None)], true);
        assert!(matches!(&batches[0].0[0].answer, Answer::Read { file: None, .. }));
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn kept_details_leave_out_history_slider_settings_and_long_values() {
        let details = Metadata::from(
            [
                ("camera", "SONY ILCE-7M3"),
                ("description", &"long ".repeat(40)),
                ("EXIF/Photo/LensModel", "FE 24-70mm F2.8 GM II"),
                ("XMP/xmpMM:History/stEvt:when[1]", "2026-06-01T10:00:00"),
                ("XMP/xmpMM:DocumentID", "xmp.did:1234"),
                ("XMP/crs:Exposure2012", "+0.35"),
                ("XMP/crs:HasCrop", "True"),
                ("XMP/crs:Look/crs:Name", "Adobe Color"),
                ("XMP/crs:Look/crs:Parameters/crs:ConvertToGrayscale", "False"),
                ("EXIF/Image/Unknown_0x02BC", &"x".repeat(400)),
                ("EXIF/Thumbnail/JPEGInterchangeFormat", "Opaque binary data (12 bytes)"),
                ("Metadata/ContainerReadStatus", "fine"),
            ]
            .map(|(key, value)| (key.to_string(), value.to_string())),
        );
        let kept = kept(details);
        let keys: Vec<&str> = kept.keys().map(String::as_str).collect();
        assert_eq!(keys, ["EXIF/Photo/LensModel", "XMP/crs:HasCrop", "camera", "description"]);
    }
}
