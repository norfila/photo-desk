//! Photo discovery and the review library. The library indexes ratings and
//! flags for fast filtering; `review_xmp` also records them in the photos.

use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
use std::time::{SystemTime, UNIX_EPOCH};

pub const RAW_EXTENSIONS: &[&str] = &[
    "3fr", "arw", "bay", "cap", "cr2", "cr3", "crw", "dcr", "dcs", "dng", "drf", "eip", "erf",
    "fff", "gpr", "iiq", "k25", "kdc", "mdc", "mef", "mos", "mrw", "nef", "nrw", "obm", "orf",
    "pef", "ptx", "pxn", "r3d", "raf", "raw", "rwl", "rw2", "rwz", "sr2", "srf", "srw", "x3f",
];
pub const OTHER_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "jpe", "jfif", "png", "gif", "tif", "tiff", "webp", "bmp", "dib", "avif",
    "heic", "heif", "hif", "ico", "ppm", "pgm", "pbm", "pnm", "pcx", "tga", "qoi", "j2k", "jp2",
    "jpf", "jpx", "dds", "psd",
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
pub fn is_image(path: &Path) -> bool {
    let ext = extension(path);
    RAW_EXTENSIONS.contains(&ext.as_str()) || OTHER_EXTENSIONS.contains(&ext.as_str())
}

pub fn absolute_path(path: &Path) -> io::Result<PathBuf> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    if let Ok(canonical) = fs::canonicalize(&absolute) {
        #[cfg(windows)]
        {
            let text = canonical.to_string_lossy();
            if let Some(unc) = text.strip_prefix(r"\\?\UNC\") {
                return Ok(PathBuf::from(format!(r"\\{unc}")));
            }
            if let Some(local) = text.strip_prefix(r"\\?\") {
                return Ok(PathBuf::from(local));
            }
        }
        return Ok(canonical);
    }
    let mut normalized = PathBuf::new();
    for part in absolute.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    Ok(normalized)
}

pub fn path_key(path: &Path) -> String {
    let absolute = absolute_path(path).unwrap_or_else(|_| path.to_path_buf());
    #[cfg(windows)]
    {
        absolute.to_string_lossy().replace('/', "\\").to_lowercase()
    }
    #[cfg(not(windows))]
    {
        absolute.to_string_lossy().into_owned()
    }
}

/// A path's text as paths are compared. Windows takes no notice of upper and
/// lower case. Elsewhere it can make the difference between two folders, and
/// a path comes as the disk spells it.
pub fn compared(path: &str) -> Cow<'_, str> {
    if cfg!(windows) { path.to_lowercase().into() } else { path.into() }
}
/// Whether two paths name the same place, or two names the same file.
pub fn same_place(left: &str, right: &str) -> bool {
    if cfg!(windows) { left.eq_ignore_ascii_case(right) } else { left == right }
}

/// Compares numeric runs without parsing them, so enormous file numbers work.
pub fn natural_compare(left: &str, right: &str) -> Ordering {
    let a = left.to_lowercase();
    let b = right.to_lowercase();
    let (mut ai, mut bi) = (0, 0);
    while ai < a.len() && bi < b.len() {
        let ad = a.as_bytes()[ai].is_ascii_digit();
        let bd = b.as_bytes()[bi].is_ascii_digit();
        if ad && bd {
            let astart = ai;
            let bstart = bi;
            while ai < a.len() && a.as_bytes()[ai].is_ascii_digit() {
                ai += 1;
            }
            while bi < b.len() && b.as_bytes()[bi].is_ascii_digit() {
                bi += 1;
            }
            let anum = a[astart..ai].trim_start_matches('0');
            let bnum = b[bstart..bi].trim_start_matches('0');
            let cmp = anum.len().cmp(&bnum.len()).then_with(|| anum.cmp(bnum));
            if cmp != Ordering::Equal {
                return cmp;
            }
        } else {
            let ac = a[ai..].chars().next().unwrap();
            let bc = b[bi..].chars().next().unwrap();
            let cmp = ac.cmp(&bc);
            if cmp != Ordering::Equal {
                return cmp;
            }
            ai += ac.len_utf8();
            bi += bc.len_utf8();
        }
    }
    (a.len() - ai)
        .cmp(&(b.len() - bi))
        .then_with(|| a.cmp(&b))
        .then_with(|| left.cmp(right))
}

