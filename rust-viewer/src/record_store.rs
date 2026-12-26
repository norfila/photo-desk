//! The photo records kept on disk, so that a folder seen before has its
//! details, ratings and keywords at once, also after a restart.
//!
//! One file per photo folder, `<settings folder>\store\<hash of the folder's
//! path>\records.json.gz`: compressed JSON that names the folder and the
//! record version (`records::FORMAT`). What the program holds in memory is
//! the truth. A file is a copy of one folder's records: taken in when the
//! folder is first shown in a session, and written after a pass read
//! something new and when the program closes. Every record carries the stamp
//! its photo was read with, so a photo changed since is read again whatever
//! the file says. A file that cannot be read or written costs only time:
//! its photos are read from the files instead.

use crate::keywords::{self, KeywordSet};
use crate::records::{self, Stamp};
use crate::review_xmp::FileReview;
use crate::types::Metadata;
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    collections::{BTreeMap, HashSet},
    ffi::{OsStr, OsString},
    fs, io,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
};

const FILE_NAME: &str = "records.json.gz";

#[derive(Serialize, Deserialize)]
struct Document<'a> {
    format: u32,
    folder: Cow<'a, str>,
    /// By file name.
    photos: BTreeMap<Cow<'a, str>, Photo<'a>>,
}

/// One photo: borrowed when written, owned when read.
#[derive(Serialize, Deserialize)]
struct Photo<'a> {
    stamp: Stamp,
    details: Cow<'a, Metadata>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    file: Option<FilePart<'a>>,
}

/// The rating, flag and keywords the photo's file holds.
#[derive(Serialize, Deserialize)]
struct FilePart<'a> {
    rating: Option<u8>,
    flag: Option<Cow<'a, str>>,
    keywords: Cow<'a, [keywords::Path]>,
}

/// A record taken from disk, for the maps in memory.
pub struct Stored {
    pub path: PathBuf,
    pub stamp: Stamp,
    pub details: Metadata,
    pub file: Option<(FileReview, KeywordSet)>,
}

/// A record in memory, to be written.
pub struct Record<'a> {
    pub path: &'a Path,
    pub stamp: &'a Stamp,
    pub details: &'a Metadata,
    pub file: Option<(&'a FileReview, &'a KeywordSet)>,
}

/// The records kept for each folder of `photos` that is not in `known`, in
/// the order the folders first appear. A folder without a file comes with
/// none: it counts as taken in all the same. The thumbnails of photos no
/// longer in such a folder are deleted on the way.
pub fn load_folders(store: &Path, photos: &[PathBuf], known: &HashSet<PathBuf>) -> Vec<(PathBuf, Vec<Stored>)> {
    let mut seen = HashSet::new();
    photos
        .iter()
        .filter_map(|photo| photo.parent())
        .filter(|folder| !folder.as_os_str().is_empty() && !known.contains(*folder) && seen.insert(*folder))
        .map(|folder| {
            let present = listing(folder);
            crate::thumb_store::prune(store, folder, present.as_ref());
            (folder.to_path_buf(), load_listed(store, folder, present.as_ref()))
        })
        .collect()
}

/// The names in a folder; `None` when it cannot be listed.
fn listing(folder: &Path) -> Option<HashSet<OsString>> {
    fs::read_dir(folder).ok().map(|entries| entries.filter_map(|entry| Some(entry.ok()?.file_name())).collect())
}

/// The records kept for `folder`, without those of photos that are no longer
/// in it. None when there is no file, or it cannot be read, or it holds
/// another version or another folder. When the folder cannot be listed every
/// record stays: its drive may only be unplugged.
pub fn load(store: &Path, folder: &Path) -> Vec<Stored> {
    load_listed(store, folder, listing(folder).as_ref())
}

fn load_listed(store: &Path, folder: &Path, present: Option<&HashSet<OsString>>) -> Vec<Stored> {
    let Some(document) = read(&file_of(store, folder)) else {
        return Vec::new();
    };
    if document.format != records::FORMAT || key(Path::new(document.folder.as_ref())) != key(folder) {
        return Vec::new();
    }
    document
        .photos
        .into_iter()
        .filter_map(|(name, photo)| {
            let name = OsStr::new(name.as_ref());
            // A name is one file's name, never a way out of the folder.
            if Path::new(name).file_name() != Some(name) || present.is_some_and(|present| !present.contains(name)) {
                return None;
            }
            let path = folder.join(name);
            let mut details = photo.details.into_owned();
            // The path as the folder is reached now, whatever its case.
            if let Some(text) = details.get_mut("path") {
                *text = path.to_string_lossy().into_owned();
            }
            let file = photo.file.map(|part| {
                let review = FileReview {
                    rating: part.rating.filter(|rating| *rating <= 5),
                    flag: part.flag.and_then(|name| ["pick", "reject", "none"].into_iter().find(|flag| *flag == name)),
                };
                (review, KeywordSet::from_paths(part.keywords.into_owned()))
            });
            Some(Stored { path, stamp: photo.stamp, details, file })
        })
        .collect()
}

