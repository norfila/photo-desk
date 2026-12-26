//! Saving into the user's photos, copying and moving them on macOS and Linux.
//!
//! A photo's name stands for a whole file at every moment: what is new is
//! written beside it under a hidden name, and takes the name in one step when
//! it is complete and on the disk. What the file system knows about a photo
//! besides its contents (dates, rights, tags and notes) is carried over
//! before that. Where it cannot be, the photo stays as it is, and the app
//! says why.

use rustix::io::Errno;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File, Metadata};
use std::io::{self, Read, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Writes a photo or its sidecar: the new version of one that `exists`, or a
/// new one where there is none yet.
pub fn save(file: &Path, bytes: &[u8], exists: bool) -> io::Result<()> {
    if !exists {
        let mut temporary = Temporary::beside(file);
        write(File::options().write(true).create_new(true).open(&temporary.path)?, bytes)?;
        return temporary.become_new(file);
    }
    // A link stays one: the photo it leads to changes.
    let file = &fs::canonicalize(file)?;
    // Refused for a photo that is write-protected or locked and on a disk
    // that is. To replace it, the folder's consent alone would do.
    drop(File::options().write(true).open(file).map_err(protected)?);
    let mut temporary = Temporary::beside(file);
    // Nobody else reads it before it has the photo's own rights.
    write(File::options().write(true).create_new(true).mode(0o600).open(&temporary.path)?, bytes)?;
    carry_over(file, &temporary.path, true)?;
    sync(&File::open(&temporary.path)?)?;
    fs::rename(&temporary.path, file)?;
    temporary.named = true;
    Ok(())
}
/// The same error, and what it means for a photo that is there.
fn protected(error: io::Error) -> io::Error {
    if error.kind() != io::ErrorKind::PermissionDenied {
        return error;
    }
    io::Error::new(error.kind(), crate::lang::t("error.write_protected"))
}
fn write(mut file: File, bytes: &[u8]) -> io::Result<()> {
    file.write_all(bytes)?;
    sync(&file)
}

/// Copies a photo; one that is already at `to` stays as it is.
pub fn copy_file(from: &Path, to: &Path) -> io::Result<()> {
    copied(from, to, |file| Ok(rustix::fs::fsync(file)?))?.become_new(to)?;
    protect_again(from, to);
    Ok(())
}

/// Moves a photo; one that is already at `to` stays as it is.
pub fn move_file(from: &Path, to: &Path) -> io::Result<()> {
    match rename_new(from, to) {
        Err(error) if error.kind() == io::ErrorKind::CrossesDevices => move_across(from, to, |_| {}),
        result => result,
    }
}
/// Moves a photo to another disk: a copy is made and compared, and only then
/// the original goes. If it cannot be deleted, both are there afterwards.
/// `meanwhile` is for tests.
fn move_across(from: &Path, to: &Path, meanwhile: impl FnOnce(&Path)) -> io::Result<()> {
    let version = |path: &Path| fs::metadata(path).map(|data| (data.len(), data.modified().ok(), data.ino()));
    let before = version(from)?;
    if !can_be_deleted(from)? {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, crate::lang::t("transfer.original_kept")));
    }
    let mut copy = copied(from, to, sync)?;
    meanwhile(&copy.path);
    if !same_contents(from, &copy.path)? || version(from)? != before {
        return Err(io::Error::other(crate::lang::t("transfer.copy_differs")));
    }
    copy.become_new(to)?;
    if let Some(folder) = to.parent() {
        // The name has to be on the disk too, where a disk can say so.
        let _ = File::open(folder).and_then(|folder| sync(&folder));
    }
    let _ = fs::remove_file(from);
    Ok(())
}
/// Whether the folder lets go of the file, as far as that can be asked.
fn can_be_deleted(file: &Path) -> io::Result<bool> {
    use rustix::fs::{Access, access};
    let folder = file.parent().unwrap_or(Path::new("/"));
    Ok(access(folder, Access::WRITE_OK | Access::EXEC_OK).is_ok() && !is_locked(&fs::symlink_metadata(file)?))
}