/// A folder as the program lists it: not a hidden or a system folder, and on
/// a Mac none that the Finder shows as a file, such as the Photos library.
pub fn listed_folder(entry: &fs::DirEntry) -> bool {
    let folder = entry.file_type().is_ok_and(|kind| kind.is_dir() || (kind.is_symlink() && entry.path().is_dir()));
    #[cfg(windows)]
    let shown = {
        use std::os::windows::fs::MetadataExt;
        const HIDDEN_OR_SYSTEM: u32 = 0x2 | 0x4;
        entry.metadata().is_ok_and(|data| data.file_attributes() & HIDDEN_OR_SYSTEM == 0)
    };
    #[cfg(not(windows))]
    let shown = !hidden_name(entry);
    #[cfg(target_os = "macos")]
    let shown = shown && {
        use std::os::macos::fs::MetadataExt;
        const HIDDEN: u32 = 0x8000;
        entry.metadata().is_ok_and(|data| data.st_flags() & HIDDEN == 0) && !crate::platform::looks_like_a_file(&entry.path())
    };
    folder && shown
}
/// A name beginning with a dot hides a file or folder on macOS and Linux. On
/// memory cards and USB sticks a Mac keeps what does not fit into a photo
/// there in a hidden file beside it: `._IMG_1.JPG`, which is no photo.
fn hidden_name(entry: &fs::DirEntry) -> bool {
    cfg!(not(windows)) && entry.file_name().as_encoded_bytes().starts_with(b".")
}

