//! Copy or move photos into another folder, with the `.xmp` sidecar that
//! keeps a RAW or HEIC photo's rating and flag (Lightroom's sidecar).
//!
//! Nothing is ever overwritten: a photo whose name is already taken in the
//! destination is skipped and reported. Moving to another drive copies and
//! then deletes, keeping the file's modified date, as Explorer does.

use crate::library::path_key;
use crate::review_xmp::{self, Storage};
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Copy,
    Move,
}

/// What happened to each photo of a copy or move.
#[derive(Debug, Default)]
pub struct Report {
    /// Photos that reached the destination: (where it was, where it is now).
    pub done: Vec<(PathBuf, PathBuf)>,
    /// A file of the same name is already in the destination (or the photo
    /// is already in that folder).
    pub skipped: Vec<PathBuf>,
    pub failed: Vec<(PathBuf, String)>,
}

/// Copy or move `photos` into the folder `destination`.
pub fn run(mode: Mode, photos: &[PathBuf], destination: &Path) -> Report {
    let mut report = Report::default();
    let moving: HashSet<String> = photos.iter().map(|p| path_key(p)).collect();
    let target_key = path_key(destination);
    // Sidecars this job already took along (a RAW and a HEIC of the same name
    // share one).
    let mut carried: HashSet<PathBuf> = HashSet::new();
    let mut siblings = Siblings::default();
    for photo in photos {
        let Some(name) = photo.file_name() else {
            report.failed.push((photo.clone(), "no file name".into()));
            continue;
        };
        if photo.parent().is_some_and(|parent| path_key(parent) == target_key) {
            report.skipped.push(photo.clone());
            continue;
        }
        let target = destination.join(name);
        let sidecar = (review_xmp::storage(photo) == Storage::Sidecar)
            .then(|| review_xmp::sidecar_path(photo))
            .filter(|s| !carried.contains(s) && s.is_file());
        let sidecar_target = sidecar.as_ref().and_then(|s| s.file_name()).map(|n| destination.join(n));
        if target.exists() || sidecar_target.as_ref().is_some_and(|t| t.exists()) {
            report.skipped.push(photo.clone());
            continue;
        }
        // Moving one photo of a RAW + HEIC pair leaves the shared sidecar
        // with the photo that stays, and takes a copy.
        let shared = mode == Mode::Move
            && sidecar
                .as_ref()
                .is_some_and(|s| siblings.shares_sidecar(photo, s, &moving));
        let result = transfer_one(mode, photo, &target).and_then(|()| {
            let (Some(sidecar), Some(sidecar_target)) = (&sidecar, &sidecar_target) else {
                return Ok(());
            };
            let carry = if shared { Mode::Copy } else { mode };
            transfer_one(carry, sidecar, sidecar_target).map_err(|error| {
                // Without its sidecar the photo would lose its rating: undo.
                let _ = match mode {
                    Mode::Copy => std::fs::remove_file(&target),
                    Mode::Move => transfer_one(Mode::Move, &target, photo),
                };
                error
            })
        });
        match result {
            Ok(()) => {
                if let Some(sidecar) = sidecar {
                    carried.insert(sidecar);
                }
                report.done.push((photo.clone(), target));
            }
            Err(error) if is_exists(&error) => report.skipped.push(photo.clone()),
            Err(error) => report.failed.push((photo.clone(), error.to_string())),
        }
    }
    report
}

/// Copy or move one file without replacing anything at `to`. A file that is
/// briefly open elsewhere (a preview being read) is tried again.
fn transfer_one(mode: Mode, from: &Path, to: &Path) -> io::Result<()> {
    let mut attempt = 0;
    loop {
        let result = match mode {
            Mode::Copy => copy_file(from, to),
            Mode::Move => move_file(from, to),
        };
        match result {
            Err(error) if is_busy(&error) && attempt < 4 => {
                attempt += 1;
                std::thread::sleep(Duration::from_millis(150));
            }
            Ok(()) if mode == Mode::Move && from.exists() => {
                // Across drives Windows copies, then deletes; a file it could
                // not delete is still there. Keep one copy only.
                let _ = std::fs::remove_file(to);
                return Err(io::Error::new(io::ErrorKind::PermissionDenied, crate::lang::t("transfer.original_kept")));
            }
            other => return other,
        }
    }
}

