//! Housekeeping for the store, the folder where what was read from photos
//! is kept on disk (see `record_store` and `thumb_store`): how much it
//! holds, keeping it under a limit, and deleting what was kept for folders.
//!
//! The unit is one photo folder's directory, `<store>\<folder hash>`, with
//! its records and thumbnails. Each holds a `folder.txt` naming the folder,
//! written whenever the folder is opened, so that its modified time says
//! when the folder was last used: trimming goes by that. A directory from
//! before there was such a file is named by its records file and dated by
//! its newest file. Other threads write into the store all the while: a
//! directory deleted here may come back a moment later, and a file in use
//! stays where it is. Neither is an error; it only frees less.

use crate::record_store;
use flate2::read::GzDecoder;
use serde::Deserialize;
use std::{
    collections::HashSet,
    ffi::{OsStr, OsString},
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

/// The store's limit: 1 GB as Windows counts it.
pub const LIMIT: u64 = 1 << 30;
/// How far the background preparer may fill the store (leaves room for
/// browsing). The same as where trimming brings the store down to, so that
/// preparing alone never makes the store trim.
pub const PREPARE_UP_TO: u64 = target(LIMIT);

/// Names the folder a directory keeps data for; its modified time is when
/// the folder was last used.
const MARK: &str = "folder.txt";
/// The records file `record_store` writes, which names its folder too.
const RECORDS: &str = "records.json.gz";
/// How far a use moves the time on at least, so that two uses within one
/// tick of the clock still come in order.
const STEP: Duration = Duration::from_millis(1);

/// Where trimming brings the store down to: nine tenths of the limit, so
/// that the next write does not make it trim again.
const fn target(limit: u64) -> u64 {
    limit / 10 * 9
}

/// Records that `folder` was just used (opened in the app): writes `<folder
/// dir>/folder.txt` holding the folder's path, so its modified time is the
/// last use. Creates the directory. The time moves forward on every call,
/// also on two calls within one tick of the clock.
pub fn mark_used(store: &Path, folder: &Path) -> io::Result<()> {
    let dir = record_store::folder_dir(store, folder);
    let file = dir.join(MARK);
    let previous = fs::metadata(&file).and_then(|data| data.modified()).ok();
    let path = folder.to_string_lossy();
    // Rewritten only when it names the folder otherwise, which is rare: a
    // reader that finds it half written only falls back to the records.
    if fs::read_to_string(&file).ok().as_deref() != Some(path.as_ref()) {
        fs::create_dir_all(&dir)?;
        fs::write(&file, path.as_bytes())?;
    }
    let now = SystemTime::now();
    let time = previous.and_then(|previous| previous.checked_add(STEP)).map_or(now, |next| now.max(next));
    fs::File::options().write(true).open(&file)?.set_modified(time)
}

/// The same, but only when there is no `folder.txt` yet (the background
/// preparer stored something for a folder nobody opened): does not make it
/// count as recently used. A new `folder.txt` is dated 1970, as never used,
/// so that trimming takes such a folder before any folder that was opened.
pub fn mark_known(store: &Path, folder: &Path) -> io::Result<()> {
    let dir = record_store::folder_dir(store, folder);
    fs::create_dir_all(&dir)?;
    // Made only if missing, in one step: a use marked meanwhile stays.
    let mut file = match fs::File::options().write(true).create_new(true).open(dir.join(MARK)) {
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Ok(()),
        opened => opened?,
    };
    file.write_all(folder.to_string_lossy().as_bytes())?;
    file.set_modified(SystemTime::UNIX_EPOCH)
}

/// What is kept for one photo folder.
#[derive(Clone, Debug)]
pub struct FolderUsage {
    /// Its directory, `<store>\<folder hash>`.
    pub dir: PathBuf,
    /// The photo folder, as its `folder.txt` or its records name it; `None`
    /// when neither does.
    pub folder: Option<PathBuf>,
    /// The size of every file in the directory.
    pub bytes: u64,
    /// When the folder was last used: the modified time of its `folder.txt`,
    /// or without one that of its newest file; 1970 when it has no files.
    pub used: SystemTime,
}

/// What the store holds.
#[derive(Clone, Debug)]
pub struct Usage {
    /// Every file in the store, also those outside the folder directories.
    pub bytes: u64,
    /// Each folder directory, in no particular order.
    pub folders: Vec<FolderUsage>,
}

/// Everything in the store, per folder directory. One walk: sizes and times
/// come from the directory listings, and a records file is opened only for a
/// directory whose `folder.txt` does not name its folder. A store that does
/// not exist is empty.
pub fn usage(store: &Path) -> Usage {
    let mut usage = Usage { bytes: 0, folders: Vec::new() };
    let Ok(entries) = fs::read_dir(store) else {
        return usage;
    };
    for entry in entries.flatten() {
        if is_dir(&entry) {
            let folder = FolderUsage::of(entry.path());
            usage.bytes += folder.bytes;
            usage.folders.push(folder);
        } else {
            usage.bytes += entry.metadata().map_or(0, |data| data.len());
        }
    }
    usage
}

impl FolderUsage {
    fn of(dir: PathBuf) -> Self {
        let mut totals = Totals::default();
        totals.add(&dir);
        let marked = fs::metadata(dir.join(MARK)).and_then(|data| data.modified()).ok();
        let used = marked.or(totals.newest).unwrap_or(SystemTime::UNIX_EPOCH);
        Self { folder: folder_of(&dir), bytes: totals.bytes, used, dir }
    }
}

/// The files under a directory, added up.
#[derive(Default)]
struct Totals {
    bytes: u64,
    newest: Option<SystemTime>,
}

impl Totals {
    /// Adds the files in `dir` and in every directory inside it. What cannot
    /// be read, because it is being written or deleted meanwhile, is passed
    /// over.
    fn add(&mut self, dir: &Path) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            if is_dir(&entry) {
                self.add(&entry.path());
            } else if let Ok(data) = entry.metadata() {
                self.bytes += data.len();
                self.newest = self.newest.max(data.modified().ok());
            }
        }
    }
}