fn read(file: &Path) -> Option<Document<'static>> {
    let mut json = Vec::new();
    GzDecoder::new(io::BufReader::new(fs::File::open(file).ok()?)).read_to_end(&mut json).ok()?;
    serde_json::from_slice(&json).ok()
}

/// One folder's records as text, ready to be written. Made where the records
/// are, without copying them; compressing and writing take longer and are
/// left to the `Writer`.
pub struct Snapshot {
    file: PathBuf,
    json: Vec<u8>,
}

pub fn snapshot<'a>(store: &Path, folder: &Path, records: impl IntoIterator<Item = Record<'a>>) -> Option<Snapshot> {
    let photos = records
        .into_iter()
        .filter_map(|record| {
            let photo = Photo {
                stamp: *record.stamp,
                details: Cow::Borrowed(record.details),
                file: record.file.map(|(review, keywords)| FilePart {
                    rating: review.rating,
                    flag: review.flag.map(Cow::Borrowed),
                    keywords: Cow::Borrowed(keywords.paths()),
                }),
            };
            Some((Cow::Borrowed(record.path.file_name()?.to_str()?), photo))
        })
        .collect();
    let document = Document { format: records::FORMAT, folder: folder.to_string_lossy(), photos };
    let json = serde_json::to_vec(&document).ok()?;
    Some(Snapshot { file: file_of(store, folder), json })
}

impl Snapshot {
    /// Compresses it and puts it in place of the folder's file at once, so a
    /// reader finds the old file or the new one, never a part.
    pub fn write(self) -> io::Result<()> {
        let mut packed = GzEncoder::new(Vec::with_capacity(self.json.len() / 4), Compression::fast());
        packed.write_all(&self.json)?;
        crate::library::atomic_write(&self.file, &packed.finish()?)
    }
}