fn is_exists(error: &io::Error) -> bool {
    // ERROR_FILE_EXISTS, ERROR_ALREADY_EXISTS
    error.kind() == io::ErrorKind::AlreadyExists || matches!(error.raw_os_error(), Some(80 | 183))
}
fn is_busy(error: &io::Error) -> bool {
    // ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION
    matches!(error.raw_os_error(), Some(32 | 33))
}

#[cfg(windows)]
fn wide(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}
#[cfg(windows)]
fn win32(result: windows::core::Result<()>) -> io::Result<()> {
    result.map_err(|error| match error.code().0 as u32 {
        // HRESULT_FROM_WIN32: the Win32 code is the low word.
        code if code & 0xFFFF_0000 == 0x8007_0000 => io::Error::from_raw_os_error((code & 0xFFFF) as i32),
        _ => io::Error::other(error.message()),
    })
}
/// `std::fs::copy` would replace an existing file; this fails instead, and
/// keeps the file's modified date and attributes.
#[cfg(windows)]
fn copy_file(from: &Path, to: &Path) -> io::Result<()> {
    use windows::Win32::Storage::FileSystem::CopyFileW;
    use windows::core::PCWSTR;
    let (from, to) = (wide(from), wide(to));
    win32(unsafe { CopyFileW(PCWSTR(from.as_ptr()), PCWSTR(to.as_ptr()), windows::Win32::Foundation::BOOL(1)) })
}
/// `std::fs::rename` would replace an existing file and cannot cross drives.
#[cfg(windows)]
fn move_file(from: &Path, to: &Path) -> io::Result<()> {
    use windows::Win32::Storage::FileSystem::{MOVEFILE_COPY_ALLOWED, MOVEFILE_WRITE_THROUGH, MoveFileExW};
    use windows::core::PCWSTR;
    let (from, to) = (wide(from), wide(to));
    win32(unsafe { MoveFileExW(PCWSTR(from.as_ptr()), PCWSTR(to.as_ptr()), MOVEFILE_COPY_ALLOWED | MOVEFILE_WRITE_THROUGH) })
}
#[cfg(not(windows))]
fn copy_file(from: &Path, to: &Path) -> io::Result<()> {
    if to.exists() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    std::fs::copy(from, to).map(|_| ())
}
#[cfg(not(windows))]
fn move_file(from: &Path, to: &Path) -> io::Result<()> {
    if to.exists() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    std::fs::rename(from, to)
}