/// The photo folder a directory keeps data for: named by its `folder.txt`,
/// or, for a directory from before there was one, by its records file.
fn folder_of(dir: &Path) -> Option<PathBuf> {
    marked_folder(dir).or_else(|| recorded_folder(dir))
}

fn marked_folder(dir: &Path) -> Option<PathBuf> {
    let text = fs::read_to_string(dir.join(MARK)).ok()?;
    let text = text.trim_end_matches(['\r', '\n']);
    (!text.is_empty()).then(|| PathBuf::from(text))
}

fn recorded_folder(dir: &Path) -> Option<PathBuf> {
    // Only the folder's name is taken; the photos are skipped unread.
    #[derive(Deserialize)]
    struct Head {
        folder: String,
    }
    let mut json = Vec::new();
    GzDecoder::new(io::BufReader::new(fs::File::open(dir.join(RECORDS)).ok()?)).read_to_end(&mut json).ok()?;
    let head: Head = serde_json::from_slice(&json).ok()?;
    (!head.folder.is_empty()).then(|| PathBuf::from(head.folder))
}

/// What trimming did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trimmed {
    /// The bytes deleted.
    pub freed: u64,
    /// What the store holds afterwards, as far as this call saw: writes
    /// meanwhile are not counted.
    pub bytes: u64,
    /// The store is full of what should stay: it was over the limit, and
    /// deleting every folder outside the tree that is not open did not bring
    /// it down to nine tenths of the limit, so tree folders went too (or
    /// nothing more could go). The background preparer should stop then:
    /// anything more it kept would only push out other tree folders. False
    /// when the store was under the limit; the preparer then goes by `bytes`
    /// against `PREPARE_UP_TO`.
    pub full: bool,
}