/// Whether a folder's photos are shown, of the folders that were chosen to
/// be shown and those inside them that were left out again: the nearest of
/// the folder itself and the folders around it decides. Without
/// subfolders (`inside`), only a chosen folder itself is shown.
pub fn folder_shown(folder: &Path, chosen: &[PathBuf], left_out: &[PathBuf], inside: bool) -> bool {
    if !inside {
        return chosen.iter().any(|shown| shown == folder);
    }
    for at in folder.ancestors() {
        if left_out.iter().any(|left| left == at) {
            return false;
        }
        if chosen.iter().any(|shown| shown == at) {
            return true;
        }
    }
    false
}
/// The photos in `folder`, in order of name; with `recursive`, those in its
/// folders too. Of the folders inside, the ones the folder tree shows are
/// read (not hidden or system folders, and no links to folders, which could
/// lead back to where they are); one that cannot be read is left out. Only
/// `folder` itself failing is an error.
pub fn discover_images(folder: &Path, recursive: bool) -> io::Result<Vec<PathBuf>> {
    let directory = absolute_path(folder)?;
    if !directory.is_dir() {
        return Err(io::Error::new(
            if directory.exists() {
                io::ErrorKind::NotADirectory
            } else {
                io::ErrorKind::NotFound
            },
            crate::lang::tf("error.not_folder", &[("path", &directory.display().to_string())]),
        ));
    }
    fn scan(folder: &Path, recursive: bool, output: &mut Vec<PathBuf>) -> io::Result<()> {
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            let path = entry.path();
            if kind.is_dir() {
                if recursive && listed_folder(&entry) {
                    let _ = scan(&path, true, output);
                }
            } else if is_image(&path) && !hidden_name(&entry) && (kind.is_file() || (kind.is_symlink() && path.is_file())) {
                output.push(path);
            }
        }
        Ok(())
    }
    let mut result = Vec::new();
    scan(&directory, recursive, &mut result)?;
    result.sort_by(|a, b| {
        natural_compare(
            &a.file_name().unwrap_or_default().to_string_lossy(),
            &b.file_name().unwrap_or_default().to_string_lossy(),
        )
        .then_with(|| natural_compare(&a.to_string_lossy(), &b.to_string_lossy()))
    });
    Ok(result)
}
pub fn discover_siblings(path: &Path) -> io::Result<Vec<PathBuf>> {
    let path = absolute_path(path)?;
    discover_images(
        path.parent().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                crate::lang::t("error.no_parent"),
            )
        })?,
        false,
    )
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Review {
    #[serde(default)]
    pub rating: u8,
    #[serde(default = "default_flag")]
    pub flag: String,
}
fn default_flag() -> String {
    "none".into()
}
impl Default for Review {
    fn default() -> Self {
        Self {
            rating: 0,
            flag: default_flag(),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct ReviewDocument {
    version: u32,
    reviews: BTreeMap<String, Review>,
}

pub struct ReviewStore {
    pub storage_path: PathBuf,
    pub load_warning: Option<String>,
    pub backup_path: Option<PathBuf>,
    reviews: BTreeMap<String, Review>,
    // Canonicalizing paths on every star/thumbnail paint would perform disk I/O.
    keys: RefCell<HashMap<PathBuf, String>>,
    /// Entries this window changed since its last save. Saving merges only
    /// these into the file, so another window's ratings are never overwritten.
    dirty: HashSet<String>,
    needs_backup: bool,
    load_failed: bool,
}

/// Parse a saved review document; `None` when damaged or of an unknown version.
fn parse_document(bytes: &[u8]) -> Option<BTreeMap<String, Review>> {
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    let document: ReviewDocument = serde_json::from_slice(bytes).ok()?;
    let valid = document.version == 1
        && document
            .reviews
            .values()
            .all(|r| r.rating <= 5 && matches!(r.flag.as_str(), "none" | "pick" | "reject"));
    valid.then(|| {
        document
            .reviews
            .into_iter()
            .map(|(key, review)| (path_key(Path::new(&key)), review))
            .collect()
    })
}

impl ReviewStore {
    pub fn default_path() -> PathBuf {
        app_data_dir().join("reviews.json")
    }
    pub fn load_default() -> Self {
        Self::load(Self::default_path())
    }
    pub fn load(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let mut store = Self {
            storage_path: absolute_path(&path).unwrap_or(path),
            load_warning: None,
            backup_path: None,
            reviews: BTreeMap::new(),
            keys: RefCell::new(HashMap::new()),
            dirty: HashSet::new(),
            needs_backup: false,
            load_failed: false,
        };
        let bytes = match fs::read(&store.storage_path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return store,
            Err(e) => {
                store.load_failed = true;
                store.load_warning = Some(crate::lang::tf("error.review_access", &[("error", &crate::platform::reason(&e))]));
                return store;
            }
        };
        match parse_document(&bytes) {
            Some(reviews) => store.reviews = reviews,
            None => {
                store.needs_backup = true;
                store.load_warning = Some(crate::lang::t("error.review_damaged").into());
            }
        }
        store
    }
    fn key(&self, path: &Path) -> String {
        if let Some(key) = self.keys.borrow().get(path) {
            return key.clone();
        }
        let key = path_key(path);
        let mut keys = self.keys.borrow_mut();
        if keys.len() >= 65_536 {
            keys.clear();
        }
        keys.insert(path.to_path_buf(), key.clone());
        key
    }
    pub fn rating(&self, path: &Path) -> u8 {
        self.reviews.get(&self.key(path)).map_or(0, |r| r.rating)
    }
    pub fn flag(&self, path: &Path) -> &str {
        self.reviews
            .get(&self.key(path))
            .map_or("none", |r| r.flag.as_str())
    }
    pub fn set_rating(&mut self, path: &Path, rating: u8) -> io::Result<()> {
        if rating > 5 {
            return Err(invalid("Rating must be from 0 to 5"));
        }
        let mut review = self
            .reviews
            .get(&self.key(path))
            .cloned()
            .unwrap_or_default();
        review.rating = rating;
        self.update(path, review)
    }
    pub fn set_flag(&mut self, path: &Path, flag: &str) -> io::Result<()> {
        if !matches!(flag, "none" | "pick" | "reject") {
            return Err(invalid("Flag must be none, pick, or reject"));
        }
        let mut review = self
            .reviews
            .get(&self.key(path))
            .cloned()
            .unwrap_or_default();
        review.flag = flag.to_string();
        self.update(path, review)
    }
    /// Adopt a review recorded in the photo file (for example by Lightroom).
    /// A library entry is kept when the file records nothing beyond defaults,
    /// so earlier library-only ratings are not lost. Call `persist` afterwards.
    pub fn merge_from_file(&mut self, path: &Path, rating: Option<u8>, flag: Option<&str>) -> bool {
        let key = self.key(path);
        let current = self.reviews.get(&key).cloned();
        let meaningful = rating.is_some_and(|r| r > 0) || flag.is_some_and(|f| f != "none");
        if current.is_some() && !meaningful {
            return false;
        }
        let mut review = current.clone().unwrap_or_default();
        if let Some(rating) = rating.filter(|r| *r <= 5) {
            review.rating = rating;
        }
        if let Some(flag) = flag.filter(|f| matches!(*f, "none" | "pick" | "reject")) {
            review.flag = flag.to_owned();
        }
        if current.as_ref() == Some(&review) || (current.is_none() && review == Review::default()) {
            return false;
        }
        self.dirty.insert(key.clone());
        if review == Review::default() {
            self.reviews.remove(&key);
        } else {
            self.reviews.insert(key, review);
        }
        true
    }
    /// A photo was copied (`moved` false) or moved from `from` to `to`: its
    /// rating and flag go with it. Call `persist` afterwards.
    pub fn carry(&mut self, from: &Path, to: &Path, moved: bool) -> bool {
        let old = self.key(from);
        let Some(review) = self.reviews.get(&old).cloned() else {
            return false;
        };
        let new = self.key(to);
        if moved {
            self.reviews.remove(&old);
            self.dirty.insert(old);
        }
        self.reviews.insert(new.clone(), review);
        self.dirty.insert(new);
        true
    }
    pub fn persist(&mut self) -> io::Result<()> {
        self.save()
    }
    fn update(&mut self, path: &Path, review: Review) -> io::Result<()> {
        let key = self.key(path);
        let previous = self.reviews.get(&key).cloned();
        if previous.as_ref() == Some(&review) || (previous.is_none() && review == Review::default())
        {
            return Ok(());
        }
        self.dirty.insert(key.clone());
        if review == Review::default() {
            self.reviews.remove(&key);
        } else {
            self.reviews.insert(key.clone(), review);
        }
        if let Err(error) = self.save() {
            if let Some(previous) = previous {
                self.reviews.insert(key, previous);
            } else {
                self.reviews.remove(&key);
            }
            return Err(error);
        }
        Ok(())
    }
    fn save(&mut self) -> io::Result<()> {
        if self.load_failed {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                crate::lang::t("error.review_unreadable"),
            ));
        }
        if let Some(parent) = self.storage_path.parent() {
            fs::create_dir_all(parent)?;
        }
        if self.needs_backup && self.storage_path.exists() {
            let backup = backup_corrupt(&self.storage_path)?;
            self.backup_path = Some(backup);
            self.needs_backup = false;
        }
        // Another Photo Desk window may have saved since this one loaded:
        // start from the file and apply only this window's own changes.
        if let Some(mut merged) = fs::read(&self.storage_path)
            .ok()
            .and_then(|bytes| parse_document(&bytes))
        {
            for key in &self.dirty {
                match self.reviews.get(key) {
                    Some(review) => {
                        merged.insert(key.clone(), review.clone());
                    }
                    None => {
                        merged.remove(key);
                    }
                }
            }
            self.reviews = merged;
        }
        let bytes = serde_json::to_vec_pretty(&ReviewDocument {
            version: 1,
            reviews: self.reviews.clone(),
        })
        .map_err(io::Error::other)?;
        atomic_write(&self.storage_path, &bytes)?;
        self.dirty.clear();
        Ok(())
    }
    pub fn export_csv(&self, paths: &[PathBuf], destination: &Path) -> io::Result<()> {
        let destination = absolute_path(destination)?;
        if is_image(&destination) || paths.iter().any(|p| path_key(p) == path_key(&destination)) {
            return Err(invalid(
                crate::lang::t("error.export_target"),
            ));
        }
        let mut data = String::from("\u{feff}path,name,rating,flag\r\n");
        for path in paths {
            let absolute = absolute_path(path)?;
            let values = [
                absolute.to_string_lossy().into_owned(),
                absolute
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                self.rating(path).to_string(),
                self.flag(path).to_string(),
            ];
            data.push_str(
                &values
                    .iter()
                    .map(|s| csv_escape(s))
                    .collect::<Vec<_>>()
                    .join(","),
            );
            data.push_str("\r\n");
        }
        atomic_write(&destination, data.as_bytes())
    }
}

fn csv_escape(value: &str) -> String {
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.into()
    }
}
pub fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}
/// Where the system wants programs to keep their data.
fn local_data_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(path) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(path);
        }
        PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_else(|| ".".into()))
            .join("AppData")
            .join("Local")
    }
    #[cfg(target_os = "macos")]
    {
        std::env::home_dir().unwrap_or_else(|| ".".into()).join("Library").join("Application Support")
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        // Only a full path counts, as the rule for this variable says.
        let set = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|path| path.is_absolute());
        set.unwrap_or_else(|| std::env::home_dir().unwrap_or_else(|| ".".into()).join(".local").join("share"))
    }
}