/// The photos beside each source photo that use a sidecar, read once per folder.
#[derive(Default)]
struct Siblings {
    /// (folder key, lowercase file stem) → photos with that stem.
    by_stem: HashMap<(String, String), Vec<PathBuf>>,
    read: HashSet<String>,
}
impl Siblings {
    /// Another photo that stays behind uses `sidecar` too.
    fn shares_sidecar(&mut self, photo: &Path, sidecar: &Path, moving: &HashSet<String>) -> bool {
        let Some(folder) = photo.parent() else {
            return false;
        };
        let folder_key = path_key(folder);
        if self.read.insert(folder_key.clone()) {
            for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                let path = entry.path();
                if review_xmp::storage(&path) == Storage::Sidecar {
                    let stem = stem(&path);
                    self.by_stem.entry((folder_key.clone(), stem)).or_default().push(path);
                }
            }
        }
        let own = path_key(photo);
        self.by_stem
            .get(&(folder_key, stem(photo)))
            .into_iter()
            .flatten()
            .any(|other| {
                let key = path_key(other);
                key != own && !moving.contains(&key) && review_xmp::sidecar_path(other) == sidecar
            })
    }
}
fn stem(path: &Path) -> String {
    path.file_stem().unwrap_or_default().to_string_lossy().to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("photo-viewer-transfer-{}-{unique}-{name}", std::process::id()));
        std::fs::create_dir_all(root.join("from")).unwrap();
        std::fs::create_dir_all(root.join("to")).unwrap();
        root
    }
    fn write(path: &Path, text: &str) {
        std::fs::write(path, text).unwrap();
    }
    fn read(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap()
    }

    #[test]
    fn moving_takes_the_sidecar_and_never_overwrites() {
        let root = folder("move");
        let (from, to) = (root.join("from"), root.join("to"));
        write(&from.join("a.cr2"), "raw a");
        write(&from.join("a.xmp"), "rating a");
        write(&from.join("b.jpg"), "jpeg b");
        write(&from.join("c.jpg"), "new c");
        write(&to.join("c.jpg"), "old c");
        let photos = [from.join("a.cr2"), from.join("b.jpg"), from.join("c.jpg")];
        let report = run(Mode::Move, &photos, &to);
        assert_eq!(report.done, vec![(from.join("a.cr2"), to.join("a.cr2")), (from.join("b.jpg"), to.join("b.jpg"))]);
        assert_eq!(report.skipped, vec![from.join("c.jpg")]);
        assert!(report.failed.is_empty(), "{:?}", report.failed);
        assert_eq!(read(&to.join("a.xmp")), "rating a", "the sidecar went along");
        assert!(!from.join("a.cr2").exists() && !from.join("a.xmp").exists());
        assert_eq!(read(&to.join("c.jpg")), "old c", "an existing file is never replaced");
        assert_eq!(read(&from.join("c.jpg")), "new c", "and the skipped photo stays");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_jpeg_twin_leaves_the_raw_sidecar_and_a_shared_sidecar_is_copied() {
        let root = folder("twins");
        let (from, to) = (root.join("from"), root.join("to"));
        write(&from.join("d.nef"), "raw d");
        write(&from.join("d.jpg"), "jpeg d");
        write(&from.join("d.xmp"), "rating d");
        write(&from.join("e.cr3"), "raw e");
        write(&from.join("e.heic"), "heic e");
        write(&from.join("e.xmp"), "rating e");
        // The JPEG keeps its rating inside; the RAW's sidecar stays with the RAW.
        let report = run(Mode::Move, &[from.join("d.jpg")], &to);
        assert_eq!(report.done.len(), 1);
        assert!(from.join("d.xmp").exists() && !to.join("d.xmp").exists());
        // The RAW moves; the HEIC beside it still needs the shared sidecar.
        let report = run(Mode::Move, &[from.join("e.cr3")], &to);
        assert_eq!(report.done.len(), 1);
        assert_eq!(read(&from.join("e.xmp")), "rating e");
        assert_eq!(read(&to.join("e.xmp")), "rating e");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn copying_keeps_the_originals_and_a_pair_shares_one_sidecar() {
        let root = folder("copy");
        let (from, to) = (root.join("from"), root.join("to"));
        write(&from.join("f.arw"), "raw f");
        write(&from.join("f.heif"), "heif f");
        write(&from.join("f.xmp"), "rating f");
        let taken = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        std::fs::File::options().write(true).open(from.join("f.arw")).unwrap().set_modified(taken).unwrap();
        let photos = [from.join("f.arw"), from.join("f.heif")];
        let report = run(Mode::Copy, &photos, &to);
        let modified = |path: &Path| std::fs::metadata(path).unwrap().modified().unwrap();
        assert_eq!(modified(&to.join("f.arw")), taken, "the copy keeps the modified date");
        assert_eq!(report.done.len(), 2, "{report:?}");
        assert!(report.skipped.is_empty());
        for name in ["f.arw", "f.heif", "f.xmp"] {
            assert_eq!(read(&from.join(name)), read(&to.join(name)));
        }
        // Into the folder it is already in: nothing happens.
        let report = run(Mode::Copy, &[from.join("f.arw")], &from);
        assert_eq!(report.skipped, vec![from.join("f.arw")]);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_taken_sidecar_name_skips_the_photo() {
        let root = folder("sidecar-taken");
        let (from, to) = (root.join("from"), root.join("to"));
        write(&from.join("g.orf"), "raw g");
        write(&from.join("g.xmp"), "rating g");
        write(&to.join("g.xmp"), "another photo's rating");
        let report = run(Mode::Move, &[from.join("g.orf")], &to);
        assert_eq!(report.skipped, vec![from.join("g.orf")]);
        assert!(from.join("g.orf").exists() && !to.join("g.orf").exists());
        assert_eq!(read(&to.join("g.xmp")), "another photo's rating");
        std::fs::remove_dir_all(root).unwrap();
    }
}