/// Brings the store under `limit` when it is over it: deletes folder
/// directories until it holds at most nine tenths of the limit, so that the
/// next write does not make it trim again. First the folders not in the tree
/// (`in_tree` false, or the folder unknown), then the tree folders, each
/// least recently used first. A folder in `open` (shown right now) is never
/// deleted, however its path is spelled. Under the limit nothing is deleted.
pub fn trim(store: &Path, limit: u64, in_tree: &dyn Fn(&Path) -> bool, open: &HashSet<PathBuf>) -> Trimmed {
    let usage = usage(store);
    if usage.bytes <= limit {
        return Trimmed { freed: 0, bytes: usage.bytes, full: false };
    }
    let target = target(limit);
    // Compared by their directories, named by the hash of the path as Windows
    // compares paths. This also keeps a folder opened a moment ago whose
    // directory does not name it yet.
    let open: HashSet<OsString> = open
        .iter()
        .filter_map(|folder| record_store::folder_dir(store, folder).file_name().map(OsStr::to_os_string))
        .collect();
    let (mut tree, mut outside): (Vec<_>, Vec<_>) = usage
        .folders
        .into_iter()
        .filter(|folder| folder.dir.file_name().is_some_and(|name| !open.contains(name)))
        .partition(|folder| folder.folder.as_deref().is_some_and(in_tree));
    let freed_outside = remove_until(&mut outside, usage.bytes, target);
    let left = usage.bytes.saturating_sub(freed_outside);
    let full = left > target;
    let freed = freed_outside + remove_until(&mut tree, left, target);
    Trimmed { freed, bytes: usage.bytes.saturating_sub(freed), full }
}

/// Deletes `folders`, least recently used first, until the store's `bytes`
/// are at or below `target`. Returns the bytes freed.
fn remove_until(folders: &mut [FolderUsage], bytes: u64, target: u64) -> u64 {
    folders.sort_by(|a, b| (a.used, &a.dir).cmp(&(b.used, &b.dir)));
    let mut freed = 0;
    for folder in folders.iter() {
        if bytes.saturating_sub(freed) <= target {
            break;
        }
        freed += delete(&folder.dir);
    }
    freed
}

/// Deletes what is kept for `root` and every folder inside it, except folders
/// `keep` says another tree folder still covers. Returns the bytes freed. A
/// directory whose folder is unknown is left, as nothing tells whether it
/// lies inside `root`; trimming takes it first in time.
pub fn remove_folders(store: &Path, root: &Path, keep: &dyn Fn(&Path) -> bool) -> u64 {
    let root = key(root);
    let Ok(entries) = fs::read_dir(store) else {
        return 0;
    };
    entries
        .flatten()
        .filter(is_dir)
        .map(|entry| entry.path())
        .filter(|dir| folder_of(dir).is_some_and(|folder| inside(&key(&folder), &root) && !keep(&folder)))
        .map(|dir| delete(&dir))
        .sum()
}

/// Deletes everything in the store (the "Empty" button). Returns the bytes
/// freed; files in use are left.
pub fn empty(store: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(store) else {
        return 0;
    };
    entries.flatten().map(|entry| remove_entry(&entry)).sum()
}

/// Deletes `dir` and everything in it, file by file, so that a file in use
/// keeps only itself (and the directories above it) from going. Returns the
/// bytes of the files deleted.
fn delete(dir: &Path) -> u64 {
    let freed = fs::read_dir(dir).map_or(0, |entries| entries.flatten().map(|entry| remove_entry(&entry)).sum());
    let _ = fs::remove_dir(dir);
    freed
}

/// Deletes one entry of a directory: a directory with all it holds, or a
/// file. Returns the bytes freed.
fn remove_entry(entry: &fs::DirEntry) -> u64 {
    let path = entry.path();
    if is_dir(entry) {
        return delete(&path);
    }
    let bytes = entry.metadata().map_or(0, |data| data.len());
    // A link to a directory is removed as a directory: the link alone goes.
    match fs::remove_file(&path).or_else(|_| fs::remove_dir(&path)) {
        Ok(()) => bytes,
        Err(_) => 0,
    }
}