/// The app's own folder in the local application data: settings, the review
/// index, keyword lists, the photo store and map tiles. The variable
/// `PHOTO_DESK_DATA_DIR` names another one, so that a trial has settings of
/// its own, and on macOS and Linux a window of its own.
pub fn app_data_dir() -> PathBuf {
    static FOLDER: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    let own = || std::env::var_os("PHOTO_DESK_DATA_DIR").filter(|path| !path.is_empty()).map(PathBuf::from);
    FOLDER.get_or_init(|| own().unwrap_or_else(|| data_folder_in(&local_data_dir()))).clone()
}

/// "Photo Desk" in `base`. The app was called "Photo viewer" before, and its
/// folder had that name: when only that one is there it is renamed, once. If
/// the rename fails (an old window still has a file open), the old folder is
/// used as it is and the rename is tried again at the next start.
fn data_folder_in(base: &Path) -> PathBuf {
    let folder = base.join("Photo Desk");
    let old = base.join("Photo viewer");
    if folder.exists() || !old.is_dir() {
        return folder;
    }
    match fs::rename(&old, &folder) {
        Ok(()) => folder,
        Err(_) => old,
    }
}

static UNIQUE: AtomicU64 = AtomicU64::new(0);
fn unique_suffix() -> String {
    format!(
        "{}-{}-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis(),
        std::process::id(),
        UNIQUE.fetch_add(1, AtomicOrdering::Relaxed)
    )
}
pub fn backup_corrupt(path: &Path) -> io::Result<PathBuf> {
    let backup = path.with_file_name(format!(
        "{}.corrupt-{}.bak",
        path.file_name().unwrap_or_default().to_string_lossy(),
        unique_suffix()
    ));
    let mut source = fs::File::open(path)?;
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&backup)?;
    io::copy(&mut source, &mut output)?;
    output.sync_all()?;
    Ok(backup)
}