/// A whole copy of `from` beside where it is to be, with everything that
/// belongs to it, `on_the_disk` as asked for.
fn copied(from: &Path, to: &Path, on_the_disk: impl Fn(&File) -> io::Result<()>) -> io::Result<Temporary> {
    let temporary = Temporary::beside(to);
    fs::copy(from, &temporary.path)?;
    // The copy may have the original's protection already, which would keep
    // the rest away from it.
    unprotect(&temporary.path)?;
    let data = fs::metadata(from)?;
    carry_over(from, &temporary.path, false)?;
    let file = File::open(&temporary.path)?;
    let mut times = fs::FileTimes::new();
    if let Ok(time) = data.modified() {
        times = times.set_modified(time);
    }
    if let Ok(time) = data.accessed() {
        times = times.set_accessed(time);
    }
    #[cfg(target_os = "macos")]
    if let Ok(time) = data.created() {
        times = std::os::macos::fs::FileTimesExt::set_created(times, time);
    }
    file.set_times(times).or_else(not_kept_there)?;
    on_the_disk(&file)?;
    Ok(temporary)
}

/// A file with a hidden name beside the one it is to become. It is deleted,
/// unless it took that name.
struct Temporary {
    path: PathBuf,
    named: bool,
}
impl Temporary {
    fn beside(file: &Path) -> Self {
        static UNIQUE: AtomicU64 = AtomicU64::new(0);
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        // A name has room for 255 bytes, and this one has more to say.
        let mut length = name.len().min(200);
        while !name.is_char_boundary(length) {
            length -= 1;
        }
        let number = UNIQUE.fetch_add(1, Ordering::Relaxed);
        let name = format!(".{}.{}-{number}.photo-viewer-tmp", &name[..length], std::process::id());
        Self { path: file.with_file_name(name), named: false }
    }
    /// Takes the name `to`, unless a file has it already.
    fn become_new(&mut self, to: &Path) -> io::Result<()> {
        rename_new(&self.path, to)?;
        self.named = true;
        Ok(())
    }
}
impl Drop for Temporary {
    fn drop(&mut self) {
        if !self.named {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Gives a file another name on the same disk, and fails with
/// `AlreadyExists` when there is one of that name.
fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
        // A memory card or a disk in the network may not know this way.
        Err(error) if unknown_there(error) => {}
        result => return Ok(result?),
    }
    match fs::hard_link(from, to) {
        Ok(()) => return fs::remove_file(from),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Err(error),
        Err(_) => {}
    }
    if fs::symlink_metadata(to).is_ok() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    fs::rename(from, to)
}

/// Waits until a file is on the disk. Not every disk in the network knows the
/// strict way, which also empties the disk's own memory.
pub fn sync(file: &File) -> io::Result<()> {
    file.sync_all().or_else(|_| Ok(rustix::fs::fsync(file)?))
}

fn same_contents(left: &Path, right: &Path) -> io::Result<bool> {
    let (mut left, mut right) = (File::open(left)?, File::open(right)?);
    // Read the copy from the disk, not from what is still in memory.
    #[cfg(target_os = "macos")]
    let _ = rustix::fs::fcntl_nocache(&right, true);
    #[cfg(not(target_os = "macos"))]
    let _ = rustix::fs::fadvise(&right, 0, None, rustix::fs::Advice::DontNeed);
    let (mut one, mut other) = (vec![0; 1 << 20], vec![0; 1 << 20]);
    loop {
        let (first, second) = (fill(&mut left, &mut one)?, fill(&mut right, &mut other)?);
        if one[..first] != other[..second] {
            return Ok(false);
        }
        if first == 0 {
            return Ok(true);
        }
    }
}
/// Reads until `buffer` is full or the file ends.
fn fill(file: &mut File, buffer: &mut [u8]) -> io::Result<usize> {
    let mut length = 0;
    while length < buffer.len() {
        match file.read(&mut buffer[length..]) {
            Ok(0) => break,
            Ok(more) => length += more,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(length)
}

/// Gives `to` what the file system knows about `from` besides its contents
/// and the dates of its use and change. In the same place (`here`) all of it
/// has to work. Elsewhere, a disk that knows no rights or notes takes what
/// it can.
fn carry_over(from: &Path, to: &Path, here: bool) -> io::Result<()> {
    let (data, now) = (fs::metadata(from)?, fs::metadata(to)?);
    let bear = |result: io::Result<()>| if here { result } else { result.or_else(not_kept_there) };
    // Rights come last, as they may keep the rest away.
    for name in attribute_names(from)?.into_iter().filter(|name| *name != RIGHTS) {
        let value = attribute(from, &name)?;
        if attribute(to, &name).ok().as_ref() != Some(&value) {
            let result = set_attribute(to, &name, &value);
            if !written_by_the_system(&name) {
                bear(result)?;
            }
        }
    }
    #[cfg(target_os = "macos")]
    if let (true, Ok(created)) = (here, data.created()) {
        let times = std::os::macos::fs::FileTimesExt::set_created(fs::FileTimes::new(), created);
        File::open(to)?.set_times(times).or_else(not_kept_there)?;
    }
    if (data.uid(), data.gid()) != (now.uid(), now.gid()) {
        // Another user's photo cannot be given back to them. The group can,
        // if this user belongs to it, and its rights stay the same.
        let _ = std::os::unix::fs::chown(to, None, Some(data.gid()));
        let _ = std::os::unix::fs::chown(to, Some(data.uid()), None);
    }
    if data.permissions().mode() != fs::metadata(to)?.permissions().mode() {
        let result = fs::set_permissions(to, data.permissions());
        // A disk without rights says that it is not allowed to have any.
        if here { result? }
    }
    bear(carry_rights(from, to))?;
    carry_flags(&data, to)
}
/// What a disk does not keep is no reason to do without the rest.
fn not_kept_there(error: io::Error) -> io::Result<()> {
    let errno = error.raw_os_error().map(Errno::from_raw_os_error);
    if errno.is_some_and(unknown_there) { Ok(()) } else { Err(error) }
}
/// How a disk says that it does not have what it was asked for.
fn unknown_there(error: Errno) -> bool {
    [Errno::NOTSUP, Errno::OPNOTSUPP, Errno::NOSYS, Errno::INVAL].contains(&error)
}

/// Linux keeps an access list as an attribute of this name.
const RIGHTS: &str = "system.posix_acl_access";

fn attribute_names(path: &Path) -> io::Result<Vec<OsString>> {
    let names = match whole(|buffer| rustix::fs::listxattr(path, buffer)) {
        Ok(names) => names,
        Err(error) => return not_kept_there(error).map(|()| Vec::new()),
    };
    let names = names.split(|byte| *byte == 0).filter(|name| !name.is_empty());
    Ok(names.map(|name| OsString::from_vec(name.to_vec())).collect())
}
fn attribute(path: &Path, name: &OsStr) -> io::Result<Vec<u8>> {
    whole(|buffer| rustix::fs::getxattr(path, name, buffer))
}
/// Reads into a buffer that grows until something of it stays free. Asking
/// for the length first is shorter, but a Mac answers 0 on a memory card.
fn whole(read: impl Fn(&mut [u8]) -> rustix::io::Result<usize>) -> io::Result<Vec<u8>> {
    let mut buffer = vec![0; 4096];
    loop {
        match read(&mut buffer) {
            Ok(length) if length < buffer.len() => {
                buffer.truncate(length);
                return Ok(buffer);
            }
            Ok(_) | Err(Errno::RANGE) => buffer.resize(buffer.len() * 4, 0),
            Err(error) => return Err(error.into()),
        }
    }
}
fn set_attribute(path: &Path, name: &OsStr, value: &[u8]) -> io::Result<()> {
    Ok(rustix::fs::setxattr(path, name, value, rustix::fs::XattrFlags::empty())?)
}
/// Attributes the system gives a file itself. Some of them it takes from
/// nobody else.
fn written_by_the_system(name: &OsStr) -> bool {
    let name = name.as_bytes();
    if cfg!(target_os = "macos") {
        [&b"com.apple.provenance"[..], b"com.apple.macl", b"com.apple.quarantine"].contains(&name) || name.starts_with(b"com.apple.lastuseddate")
    } else {
        !name.starts_with(b"user.") && name != RIGHTS.as_bytes()
    }
}

#[cfg(not(target_os = "macos"))]
fn carry_rights(from: &Path, to: &Path) -> io::Result<()> {
    match attribute(from, OsStr::new(RIGHTS)) {
        Ok(list) => set_attribute(to, OsStr::new(RIGHTS), &list),
        // It has none. The folder may have given one to the new file.
        Err(_) => {
            let _ = rustix::fs::removexattr(to, RIGHTS);
            Ok(())
        }
    }
}
#[cfg(not(target_os = "macos"))]
fn carry_flags(_from: &Metadata, _to: &Path) -> io::Result<()> {
    Ok(())
}
#[cfg(not(target_os = "macos"))]
fn is_locked(_data: &Metadata) -> bool {
    false
}
/// Lets the copy of a write-protected photo take what belongs to it.
#[cfg(not(target_os = "macos"))]
fn unprotect(copy: &Path) -> io::Result<()> {
    fs::set_permissions(copy, fs::Permissions::from_mode(0o600)).or_else(|_| Ok(()))
}
#[cfg(not(target_os = "macos"))]
fn protect_again(_from: &Path, _to: &Path) {}

#[cfg(target_os = "macos")]
use mac::{carry_flags, carry_rights, is_locked, protect_again, unprotect};

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use std::ffi::{CString, c_char, c_int, c_void};
    use std::os::macos::fs::MetadataExt;

    unsafe extern "C" {
        fn chflags(path: *const c_char, flags: u32) -> c_int;
        fn acl_get_file(path: *const c_char, kind: c_int) -> *mut c_void;
        fn acl_set_file(path: *const c_char, kind: c_int, list: *mut c_void) -> c_int;
        fn acl_init(count: c_int) -> *mut c_void;
        fn acl_free(list: *mut c_void) -> c_int;
    }
    /// The Finder's lock and the one for adding only, the user's and the
    /// administrator's.
    const LOCKS: u32 = 0x2 | 0x4 | 0x2_0000 | 0x4_0000;
    const USER_LOCKS: u32 = 0x2 | 0x4;
    /// What else is the user's to set: hidden, and not to be backed up.
    const CARRIED: u32 = 0x8000 | 0x1;

    fn text(path: &Path) -> io::Result<CString> {
        Ok(CString::new(path.as_os_str().as_bytes())?)
    }
    fn set_flags(path: &Path, flags: u32) -> io::Result<()> {
        // SAFETY: a text that lives through the call.
        if unsafe { chflags(text(path)?.as_ptr(), flags) } == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
    }
    pub fn is_locked(data: &Metadata) -> bool {
        data.st_flags() & LOCKS != 0
    }
    /// The copy of a locked photo cannot take its name before it is unlocked.
    pub fn unprotect(copy: &Path) -> io::Result<()> {
        let flags = fs::symlink_metadata(copy)?.st_flags();
        if flags & USER_LOCKS != 0 { set_flags(copy, flags & !USER_LOCKS) } else { Ok(()) }
    }
    /// The copy of a locked photo is locked too, as in the Finder.
    pub fn protect_again(from: &Path, to: &Path) {
        if let (Ok(from), Ok(now)) = (fs::metadata(from), fs::symlink_metadata(to)) {
            if from.st_flags() & USER_LOCKS != 0 {
                let _ = set_flags(to, now.st_flags() | from.st_flags() & USER_LOCKS);
            }
        }
    }
    pub fn carry_flags(from: &Metadata, to: &Path) -> io::Result<()> {
        let now = fs::symlink_metadata(to)?.st_flags();
        let wanted = now & !CARRIED | from.st_flags() & CARRIED;
        if wanted == now { Ok(()) } else { set_flags(to, wanted).or_else(not_kept_there) }
    }

    /// The rights beyond those of the mode.
    struct List(*mut c_void);
    impl List {
        const EXTENDED: c_int = 0x100;
        /// `None` for a file that has none, or a disk that knows none.
        fn of(path: &Path) -> io::Result<Option<Self>> {
            // SAFETY: a text that lives through the call; what comes back is
            // freed below.
            let list = unsafe { acl_get_file(text(path)?.as_ptr(), Self::EXTENDED) };
            Ok((!list.is_null()).then_some(Self(list)))
        }
        fn empty() -> Self {
            // SAFETY: takes no more than a number.
            Self(unsafe { acl_init(1) })
        }
    }
    impl Drop for List {
        fn drop(&mut self) {
            // SAFETY: made by one of the functions above, and used by nobody else.
            unsafe { acl_free(self.0) };
        }
    }
    pub fn carry_rights(from: &Path, to: &Path) -> io::Result<()> {
        let list = match (List::of(from)?, List::of(to)?) {
            (None, None) => return Ok(()),
            // The folder has given some to the new file.
            (None, Some(_)) => List::empty(),
            (Some(list), _) => list,
        };
        // SAFETY: a text and a list that live through the call.
        if unsafe { acl_set_file(text(to)?.as_ptr(), List::EXTENDED, list.0) } == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
    }
}

#[cfg(test)]
#[path = "files_tests.rs"]
mod tests;