/// Writes snapshots one after another, in the order they come, on a thread
/// of its own: a folder written twice ends with its newer records.
pub struct Writer {
    sender: Option<mpsc::Sender<Snapshot>>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Writer {
    pub fn start() -> Self {
        let (sender, receiver) = mpsc::channel::<Snapshot>();
        let thread = thread::Builder::new()
            .name("photo-record-writer".into())
            .spawn(move || {
                for snapshot in receiver {
                    let _ = snapshot.write();
                }
            })
            .ok();
        Self { sender: thread.is_some().then_some(sender), thread }
    }
    pub fn send(&self, snapshot: Snapshot) {
        if let Some(sender) = &self.sender {
            let _ = sender.send(snapshot);
        }
    }
    /// Waits until everything sent is written.
    pub fn finish(mut self) {
        self.sender = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Where a folder's records are kept.
pub fn file_of(store: &Path, folder: &Path) -> PathBuf {
    folder_dir(store, folder).join(FILE_NAME)
}

/// Where everything kept for a photo folder is: its records and thumbnails.
pub fn folder_dir(store: &Path, folder: &Path) -> PathBuf {
    store.join(format!("{:016x}", hash(&key(folder))))
}

/// A folder's path as paths are compared: absolute and without a slash at the
/// end; on Windows in lower case and with backslashes.
pub(crate) fn key(folder: &Path) -> String {
    let absolute = std::path::absolute(folder).unwrap_or_else(|_| folder.to_path_buf());
    let text = absolute.to_string_lossy();
    #[cfg(windows)]
    let text = text.replace('/', "\\");
    crate::library::compared(text.trim_end_matches(std::path::MAIN_SEPARATOR)).into_owned()
}

/// FNV-1a: the same on every build, which the standard library's hasher does
/// not promise.
pub(crate) fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("photo-desk-store-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("photos")).unwrap();
        folder
    }
    fn photo(path: &Path) -> Stamp {
        image::RgbImage::from_pixel(8, 8, image::Rgb([90, 120, 150])).save(path).unwrap();
        Stamp::of(path).unwrap()
    }
    fn details(path: &Path, camera: &str) -> Metadata {
        Metadata::from([("path".into(), path.to_string_lossy().into_owned()), ("camera".into(), camera.into())])
    }
    fn save(store: &Path, folder: &Path, records: Vec<Record>) {
        snapshot(store, folder, records).unwrap().write().unwrap();
    }

    #[test]
    fn records_come_back_as_they_were_written() {
        let root = folder("round-trip");
        let (store, photos) = (root.join("store"), root.join("photos"));
        let (a, b) = (photos.join("a.jpg"), photos.join("b.jpg"));
        let (stamp_a, stamp_b) = (photo(&a), photo(&b));
        let (details_a, details_b) = (details(&a, "Sony"), details(&b, "Fuji"));
        let review = FileReview { rating: Some(4), flag: Some("pick") };
        let keywords = KeywordSet::from_paths([vec!["Bauwerk".to_owned(), "Turm".to_owned()]]);
        save(
            &store,
            &photos,
            vec![
                Record { path: &a, stamp: &stamp_a, details: &details_a, file: Some((&review, &keywords)) },
                Record { path: &b, stamp: &stamp_b, details: &details_b, file: None },
            ],
        );
        assert!(file_of(&store, &photos).exists());

        let loaded = load_folders(&store, &[a.clone(), b.clone()], &HashSet::new());
        assert_eq!(loaded.len(), 1, "one folder");
        let (folder, records) = &loaded[0];
        assert_eq!(folder, &photos);
        let first = records.iter().find(|r| r.path == a).unwrap();
        assert_eq!(first.stamp, stamp_a);
        assert_eq!(first.details, details_a);
        let (read_review, read_keywords) = first.file.as_ref().unwrap();
        assert_eq!(read_review, &review);
        // The parent is not added: the set is as the file listed it.
        assert_eq!(read_keywords, &keywords);
        assert!(records.iter().find(|r| r.path == b).unwrap().file.is_none());

        // A folder taken in before is not loaded again.
        assert!(load_folders(&store, &[a], &HashSet::from([photos])).is_empty());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn records_of_gone_photos_are_dropped_unless_the_folder_cannot_be_listed() {
        let root = folder("gone");
        let (store, photos) = (root.join("store"), root.join("photos"));
        let (a, b) = (photos.join("a.jpg"), photos.join("b.jpg"));
        let (stamp_a, stamp_b) = (photo(&a), photo(&b));
        let (details_a, details_b) = (details(&a, "Sony"), details(&b, "Fuji"));
        let both = || {
            vec![
                Record { path: &a, stamp: &stamp_a, details: &details_a, file: None },
                Record { path: &b, stamp: &stamp_b, details: &details_b, file: None },
            ]
        };
        save(&store, &photos, both());
        fs::remove_file(&b).unwrap();
        let loaded = load(&store, &photos);
        assert_eq!(loaded.iter().map(|r| r.path.clone()).collect::<Vec<_>>(), vec![a.clone()]);

        // The whole folder away, as on an unplugged drive: nothing is dropped.
        save(&store, &photos, both());
        let away = root.join("away");
        fs::rename(&photos, &away).unwrap();
        assert_eq!(load(&store, &photos).len(), 2);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_file_of_another_version_or_folder_or_damaged_is_not_used() {
        let root = folder("other");
        let (store, photos) = (root.join("store"), root.join("photos"));
        let a = photos.join("a.jpg");
        let stamp = photo(&a);
        let details = details(&a, "Sony");
        let record = || vec![Record { path: &a, stamp: &stamp, details: &details, file: None }];
        let file = file_of(&store, &photos);
        let rewrite = |change: &dyn Fn(&mut serde_json::Value)| {
            save(&store, &photos, record());
            let mut json = Vec::new();
            GzDecoder::new(fs::File::open(&file).unwrap()).read_to_end(&mut json).unwrap();
            let mut value: serde_json::Value = serde_json::from_slice(&json).unwrap();
            change(&mut value);
            let mut packed = GzEncoder::new(Vec::new(), Compression::fast());
            packed.write_all(&serde_json::to_vec(&value).unwrap()).unwrap();
            fs::write(&file, packed.finish().unwrap()).unwrap();
        };
        rewrite(&|_| {});
        assert_eq!(load(&store, &photos).len(), 1, "as written");
        rewrite(&|value| value["format"] = (records::FORMAT + 1).into());
        assert!(load(&store, &photos).is_empty(), "another version");
        rewrite(&|value| value["folder"] = "C:\\Somewhere\\else".into());
        assert!(load(&store, &photos).is_empty(), "another folder");
        for away in ["../a.jpg", "/a.jpg", if cfg!(windows) { "..\\a.jpg" } else { ".." }] {
            rewrite(&|value| value["photos"][away] = value["photos"]["a.jpg"].clone());
            assert_eq!(load(&store, &photos).len(), 1, "a name that leaves the folder is ignored");
        }
        fs::write(&file, b"not compressed").unwrap();
        assert!(load(&store, &photos).is_empty(), "damaged");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_folder_has_one_file_whatever_the_case_or_separator() {
        let store = Path::new("store");
        if cfg!(windows) {
            let file = file_of(store, Path::new("D:\\Photos\\Camera"));
            assert_eq!(file, file_of(store, Path::new("d:/photos/CAMERA/")));
            assert_ne!(file, file_of(store, Path::new("D:\\Photos\\Camera 2")));
        } else {
            // Here two folders can differ in nothing but their capitals.
            let file = file_of(store, Path::new("/media/Photos/Camera"));
            assert_eq!(file, file_of(store, Path::new("/media/Photos/Camera/")));
            assert_ne!(file, file_of(store, Path::new("/media/photos/CAMERA")));
            assert_ne!(file, file_of(store, Path::new("/media/Photos/Camera 2")));
        }
        // The hash is fixed: files written by an earlier build are found.
        assert_eq!(hash("d:\\photos\\camera"), 0xd81b_0d00_eef7_2953);
    }
}