/// A real directory, not a link to one: what a link leads to is not the
/// store's to count or delete.
fn is_dir(entry: &fs::DirEntry) -> bool {
    entry.file_type().is_ok_and(|kind| kind.is_dir())
}

use record_store::key;

/// Whether the folder with the key `folder` is the one with the key `root`
/// or lies inside it, by whole names: `d:\photos 2` is not inside `d:\photos`.
fn inside(folder: &str, root: &str) -> bool {
    folder.strip_prefix(root).is_some_and(|rest| rest.is_empty() || rest.starts_with(std::path::MAIN_SEPARATOR))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// A folder's path on this system: `Z:\Photos\A`, or `/z/Photos/A`.
    fn at(folder: &str) -> &'static str {
        let path = if cfg!(windows) { format!("Z:\\{}", folder.replace('/', "\\")) } else { format!("/z/{folder}") };
        Box::leak(path.into_boxed_str())
    }
    /// The same folder as another program may write it: Windows takes any
    /// letters' case and both slashes, the others only a slash at the end.
    fn spelled(windows: &'static str, other: &'static str) -> &'static Path {
        Path::new(if cfg!(windows) { windows } else { other })
    }
    /// Keeps a file from being deleted until the result is dropped: held open
    /// without sharing, as another program may do it on Windows. Elsewhere an
    /// open file can be deleted, but none in a folder that is write-protected.
    #[cfg(windows)]
    fn hold(file: &Path) -> fs::File {
        use std::os::windows::fs::OpenOptionsExt;
        fs::File::options().read(true).share_mode(0).open(file).unwrap()
    }
    #[cfg(not(windows))]
    fn hold(file: &Path) -> impl Drop {
        use std::os::unix::fs::PermissionsExt;
        struct Protected(PathBuf);
        impl Drop for Protected {
            fn drop(&mut self) {
                fs::set_permissions(&self.0, fs::Permissions::from_mode(0o700)).unwrap();
            }
        }
        let folder = file.parent().unwrap().to_path_buf();
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o500)).unwrap();
        Protected(folder)
    }

    fn store(name: &str) -> PathBuf {
        let store = std::env::temp_dir().join(format!("photo-desk-keeper-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&store);
        fs::create_dir_all(&store).unwrap();
        store
    }
    fn days_ago(days: u64) -> SystemTime {
        SystemTime::now() - Duration::from_secs(days * 86_400)
    }
    fn set_time(file: &Path, time: SystemTime) {
        fs::File::options().write(true).open(file).unwrap().set_modified(time).unwrap();
    }
    fn time_of(file: &Path) -> SystemTime {
        fs::metadata(file).unwrap().modified().unwrap()
    }
    fn size_of(file: &Path) -> u64 {
        fs::metadata(file).unwrap().len()
    }
    fn dir_of(store: &Path, folder: &str) -> PathBuf {
        record_store::folder_dir(store, Path::new(folder))
    }
    /// A thumbnail file of `size` bytes in a folder directory.
    fn thumb(dir: &Path, name: &str, size: usize) -> PathBuf {
        let file = dir.join("thumbs").join(format!("{name}.thumb"));
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, vec![7; size]).unwrap();
        file
    }
    /// A folder last used at `used`, with one thumbnail of `size` bytes.
    /// Returns the bytes its directory holds.
    fn kept(store: &Path, folder: &str, size: usize, used: SystemTime) -> u64 {
        mark_used(store, Path::new(folder)).unwrap();
        let dir = dir_of(store, folder);
        thumb(&dir, "a", size);
        set_time(&dir.join(MARK), used);
        (size + folder.len()) as u64
    }
    /// A records file without photos, as `record_store` writes it.
    fn records(store: &Path, folder: &Path) -> PathBuf {
        record_store::snapshot(store, folder, std::iter::empty()).unwrap().write().unwrap();
        record_store::file_of(store, folder)
    }

    #[test]
    fn usage_adds_up_each_folder_and_finds_which_folder_it_is() {
        let store = store("usage");
        // Named and dated by its folder.txt.
        let a_used = days_ago(3);
        let a_bytes = kept(&store, at("Photos/A"), 1000, a_used);
        // From before folder.txt: named by its records, dated by its newest file.
        let b = Path::new(at("Photos/B"));
        let b_records = records(&store, b);
        set_time(&b_records, days_ago(9));
        let b_thumb = thumb(&dir_of(&store, at("Photos/B")), "b", 500);
        let b_used = days_ago(4);
        set_time(&b_thumb, b_used);
        // A blank folder.txt: named by its records all the same, dated by the folder.txt.
        let c = Path::new(at("Photos/C"));
        let c_records = records(&store, c);
        let c_mark = dir_of(&store, at("Photos/C")).join(MARK);
        fs::write(&c_mark, "").unwrap();
        let c_used = days_ago(6);
        set_time(&c_mark, c_used);
        // Damaged records and nothing else: the folder is unknown.
        let d = store.join("0000000000000000");
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join(RECORDS), b"not compressed").unwrap();
        // A file beside the folder directories counts, but is no folder.
        fs::write(store.join("stray.tmp"), [0; 123]).unwrap();

        let usage = usage(&store);
        let find = |dir: &Path| usage.folders.iter().find(|folder| folder.dir == dir).unwrap();
        let a = find(&dir_of(&store, at("Photos/A")));
        assert_eq!((a.folder.as_deref(), a.bytes, a.used), (Some(Path::new(at("Photos/A"))), a_bytes, a_used));
        let b_usage = find(&dir_of(&store, at("Photos/B")));
        assert_eq!((b_usage.folder.as_deref(), b_usage.used), (Some(b), b_used));
        assert_eq!(b_usage.bytes, size_of(&b_records) + 500);
        let c_usage = find(&dir_of(&store, at("Photos/C")));
        assert_eq!((c_usage.folder.as_deref(), c_usage.bytes, c_usage.used), (Some(c), size_of(&c_records), c_used));
        let d_usage = find(&d);
        assert_eq!((d_usage.folder.as_deref(), d_usage.bytes), (None, 14));
        assert_eq!(usage.folders.len(), 4);
        assert_eq!(usage.bytes, a_bytes + b_usage.bytes + c_usage.bytes + 14 + 123);

        let none = super::usage(&store.join("missing"));
        assert!(none.bytes == 0 && none.folders.is_empty(), "a missing store is empty");
        let _ = fs::remove_dir_all(store);
    }

    #[test]
    fn a_use_moves_the_time_forward_and_a_folder_only_known_counts_as_never_used() {
        let store = store("marks");
        let folder = Path::new(at("Photos/New"));
        let file = dir_of(&store, at("Photos/New")).join(MARK);
        mark_known(&store, folder).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), at("Photos/New"));
        assert_eq!(time_of(&file), SystemTime::UNIX_EPOCH, "known, never used");

        let before = SystemTime::now();
        mark_used(&store, folder).unwrap();
        let first = time_of(&file);
        assert!(first >= before, "used now");
        mark_used(&store, folder).unwrap();
        assert!(time_of(&file) > first, "a second use comes later, also within the same second");
        // A clock that has not moved on since, or was set back: still forward.
        let ahead = SystemTime::now() + Duration::from_secs(3600);
        set_time(&file, ahead);
        mark_used(&store, folder).unwrap();
        let used = time_of(&file);
        assert!(used > ahead);
        mark_known(&store, folder).unwrap();
        assert_eq!(time_of(&file), used, "known again: the use stays");
        assert_eq!(fs::read_to_string(&file).unwrap(), at("Photos/New"));
        let _ = fs::remove_dir_all(store);
    }

    #[test]
    fn trimming_goes_down_to_nine_tenths_taking_folders_outside_the_tree_first_least_recently_used_first() {
        let store = store("trim");
        let in_tree = |folder: &Path| folder.starts_with(at("Photos"));
        let none = HashSet::new();
        let old = kept(&store, at("Elsewhere/Old"), 3000, days_ago(5));
        let new = kept(&store, at("Elsewhere/New"), 3000, days_ago(1));
        let oldest = kept(&store, at("Photos/Oldest"), 3000, days_ago(10));
        let recent = kept(&store, at("Photos/Recent"), 3000, days_ago(2));
        let total = old + new + oldest + recent;
        assert_eq!(trim(&store, total, &in_tree, &none), Trimmed { freed: 0, bytes: total, full: false }, "at the limit");

        // Both folders outside the tree go, though a tree folder is older
        // still: without the older one the store is under the limit, but not
        // yet at nine tenths of it.
        assert!(total - old < 10_000 && total - old > 9_000);
        assert_eq!(trim(&store, 10_000, &in_tree, &none), Trimmed { freed: old + new, bytes: oldest + recent, full: false });
        assert!(!dir_of(&store, at("Elsewhere/Old")).exists() && !dir_of(&store, at("Elsewhere/New")).exists());
        assert!(dir_of(&store, at("Photos/Oldest")).exists() && dir_of(&store, at("Photos/Recent")).exists());

        // Only tree folders left: the least recently used goes, and the store is full.
        assert_eq!(trim(&store, 6_000, &in_tree, &none), Trimmed { freed: oldest, bytes: recent, full: true });
        assert!(!dir_of(&store, at("Photos/Oldest")).exists() && dir_of(&store, at("Photos/Recent")).exists());
        let _ = fs::remove_dir_all(store);
    }

    #[test]
    fn of_two_folders_the_less_recently_used_goes() {
        let store = store("order");
        let in_tree = |_: &Path| false;
        let none = HashSet::new();
        // Both ways round, so that it is the time that decides, not the names.
        for (older, newer) in [(at("One"), at("Two")), (at("Two"), at("One"))] {
            empty(&store);
            let old = kept(&store, older, 1000, days_ago(3));
            let new = kept(&store, newer, 1000, days_ago(1));
            assert_eq!(trim(&store, old + new - 10, &in_tree, &none), Trimmed { freed: old, bytes: new, full: false });
            assert!(!dir_of(&store, older).exists() && dir_of(&store, newer).exists(), "{older} goes");
        }
        let _ = fs::remove_dir_all(store);
    }

    #[test]
    fn trimming_never_takes_an_open_folder() {
        let store = store("open");
        let in_tree = |folder: &Path| folder.starts_with(at("Photos"));
        // Outside the tree and the least recently used of all, but shown.
        let shown = kept(&store, at("Shown"), 2000, days_ago(30));
        // Opened a moment ago: thumbnails written, but nothing names the folder yet.
        let opened = dir_of(&store, at("Photos/Opened"));
        let opened_thumb = thumb(&opened, "a", 300);
        set_time(&opened_thumb, days_ago(50));
        // Unknown and not open: it goes first.
        let unknown = store.join("0000000000000000");
        set_time(&thumb(&unknown, "x", 500), days_ago(1));
        let tree = kept(&store, at("Photos/A"), 1000, days_ago(40));

        let open = HashSet::from([spelled("z:/shown/", "/z/Shown/").to_path_buf(), PathBuf::from(at("Photos/Opened"))]);
        let trimmed = trim(&store, 1000, &in_tree, &open);
        assert_eq!(trimmed, Trimmed { freed: 500 + tree, bytes: shown + 300, full: true });
        assert!(dir_of(&store, at("Shown")).exists() && opened_thumb.exists());
        assert!(!unknown.exists() && !dir_of(&store, at("Photos/A")).exists());
        let _ = fs::remove_dir_all(store);
    }

    #[test]
    fn removing_a_folder_takes_the_folders_inside_it_but_not_those_kept() {
        let store = store("remove");
        let folders = [at("Photos"), at("Photos/2024"), at("Photos/2024/Rome"), at("Photos/Keep"), at("Photos 2"), at("Other")];
        let bytes: HashMap<&str, u64> = folders.iter().map(|folder| (*folder, kept(&store, folder, 1000, days_ago(1)))).collect();
        // From before folder.txt: found by its records.
        let legacy = Path::new(at("Photos/Legacy"));
        let legacy_bytes = size_of(&records(&store, legacy));
        let gone = |folder: &str| !dir_of(&store, folder).exists();

        let nothing = |_: &Path| false;
        if cfg!(not(windows)) {
            assert_eq!(remove_folders(&store, Path::new("/z/photos/2024"), &nothing), 0, "another folder there");
        }
        let freed = remove_folders(&store, spelled("z:/photos/2024/", "/z/Photos/2024/"), &nothing);
        assert_eq!(freed, bytes[at("Photos/2024")] + bytes[at("Photos/2024/Rome")]);
        assert!(gone(at("Photos/2024")) && gone(at("Photos/2024/Rome")) && !gone(at("Photos")), "a folder inside the tree");

        let keep = |folder: &Path| folder.ends_with("Keep");
        assert_eq!(remove_folders(&store, spelled("Z:\\PHOTOS", "/z/Photos"), &keep), bytes[at("Photos")] + legacy_bytes);
        assert!(gone(at("Photos")) && gone(at("Photos/Legacy")));
        assert!(!gone(at("Photos/Keep")), "kept for another tree folder");
        assert!(!gone(at("Photos 2")) && !gone(at("Other")), "beside it, not inside");
        let _ = fs::remove_dir_all(store);
    }

    #[test]
    fn emptying_deletes_everything_but_files_in_use() {
        let store = store("empty");
        let a = kept(&store, at("Photos/A"), 1000, days_ago(1));
        let b = kept(&store, at("Photos/B"), 2000, days_ago(2));
        let held = thumb(&dir_of(&store, at("Photos/B")), "held", 400);
        fs::write(store.join("stray.tmp"), [0; 50]).unwrap();
        let total = usage(&store).bytes;
        assert_eq!(total, a + b + 400 + 50);
        // Beside the thumbnail that cannot be deleted lies another one: on
        // Windows that one goes, a protected folder keeps both.
        let kept_bytes = if cfg!(windows) { 400 } else { 2400 };
        {
            let _in_use = hold(&held);
            assert_eq!(empty(&store), total - kept_bytes);
            let left = usage(&store);
            assert_eq!((left.bytes, left.folders.len()), (kept_bytes, 1));
            assert!(held.exists());
        }
        assert_eq!(empty(&store), kept_bytes);
        let left = usage(&store);
        assert!(left.bytes == 0 && left.folders.is_empty() && store.exists());
        let _ = fs::remove_dir_all(store);
    }

    #[test]
    fn folders_compare_as_record_store_names_their_directories() {
        let store = Path::new("store");
        let named = |folder: &Path| store.join(format!("{:016x}", record_store::hash(&key(folder))));
        let (folders, photos, itself, inner, beside, around) = if cfg!(windows) {
            let folders: &[&str] = &["D:\\Photos\\Camera", "d:/photos/CAMERA/", "D:\\", "\\\\server\\share\\Pictures"];
            (folders, "D:\\Photos", "d:/photos/", "D:\\Photos\\2024\\Rome", "D:\\Photos 2", "D:\\")
        } else {
            let folders: &[&str] = &["/media/Photos/Camera", "/media/Photos/Camera/", "/", "/Volumes/share/Pictures"];
            (folders, "/media/Photos", "/media/Photos/", "/media/Photos/2024/Rome", "/media/Photos 2", "/")
        };
        for folder in folders {
            let folder = Path::new(folder);
            assert_eq!(named(folder), record_store::folder_dir(store, folder), "{folder:?}");
        }
        let photos = key(Path::new(photos));
        assert!(inside(&key(Path::new(itself)), &photos), "itself");
        assert!(inside(&key(Path::new(inner)), &photos));
        assert!(!inside(&key(Path::new(beside)), &photos));
        assert!(!inside(&key(Path::new(around)), &photos));
        assert!(inside(&photos, &key(Path::new(around))), "a drive holds every folder on it");
        if cfg!(not(windows)) {
            assert!(!inside(&key(Path::new("/media/photos/2024")), &photos), "another folder there");
        }
    }
}