/// Writes in the destination directory and atomically replaces the previous file.
pub fn atomic_write(destination: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = destination.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    let temporary = destination.with_file_name(format!(
        ".{}.{}.tmp",
        destination
            .file_name()
            .unwrap_or_default()
            .to_string_lossy(),
        unique_suffix()
    ));
    let result = (|| {
        let mut handle = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        handle.write_all(bytes)?;
        handle.flush()?;
        #[cfg(windows)]
        handle.sync_all()?;
        #[cfg(not(windows))]
        crate::platform::sync(&handle)?;
        drop(handle);
        replace_file(&temporary, destination)
    })();
    let _ = fs::remove_file(&temporary);
    result
}
#[cfg(not(windows))]
fn replace_file(source: &Path, destination: &Path) -> io::Result<()> {
    fs::rename(source, destination)
}
#[cfg(windows)]
fn replace_file(source: &Path, destination: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileExW(existing: *const u16, new: *const u16, flags: u32) -> i32;
    }
    let source: Vec<u16> = source.as_os_str().encode_wide().chain(Some(0)).collect();
    let destination: Vec<u16> = destination
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    if unsafe { MoveFileExW(source.as_ptr(), destination.as_ptr(), 0x1 | 0x8) } == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn temporary() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("photo-desk-library-{}", unique_suffix()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }
    #[test]
    fn the_folder_of_the_old_name_is_taken_over_once() {
        let base = temporary();
        // A new installation: nothing to take over.
        assert_eq!(data_folder_in(&base), base.join("Photo Desk"));
        assert!(!base.join("Photo Desk").exists(), "made only when something is saved");
        // Only the old folder: it becomes the new one, with what it holds.
        fs::create_dir_all(base.join("Photo viewer").join("store")).unwrap();
        fs::write(base.join("Photo viewer").join("settings.json"), b"{}").unwrap();
        assert_eq!(data_folder_in(&base), base.join("Photo Desk"));
        assert!(!base.join("Photo viewer").exists());
        assert_eq!(fs::read(base.join("Photo Desk").join("settings.json")).unwrap(), b"{}");
        assert!(base.join("Photo Desk").join("store").is_dir());
        // Both there (an old build ran again): the new one wins, the old one is left alone.
        fs::create_dir_all(base.join("Photo viewer")).unwrap();
        assert_eq!(data_folder_in(&base), base.join("Photo Desk"));
        assert!(base.join("Photo viewer").is_dir());
        let _ = fs::remove_dir_all(&base);
    }
    #[test]
    fn discovery_is_natural_and_non_recursive_by_default() {
        let dir = temporary();
        for name in ["Image10.JPG", "image2.NEF", "image01.png", "notes.txt"] {
            fs::write(dir.join(name), b"not decoded").unwrap();
        }
        fs::create_dir(dir.join("sub")).unwrap();
        fs::write(dir.join("sub/image3.avif"), b"").unwrap();
        let images = discover_images(&dir, false).unwrap();
        assert_eq!(
            images
                .iter()
                .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
                .collect::<Vec<_>>(),
            ["image01.png", "image2.NEF", "Image10.JPG"]
        );
        assert_eq!(discover_images(&dir, true).unwrap().len(), 4);
        // A hidden folder is not gone into, as the folder tree does not show it.
        fs::create_dir(dir.join("sub/kept away")).unwrap();
        fs::write(dir.join("sub/kept away/image4.jpg"), b"").unwrap();
        #[cfg(windows)]
        {
            let hidden = std::process::Command::new("attrib").arg("+h").arg(dir.join("sub/kept away")).status();
            assert!(hidden.is_ok_and(|status| status.success()));
            assert_eq!(discover_images(&dir, true).unwrap().len(), 4);
        }
        #[cfg(not(windows))]
        {
            // Hidden by its name, as is what a Mac keeps beside each photo
            // on a memory card.
            fs::rename(dir.join("sub/kept away"), dir.join("sub/.kept away")).unwrap();
            for name in ["._Image10.JPG", "sub/._image3.avif", ".hidden.png"] {
                fs::write(dir.join(name), b"not a picture").unwrap();
            }
            assert_eq!(discover_images(&dir, true).unwrap().len(), 4);
            assert_eq!(discover_images(&dir, false).unwrap().len(), 3);
        }
        #[cfg(target_os = "macos")]
        {
            // Folders the Finder hides, and those it shows as a file.
            for inside in ["sub/put away/a.jpg", "sub/Mine.photoslibrary/originals/b.jpg"] {
                fs::create_dir_all(dir.join(inside).parent().unwrap()).unwrap();
                fs::write(dir.join(inside), b"").unwrap();
            }
            assert_eq!(discover_images(&dir, true).unwrap().len(), 5, "the first is still an ordinary folder");
            let hidden = std::process::Command::new("chflags").arg("hidden").arg(dir.join("sub/put away")).status();
            assert!(hidden.is_ok_and(|status| status.success()));
            assert_eq!(discover_images(&dir, true).unwrap().len(), 4);
        }
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn legacy_reviews_round_trip_without_modifying_originals() {
        let dir = temporary();
        let photo = dir.join("image1.jpg");
        fs::write(&photo, b"original image").unwrap();
        let database = dir.join("reviews.json");
        let document = serde_json::json!({"version":1,"reviews":{path_key(&photo):{"rating":4,"flag":"pick"}}});
        fs::write(&database, serde_json::to_vec(&document).unwrap()).unwrap();
        let mut store = ReviewStore::load(&database);
        assert_eq!(store.rating(&photo), 4);
        assert_eq!(store.flag(&photo), "pick");
        store.set_rating(&photo, 5).unwrap();
        store.set_flag(&photo, "reject").unwrap();
        let read = ReviewStore::load(&database);
        assert_eq!(read.rating(&photo), 5);
        assert_eq!(read.flag(&photo), "reject");
        assert_eq!(fs::read(&photo).unwrap(), b"original image");
        assert!(store.set_rating(&photo, 6).is_err());
        assert!(store.set_flag(&photo, "bad").is_err());
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn corrupt_data_is_preserved_before_replacement() {
        let dir = temporary();
        let database = dir.join("reviews.json");
        fs::write(&database, b"damaged database").unwrap();
        let mut store = ReviewStore::load(&database);
        assert!(store.load_warning.is_some());
        assert_eq!(fs::read(&database).unwrap(), b"damaged database");
        store.set_rating(&dir.join("photo.jpg"), 3).unwrap();
        assert_eq!(
            fs::read(store.backup_path.as_ref().unwrap()).unwrap(),
            b"damaged database"
        );
        assert_eq!(
            ReviewStore::load(&database).rating(&dir.join("photo.jpg")),
            3
        );
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn failed_save_rolls_back_review_and_csv_cannot_overwrite_photo() {
        let dir = temporary();
        let blocker = dir.join("file");
        fs::write(&blocker, b"file").unwrap();
        let photo = dir.join("a,b.jpg");
        fs::write(&photo, b"photo").unwrap();
        let mut store = ReviewStore::load(blocker.join("reviews.json"));
        assert!(store.set_rating(&photo, 5).is_err());
        assert_eq!(store.rating(&photo), 0);
        assert!(store.export_csv(&[photo.clone()], &photo).is_err());
        let export = dir.join("reviews.csv");
        store.export_csv(&[photo.clone()], &export).unwrap();
        let csv = fs::read_to_string(export).unwrap();
        assert!(csv.contains("\"a,b.jpg\",0,none"));
        assert_eq!(fs::read(photo).unwrap(), b"photo");
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn two_windows_never_overwrite_each_others_ratings() {
        let path = temporary().join("reviews.json");
        let mut first = ReviewStore::load(&path);
        let mut second = ReviewStore::load(&path);
        let (a, b, c) = (Path::new("a.jpg"), Path::new("b.jpg"), Path::new("c.jpg"));
        first.set_rating(a, 3).unwrap();
        second.set_rating(b, 5).unwrap();
        first.set_flag(a, "pick").unwrap();
        second.set_rating(b, 0).unwrap();
        second.set_rating(c, 2).unwrap();
        let reopened = ReviewStore::load(&path);
        assert_eq!((reopened.rating(a), reopened.flag(a)), (3, "pick"));
        assert_eq!(reopened.rating(b), 0);
        assert_eq!(reopened.rating(c), 2);
        // Each window also sees the other's saved work after its own save.
        assert_eq!(second.rating(a), 3);
    }
    #[test]
    fn removing_the_last_review_removes_the_entry() {
        let dir = temporary();
        let mut store = ReviewStore::load(dir.join("reviews.json"));
        let image = dir.join("image.png");
        store.set_rating(&image, 1).unwrap();
        store.set_rating(&image, 0).unwrap();
        let document: serde_json::Value =
            serde_json::from_slice(&fs::read(&store.storage_path).unwrap()).unwrap();
        assert!(document["reviews"].as_object().unwrap().is_empty());
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn ratings_follow_a_moved_or_copied_photo() {
        let dir = temporary();
        let mut store = ReviewStore::load(dir.join("reviews.json"));
        let (a, b, c) = (dir.join("a.gif"), dir.join("moved/a.gif"), dir.join("copy/a.gif"));
        store.set_rating(&a, 4).unwrap();
        store.set_flag(&a, "pick").unwrap();
        assert!(store.carry(&a, &c, false));
        assert!(store.carry(&a, &b, true));
        assert!(!store.carry(&dir.join("unrated.gif"), &c, true), "nothing to carry");
        store.persist().unwrap();
        let reopened = ReviewStore::load(dir.join("reviews.json"));
        assert_eq!((reopened.rating(&a), reopened.flag(&a)), (0, "none"));
        assert_eq!((reopened.rating(&b), reopened.flag(&b)), (4, "pick"));
        assert_eq!((reopened.rating(&c), reopened.flag(&c)), (4, "pick"));
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn numbers_bigger_than_u64_sort_naturally() {
        assert_eq!(
            natural_compare("a99999999999999999999", "a100000000000000000000"),
            Ordering::Less
        );
    }
}
