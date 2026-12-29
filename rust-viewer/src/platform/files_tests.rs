//! What must hold when the app writes into the user's photos, copies or
//! moves them: tried with made-up photos, on a Mac also on small disks of
//! every kind it can write.

use super::*;
use crate::review_xmp::{self, Edit};
use crate::transfer::{self, Mode};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::PathBuf;
use std::process::Command;
use std::time::{Instant, UNIX_EPOCH};

/// A folder of its own for one test, deleted at the end.
struct Folder(PathBuf);
impl Folder {
    fn new(name: &str) -> Self {
        static NUMBER: AtomicU64 = AtomicU64::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().canonicalize().unwrap().join(format!("photo-desk-files-{name}-{}-{number}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }
}
impl std::ops::Deref for Folder {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        // What a test has protected goes level by level.
        for _ in 0..3 {
            if fs::remove_dir_all(&self.0).is_ok() || cfg!(not(target_os = "macos")) {
                return;
            }
            for (program, arguments) in [("/usr/bin/chflags", ["-R", "nouchg"]), ("/bin/chmod", ["-R", "-N"]), ("/bin/chmod", ["-R", "u+rwX"])] {
                let _ = Command::new(program).args(arguments).arg(&self.0).output();
            }
        }
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn picture(path: &Path) {
    let made = image::RgbImage::from_fn(160, 120, |x, y| image::Rgb([(x * 3) as u8, (y * 5) as u8, (x * y) as u8]));
    made.save(path).unwrap();
}
/// The coded picture without the metadata around it: a JPEG from its first
/// table on, a PNG's picture chunks, a TIFF's strips.
fn picture_data(path: &Path) -> Vec<u8> {
    let bytes = fs::read(path).unwrap();
    match path.extension().unwrap().to_str().unwrap() {
        "png" => {
            let (mut at, mut data) = (8, Vec::new());
            while at < bytes.len() {
                let length = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
                if &bytes[at + 4..at + 8] == b"IDAT" {
                    data.extend_from_slice(&bytes[at + 8..at + 8 + length]);
                }
                at += length + 12;
            }
            data
        }
        "tif" => bytes[8..8 + 160 * 120 * 3].to_vec(),
        _ => {
            let table = bytes.windows(2).position(|marker| marker == [0xff, 0xdb]).unwrap();
            bytes[table..].to_vec()
        }
    }
}
fn rate(path: &Path, rating: u8) -> Result<(), String> {
    let (_, failed) = review_xmp::write_parts(path, &Edit { review: Some((rating, "pick".into())), ..Default::default() });
    failed.first().map_or(Ok(()), |(_, error)| Err(crate::platform::reason(error)))
}
fn rating(path: &Path) -> Option<u8> {
    review_xmp::read_file(path).unwrap().0.rating
}
/// Every name in the folder, hidden ones too.
fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}
fn run(program: &str, arguments: &[&str], path: &Path) {
    let output = Command::new(program).args(arguments).arg(path).output().unwrap();
    assert!(output.status.success(), "{program} {arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
}

/// A day in the past, on an even second: older memory cards know no others.
fn past() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_700_000_000)
}
/// Everything about a file besides what is in it.
#[derive(Clone, Debug, PartialEq)]
struct Around {
    mode: u32,
    group: u32,
    /// Each with its length and a sum of its contents, apart from the ones
    /// only the system writes.
    attributes: Vec<(String, usize, u64)>,
    /// The rights beyond those of the mode, as the system writes them.
    rights: String,
    #[cfg(target_os = "macos")]
    hidden: bool,
    #[cfg(target_os = "macos")]
    created: SystemTime,
}
fn around(path: &Path) -> Around {
    let data = fs::metadata(path).unwrap();
    // Some disks keep there that a file is hidden, and nothing else.
    let only_hidden = |name: &OsStr| {
        let mut value = attribute(path, name).unwrap();
        name == "com.apple.FinderInfo" && value.len() == 32 && {
            value[8] &= !0x40;
            value == [0; 32]
        }
    };
    let mut attributes: Vec<(String, usize, u64)> = attribute_names(path)
        .unwrap()
        .into_iter()
        .filter(|name| !written_by_the_system(name) && !only_hidden(name))
        .map(|name| {
            let value = attribute(path, &name).unwrap();
            let sum = value.iter().fold(7_u64, |sum, byte| sum.wrapping_mul(31).wrapping_add(u64::from(*byte)));
            (name.to_string_lossy().into_owned(), value.len(), sum)
        })
        .collect();
    attributes.sort();
    let rights = if cfg!(target_os = "macos") {
        let listed = Command::new("/bin/ls").arg("-lde").arg(path).output().unwrap();
        String::from_utf8_lossy(&listed.stdout).lines().skip(1).map(|line| format!("{}\n", line.trim())).collect()
    } else {
        String::new()
    };
    Around {
        mode: data.permissions().mode() & 0o7777,
        group: data.gid(),
        attributes,
        rights,
        #[cfg(target_os = "macos")]
        hidden: std::os::macos::fs::MetadataExt::st_flags(&data) & 0x8000 != 0,
        #[cfg(target_os = "macos")]
        created: data.created().unwrap(),
    }
}
/// Gives a photo everything a file can have: old dates, rights of its own,
/// tags and notes, and that it is hidden.
fn decorate(path: &Path) {
    set_attribute(path, "user.note", b"from the archive");
    if cfg!(target_os = "macos") {
        // A red tag as the Finder writes it, and an attribute without text.
        let tag = b"bplist00\xa1\x01URed\n6\x08\n\0\0\0\0\0\0\x01\x01\0\0\0\0\0\0\0\x02\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x10";
        set_attribute(path, "com.apple.metadata:_kMDItemUserTags", tag);
        set_attribute(path, "com.example.empty", b"");
        set_attribute(path, "com.apple.ResourceFork", &[3; 70_000]);
        run("/bin/chmod", &["+a", "everyone allow readattr"], path);
        run("/usr/bin/chflags", &["hidden"], path);
    } else {
        // One more user may read it: the kernel's form of an access list.
        let mut list = 2_u32.to_le_bytes().to_vec();
        for (kind, rights, id) in [(1_u16, 6_u16, u32::MAX), (2, 4, 12_345), (4, 4, u32::MAX), (0x10, 4, u32::MAX), (0x20, 0, u32::MAX)] {
            list.extend_from_slice(&kind.to_le_bytes());
            list.extend_from_slice(&rights.to_le_bytes());
            list.extend_from_slice(&id.to_le_bytes());
        }
        set_attribute(path, "system.posix_acl_access", &list);
    }
    fs::set_permissions(path, fs::Permissions::from_mode(0o640)).unwrap();
    let times = fs::FileTimes::new().set_modified(past()).set_accessed(past());
    #[cfg(target_os = "macos")]
    let times = std::os::macos::fs::FileTimesExt::set_created(times, past() - Duration::from_secs(400 * 86_400));
    fs::File::options().write(true).open(path).unwrap().set_times(times).unwrap();
}
fn set_attribute(path: &Path, name: &str, value: &[u8]) {
    rustix::fs::setxattr(path, name, value, rustix::fs::XattrFlags::empty()).unwrap_or_else(|error| panic!("{name}: {error}"));
}

#[test]
fn a_rating_changes_nothing_else_about_a_photo() {
    let folder = Folder::new("rating");
    for name in ["Größe 1.jpg", "b.png", "c.tif"] {
        let photo = folder.join(name);
        picture(&photo);
        decorate(&photo);
        let (data, before) = (picture_data(&photo), around(&photo));
        let start = SystemTime::now() - Duration::from_secs(2);
        for stars in [4, 2] {
            rate(&photo, stars).unwrap();
            assert_eq!(rating(&photo), Some(stars), "{name}");
            assert_eq!(picture_data(&photo), data, "{name}: the picture is the same to the byte");
            assert_eq!(around(&photo), before, "{name}");
        }
        assert!(fs::metadata(&photo).unwrap().modified().unwrap() > start, "{name}: changed now, as other programs should see");
    }
    assert_eq!(names(&folder).len(), 3, "nothing is left beside them: {:?}", names(&folder));
}

#[test]
fn a_sidecar_keeps_what_the_file_system_says_about_it() {
    let folder = Folder::new("sidecar");
    let (photo, sidecar) = (folder.join("a.cr2"), folder.join("a.xmp"));
    fs::write(&photo, b"raw").unwrap();
    rate(&photo, 3).unwrap();
    decorate(&sidecar);
    let before = around(&sidecar);
    rate(&photo, 5).unwrap();
    assert_eq!((rating(&photo), around(&sidecar)), (Some(5), before));
    assert_eq!(fs::read(&photo).unwrap(), b"raw", "the RAW file itself is never written");
    assert_eq!(names(&folder), ["a.cr2", "a.xmp"]);
}

#[test]
fn a_linked_photo_stays_a_link() {
    let folder = Folder::new("link");
    let (inside, photo, link) = (folder.join("album"), folder.join("original.jpg"), folder.join("album/linked.jpg"));
    fs::create_dir_all(&inside).unwrap();
    picture(&photo);
    std::os::unix::fs::symlink("../original.jpg", &link).unwrap();
    rate(&link, 4).unwrap();
    assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
    assert_eq!((rating(&photo), rating(&link)), (Some(4), Some(4)));
    assert_eq!((names(&inside), names(&folder)), (vec!["linked.jpg".into()], vec!["album".into(), "original.jpg".into()]));
}

#[test]
fn a_photo_with_the_longest_name_can_be_saved_and_copied() {
    let folder = Folder::new("long");
    fs::create_dir_all(folder.join("to")).unwrap();
    // 255 bytes, the most every file system takes; in one name with letters
    // that need several.
    for name in [format!("{}.jpg", "a".repeat(251)), format!("{}{}.jpg", "a".repeat(255 - 4 - 80 * 3), "写".repeat(80))] {
        assert_eq!(name.len(), 255);
        let photo = folder.join(&name);
        picture(&photo);
        rate(&photo, 1).unwrap();
        assert_eq!(rating(&photo), Some(1));
        copy_file(&photo, &folder.join("to").join(&name)).unwrap();
        assert_eq!(fs::read(&photo).unwrap(), fs::read(folder.join("to").join(&name)).unwrap());
    }
}

/// A photo nobody may write is not replaced, though the folder would allow
/// it: it stays as it is, and the app hears why.
#[test]
fn a_protected_photo_stays_as_it_is() {
    let folder = Folder::new("protected");
    let photo = folder.join("a.jpg");
    picture(&photo);
    let before = fs::read(&photo).unwrap();
    let unchanged = |what: &str, why: &str| {
        assert_eq!(rate(&photo, 5), Err(crate::lang::t(why).to_owned()), "{what}");
        assert_eq!(fs::read(&photo).unwrap(), before, "{what}");
        assert_eq!(names(&folder), ["a.jpg"], "{what}");
    };
    // The administrator may write everything: then these say nothing.
    if rustix::process::geteuid().is_root() {
        println!("left out: run by the administrator");
        return;
    }
    fs::set_permissions(&photo, fs::Permissions::from_mode(0o444)).unwrap();
    unchanged("write-protected", "error.write_protected");
    assert_eq!(fs::metadata(&photo).unwrap().permissions().mode() & 0o777, 0o444);
    fs::set_permissions(&photo, fs::Permissions::from_mode(0o644)).unwrap();
    fs::set_permissions(&*folder, fs::Permissions::from_mode(0o555)).unwrap();
    unchanged("in a folder nothing can be added to", "error.replace_protected");
    fs::set_permissions(&*folder, fs::Permissions::from_mode(0o755)).unwrap();
    #[cfg(target_os = "macos")]
    {
        run("/usr/bin/chflags", &["uchg"], &photo);
        unchanged("locked in the Finder", "error.write_protected");
        run("/usr/bin/chflags", &["nouchg"], &photo);
    }
    rate(&photo, 5).unwrap();
    assert_eq!(rating(&photo), Some(5), "and now it can be saved");
}

#[test]
fn copying_keeps_dates_rights_and_tags_and_replaces_nothing() {
    let folder = Folder::new("copy");
    let (from, to) = (folder.join("a.jpg"), folder.join("to/a.jpg"));
    fs::create_dir_all(folder.join("to")).unwrap();
    picture(&from);
    decorate(&from);
    copy_file(&from, &to).unwrap();
    assert_eq!(fs::read(&from).unwrap(), fs::read(&to).unwrap());
    assert_eq!(around(&from), around(&to));
    let modified = |path: &Path| fs::metadata(path).unwrap().modified().unwrap();
    assert_eq!((modified(&from), modified(&to)), (past(), past()));
    assert_ne!(fs::metadata(&from).unwrap().ino(), fs::metadata(&to).unwrap().ino(), "a file of its own");
    // Another file of that name, and a link that leads nowhere, stay.
    fs::write(&to, b"another photo").unwrap();
    assert_eq!(copy_file(&from, &to).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(move_file(&from, &to).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read(&to).unwrap(), b"another photo");
    let link = folder.join("to/b.jpg");
    std::os::unix::fs::symlink("nowhere", &link).unwrap();
    assert_eq!(copy_file(&from, &link).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(move_file(&from, &link).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(names(&folder.join("to")), ["a.jpg", "b.jpg"]);
    assert!(from.exists());
    // Moving within a disk is a new name for the same file.
    let moved = folder.join("to/c.jpg");
    let (before, number) = (around(&from), fs::metadata(&from).unwrap().ino());
    move_file(&from, &moved).unwrap();
    assert_eq!((around(&moved), fs::metadata(&moved).unwrap().ino(), from.exists()), (before, number, false));
}

/// A disk may put in dates of its own when the contents arrive there.
#[test]
fn a_copy_has_its_dates_also_where_a_disk_puts_in_others() {
    let folder = Folder::new("dates");
    let (photo, to) = (folder.join("a.jpg"), folder.join("b.jpg"));
    picture(&photo);
    decorate(&photo);
    let modified = |path: &Path| fs::metadata(path).unwrap().modified().unwrap();
    let mut copy = copied(&photo, &to, |file| {
        let times = fs::FileTimes::new().set_modified(SystemTime::now());
        #[cfg(target_os = "macos")]
        let times = std::os::macos::fs::FileTimesExt::set_created(times, SystemTime::now());
        file.set_times(times)
    })
    .unwrap();
    assert_ne!(modified(&copy.path), past());
    copy.become_new(&to).unwrap();
    assert_eq!((modified(&to), around(&to)), (past(), around(&photo)));
}

#[test]
fn a_protected_photo_is_copied_with_its_protection() {
    let folder = Folder::new("copy-protected");
    fs::create_dir_all(folder.join("to")).unwrap();
    let from = folder.join("a.jpg");
    picture(&from);
    fs::set_permissions(&from, fs::Permissions::from_mode(0o444)).unwrap();
    copy_file(&from, &folder.join("to/a.jpg")).unwrap();
    assert_eq!(fs::metadata(folder.join("to/a.jpg")).unwrap().permissions().mode() & 0o777, 0o444);
    #[cfg(target_os = "macos")]
    {
        let locked = |path: &Path| std::os::macos::fs::MetadataExt::st_flags(&fs::metadata(path).unwrap()) & 2 != 0;
        run("/usr/bin/chflags", &["uchg"], &from);
        let to = folder.join("to/b.jpg");
        copy_file(&from, &to).unwrap();
        assert!(locked(&from) && locked(&to));
        assert_eq!(fs::read(&from).unwrap(), fs::read(&to).unwrap());
        assert!(move_file(&from, &folder.join("to/c.jpg")).is_err(), "a locked photo is not moved");
        assert!(from.exists());
        for path in [&from, &to] {
            run("/usr/bin/chflags", &["nouchg"], path);
        }
    }
    assert!(names(&folder.join("to")).iter().all(|name| !name.starts_with('.')), "{:?}", names(&folder.join("to")));
}

/// The program is ended the hard way while it saves again and again: the
/// photo is always one of the two whole versions.
#[test]
fn a_photo_is_whole_whenever_the_program_ends() {
    let folder = Folder::new("killed");
    let (photo, versions) = (folder.join("a.jpg"), [vec![1_u8; 3_000_000], vec![2_u8; 2_000_000]]);
    fs::write(&photo, &versions[0]).unwrap();
    let (mut found, start) = ([0, 0], Instant::now());
    for round in 0..12 {
        let mut child = this_test("a_child_that_saves", &photo).spawn().unwrap();
        // It says when it has begun; then it gets a little time, not always
        // the same.
        while !folder.join("begun").exists() {
            assert!(start.elapsed() < Duration::from_secs(60), "the other program did not begin");
            std::thread::sleep(Duration::from_millis(2));
        }
        std::thread::sleep(Duration::from_millis(3 + round * 7));
        child.kill().unwrap();
        child.wait().unwrap();
        fs::remove_file(folder.join("begun")).unwrap();
        let now = fs::read(&photo).unwrap();
        let version = versions.iter().position(|version| *version == now);
        found[version.unwrap_or_else(|| panic!("a damaged photo of {} bytes", now.len()))] += 1;
    }
    assert!(found[0] > 0 || found[1] > 0);
}
#[test]
fn a_child_that_saves() {
    let Some(photo) = std::env::var_os("PHOTO_DESK_TEST_CHILD").map(PathBuf::from) else {
        return;
    };
    fs::write(photo.with_file_name("begun"), b"").unwrap();
    for round in 0_u64.. {
        save(&photo, &if round % 2 == 0 { vec![2_u8; 2_000_000] } else { vec![1_u8; 3_000_000] }, true).unwrap();
    }
}
/// This test program once more, to run one test in a process of its own.
fn this_test(name: &str, path: &Path) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command.args(["--exact", &format!("{}::{name}", module_path!().split_once("::").unwrap().1)]).env("PHOTO_DESK_TEST_CHILD", path);
    command.stdout(std::process::Stdio::null());
    command
}

/// Writing stops in the middle, as on a full disk: the photo stays, nothing
/// is left of the new version, and a copy that is not whole is not there.
#[test]
fn a_write_that_fails_in_the_middle_costs_nothing() {
    let folder = Folder::new("limit");
    picture(&folder.join("a.jpg"));
    fs::write(folder.join("large.jpg"), vec![7; 400_000]).unwrap();
    fs::create_dir_all(folder.join("to")).unwrap();
    let output = this_test("a_child_that_may_write_little", &folder).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    // Nor in folders whose new files are protected as soon as they are there.
    if cfg!(target_os = "macos") {
        for part in [folder.join("to"), folder.to_path_buf()] {
            run("/bin/chmod", &["+a", "everyone deny delete,file_inherit"], &part);
        }
        let output = this_test("a_child_that_may_write_little", &folder).output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    }
}
#[test]
fn a_child_that_may_write_little() {
    let Some(folder) = std::env::var_os("PHOTO_DESK_TEST_CHILD").map(PathBuf::from) else {
        return;
    };
    // No file may become larger than this; more is an error, not the end.
    unsafe extern "C" {
        fn signal(number: i32, action: usize) -> usize;
    }
    const TOO_LARGE: i32 = 25;
    unsafe { signal(TOO_LARGE, 1) };
    let limit = rustix::process::Rlimit { current: Some(1000), maximum: None };
    rustix::process::setrlimit(rustix::process::Resource::Fsize, limit).unwrap();
    let photo = folder.join("a.jpg");
    let before = fs::read(&photo).unwrap();
    assert!(before.len() > 1000);
    assert!(rate(&photo, 5).is_err());
    assert_eq!(fs::read(&photo).unwrap(), before);
    // Some disks copy within themselves without writing: then it is whole.
    let copied = copy_file(&folder.join("large.jpg"), &folder.join("to/large.jpg"));
    if copied.is_ok() {
        assert_eq!(fs::read(folder.join("to/large.jpg")).unwrap(), fs::read(folder.join("large.jpg")).unwrap());
        if cfg!(target_os = "macos") {
            run("/bin/chmod", &["-N"], &folder.join("to/large.jpg"));
        }
        fs::remove_file(folder.join("to/large.jpg")).unwrap();
    }
    assert_eq!((names(&folder), names(&folder.join("to"))), (vec!["a.jpg".into(), "large.jpg".into(), "to".into()], vec![]));
}

/// How far the date of a copy is from its original's after each step, for the
/// message of a test that finds another one.
fn date_after_each_step(from: &Path, to: &Path) -> String {
    let (photo, to) = (&from.join("steps.jpg"), &to.join("steps.jpg"));
    picture(photo);
    decorate(photo);
    let steps = std::cell::RefCell::new(Vec::new());
    let look = |data: io::Result<Metadata>| {
        let step = ["dates given", "on the disk", "named", "looked at again"][steps.borrow().len()];
        let off = data.unwrap().modified().unwrap().duration_since(past()).unwrap_or_else(|error| error.duration());
        steps.borrow_mut().push(format!("{step}: {off:?}"));
    };
    let mut copy = copied(photo, to, |file| {
        look(file.metadata());
        sync(file)?;
        look(file.metadata());
        Ok(())
    })
    .unwrap();
    let original = copy.original.take().unwrap();
    copy.become_new(to).unwrap();
    look(fs::metadata(to));
    keep_dates(to, &original);
    look(fs::metadata(to));
    steps.take().join(", ")
}
/// To another disk: the original goes only when the copy is there, whole and
/// the same.
fn moves_to_another_disk(from: &Path, to: &Path, coarse: bool) {
    assert_ne!(fs::metadata(from).unwrap().dev(), fs::metadata(to).unwrap().dev(), "two disks");
    let photo = from.join("a.jpg");
    picture(&photo);
    decorate(&photo);
    let (bytes, before) = (fs::read(&photo).unwrap(), around(&photo));
    let same = |path: &Path, what: &str| {
        assert_eq!(fs::read(path).unwrap(), bytes, "{what}");
        let (data, now) = (fs::metadata(path).unwrap(), around(path));
        let off = data.modified().unwrap().duration_since(past()).unwrap_or_else(|error| error.duration());
        assert!(off < Duration::from_secs(3), "{what}: the date of the change, {off:?}; step by step: {}", date_after_each_step(from, to));
        assert_eq!(now.attributes, before.attributes, "{what}: tags and notes");
        // A disk for every system knows no rights.
        if !coarse {
            assert_eq!(now, before, "{what}");
        }
        #[cfg(target_os = "macos")]
        {
            let off = now.created.duration_since(before.created).unwrap_or_else(|error| error.duration());
            assert!(off < Duration::from_secs(3), "{what}: the date it was made, {off:?}");
        }
    };
    copy_file(&photo, &to.join("copy.jpg")).unwrap();
    same(&to.join("copy.jpg"), "copied");
    same(&photo, "the original of a copy");

    // A copy that is not the same, and an original that changes meanwhile.
    for tamper in [0, 1] {
        let result = move_across(&photo, &to.join("a.jpg"), |copy| {
            if tamper == 0 {
                let mut bytes = fs::read(copy).unwrap();
                let middle = bytes.len() / 2;
                bytes[middle] ^= 1;
                fs::write(copy, bytes).unwrap();
            } else {
                fs::File::options().append(true).open(&photo).unwrap().set_modified(SystemTime::now()).unwrap();
            }
        });
        assert!(result.is_err(), "{tamper}");
        assert_eq!(fs::read(&photo).unwrap(), bytes, "the original stays");
        assert!(!to.join("a.jpg").exists());
        fs::File::options().append(true).open(&photo).unwrap().set_modified(past()).unwrap();
    }

    // A photo that cannot be deleted where it is does not get a second copy.
    if !rustix::process::geteuid().is_root() {
        fs::set_permissions(from, fs::Permissions::from_mode(0o555)).unwrap();
        let report = transfer::run(Mode::Move, &[photo.clone()], to);
        fs::set_permissions(from, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!((report.done.len(), report.failed.len()), (0, 1), "{report:?}");
        assert!(photo.exists() && !to.join("a.jpg").exists());
    }
    #[cfg(target_os = "macos")]
    {
        run("/usr/bin/chflags", &["uchg"], &photo);
        let report = transfer::run(Mode::Move, &[photo.clone()], to);
        run("/usr/bin/chflags", &["nouchg"], &photo);
        assert_eq!((report.done.len(), report.failed.len()), (0, 1), "{report:?}");
        assert!(photo.exists() && !to.join("a.jpg").exists());
        // Nor one whose rights say so, which is found out before it is copied.
        run("/bin/chmod", &["+a", "everyone deny delete,writeattr,writeextattr"], &photo);
        let error = move_across(&photo, &to.join("a.jpg"), |_| panic!("a copy was made")).unwrap_err();
        assert_eq!(error.to_string(), crate::lang::t("transfer.original_kept"));
        // A copy of it takes these rights along, to a disk that knows any.
        let kept = to.join("kept.jpg");
        copy_file(&photo, &kept).unwrap();
        assert_eq!(fs::read(&kept).unwrap(), bytes);
        assert_eq!(around(&kept).attributes, before.attributes);
        if !coarse {
            assert_eq!(around(&kept), around(&photo));
            run("/bin/chmod", &["-N"], &kept);
        }
        fs::remove_file(&kept).unwrap();
        run("/bin/chmod", &["-a", "everyone deny delete,writeattr,writeextattr"], &photo);
        assert_eq!(around(&photo), before);
    }

    // The real thing, with a sidecar.
    let (raw, sidecar) = (from.join("b.nef"), from.join("b.xmp"));
    fs::write(&raw, vec![9; 300_000]).unwrap();
    rate(&raw, 3).unwrap();
    decorate(&sidecar);
    let report = transfer::run(Mode::Move, &[photo.clone(), raw.clone()], to);
    assert_eq!((report.done.len(), report.failed.len(), report.skipped.len()), (2, 0, 0), "{report:?}");
    assert!(!photo.exists() && !raw.exists() && !sidecar.exists());
    same(&to.join("a.jpg"), "moved");
    assert_eq!(rating(&to.join("b.nef")), Some(3));
    assert_eq!(fs::read(to.join("b.nef")).unwrap(), vec![9; 300_000]);
    // Never over a file that is there.
    fs::write(&photo, b"a new one").unwrap();
    assert_eq!(move_file(&photo, &to.join("a.jpg")).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
    same(&to.join("a.jpg"), "still the first");
    // And a rating is saved there as anywhere else, into the photo or its
    // sidecar: all the disk knows about the file stays, but for the date of
    // the change.
    for (photo, file) in [("a.jpg", "a.jpg"), ("b.nef", "b.xmp")] {
        let (photo, file, start) = (to.join(photo), to.join(file), SystemTime::now() - Duration::from_secs(3));
        let before = around(&file);
        assert!(!before.attributes.is_empty() && fs::metadata(&file).unwrap().modified().unwrap() < start);
        rate(&photo, 2).unwrap();
        assert_eq!((rating(&photo), around(&file)), (Some(2), before));
        assert!(fs::metadata(&file).unwrap().modified().unwrap() > start);
    }
    let mut left = names(to);
    // Where a disk has no place for tags, a Mac keeps them in files beside
    // the photos, one for each and none too many.
    left.retain(|name| !name.starts_with(".fseventsd") && !name.starts_with(".Trashes") && !name.starts_with(".Spotlight"));
    let beside = left.iter().filter(|name| name.starts_with("._")).cloned().collect::<Vec<_>>();
    assert!(beside.iter().all(|name| left.contains(&name[2..].to_owned())), "{left:?}");
    left.retain(|name| !name.starts_with("._"));
    assert_eq!(left, ["a.jpg", "b.nef", "b.xmp", "copy.jpg"]);
}

#[cfg(target_os = "macos")]
mod disks {
    use super::*;

    /// A small disk in a file, without a place in the Finder; taken out and
    /// deleted at the end, also when a test fails.
    struct Disk {
        folder: Folder,
    }
    impl Disk {
        fn new(kind: &str) -> Self {
            let folder = Folder::new(&format!("disk-{}", kind.replace([' ', '+', '-'], "").to_lowercase()));
            let disk = Self { folder };
            fs::create_dir_all(disk.path()).unwrap();
            let (image, mount) = (disk.image(), disk.path());
            // One after the other: the system refuses to make several at once.
            static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
            let _one = ONE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            patiently(&["create", "-ov", "-size", "16m", "-fs", kind, "-volname", "PDTEST"], &image);
            patiently(&["attach", "-nobrowse", "-noautoopen", "-mountpoint", mount.to_str().unwrap()], &image);
            disk
        }
        fn image(&self) -> PathBuf {
            self.folder.join("disk.dmg")
        }
        fn path(&self) -> PathBuf {
            self.folder.join("mounted")
        }
        /// A folder of its own on the disk.
        fn part(&self, name: &str) -> PathBuf {
            let part = self.path().join(name);
            fs::create_dir_all(&part).unwrap();
            part
        }
    }
    impl Drop for Disk {
        fn drop(&mut self) {
            take_out(&self.image());
        }
    }
    /// Other programs look at a new disk as well, and it is busy for a
    /// moment. Now and then the system's own tool hangs while it formats one.
    fn patiently(arguments: &[&str], image: &Path) {
        use std::os::unix::process::CommandExt;
        for last in [false, false, false, true] {
            let mut tool = Command::new("/usr/bin/hdiutil");
            tool.args(arguments).arg(image).process_group(0).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
            let (mut tool, start) = (tool.spawn().unwrap(), Instant::now());
            let ended = loop {
                match tool.try_wait().unwrap() {
                    None if start.elapsed() < Duration::from_secs(30) => std::thread::sleep(Duration::from_millis(20)),
                    ended => break ended,
                }
            };
            if ended.is_some_and(|status| status.success()) {
                return;
            }
            if ended.is_none() {
                // With the tools it started itself.
                let group = rustix::process::Pid::from_child(&tool);
                let _ = rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
                let _ = tool.wait();
            }
            take_out(image);
            assert!(!last, "hdiutil {arguments:?}: {ended:?}");
            std::thread::sleep(Duration::from_millis(700));
        }
    }
    /// Takes out what is there of a disk in this file, by its device.
    fn take_out(image: &Path) {
        for force in [&[][..], &[], &["-force"], &["-force"]] {
            let listed = Command::new("/usr/bin/hdiutil").arg("info").output().unwrap();
            let listed = String::from_utf8_lossy(&listed.stdout).into_owned();
            let mut disks = listed.split("================================================");
            let Some(disk) = disks.find(|disk| disk.contains(image.to_str().unwrap())) else {
                return;
            };
            let device = disk.lines().find_map(|line| line.starts_with("/dev/disk").then(|| line.split_whitespace().next()).flatten());
            let Some(device) = device else {
                return;
            };
            let _ = Command::new("/usr/bin/hdiutil").args(["detach", "-quiet"]).args(force).arg(device).status();
            std::thread::sleep(Duration::from_millis(300));
        }
    }

    #[test]
    fn a_disk_of_a_mac() {
        let (disk, folder) = (Disk::new("APFS"), Folder::new("to-apfs"));
        moves_to_another_disk(&folder, &disk.part("moved"), false);
        a_full_disk_costs_no_photo(&disk);
    }
    #[test]
    fn an_older_disk_of_a_mac() {
        let (disk, folder) = (Disk::new("HFS+"), Folder::new("to-hfs"));
        moves_to_another_disk(&folder, &disk.part("moved"), false);
    }
    #[test]
    fn a_memory_card() {
        let (disk, folder) = (Disk::new("ExFAT"), Folder::new("to-exfat"));
        moves_to_another_disk(&folder, &disk.part("moved"), true);
        moves_from_a_card(&disk.part("DCIM"));
        a_full_disk_costs_no_photo(&disk);
    }
    #[test]
    fn an_older_memory_card() {
        let (disk, folder) = (Disk::new("MS-DOS"), Folder::new("to-fat"));
        moves_to_another_disk(&folder, &disk.part("moved"), true);
        moves_from_a_card(&disk.part("DCIM"));
    }

    /// From a card to the Mac, the usual way photos go.
    fn moves_from_a_card(card: &Path) {
        let folder = Folder::new("from-card");
        let (photo, there) = (card.join("DSC0001.JPG"), folder.join("DSC0001.JPG"));
        picture(&photo);
        set_attribute(&photo, "user.note", b"kept");
        let bytes = fs::read(&photo).unwrap();
        // The contents are on a card long before.
        let file = fs::File::options().append(true).open(&photo).unwrap();
        file.sync_all().unwrap();
        file.set_modified(past()).unwrap();
        move_file(&photo, &there).unwrap();
        assert_eq!(fs::read(&there).unwrap(), bytes);
        assert_eq!(attribute(&there, "user.note".as_ref()).unwrap(), b"kept");
        assert_eq!(fs::metadata(&there).unwrap().modified().unwrap(), past());
        assert_eq!(names(card), Vec::<String>::new(), "its note went along");
    }

    /// No room for the new version: the photo stays as it is.
    fn a_full_disk_costs_no_photo(disk: &Disk) {
        let (folder, full) = (Folder::new("full"), disk.part("full"));
        let (photo, incoming) = (full.join("a.jpg"), folder.join("large.jpg"));
        picture(&photo);
        fs::write(&incoming, vec![7; 2_000_000]).unwrap();
        let before = fs::read(&photo).unwrap();
        // First in one piece, all but a little, then with small files.
        let space = rustix::fs::statvfs(&full).unwrap();
        let free = space.f_bavail * space.f_frsize;
        let _ = fs::write(full.join("filler"), vec![1; (free - free / 50) as usize]);
        for index in 0..4000 {
            if fs::write(full.join(format!("f{index}")), [1; 4096]).is_err() {
                break;
            }
        }
        let names_before = names(&full);
        assert_eq!(rate(&photo, 5), Err(crate::lang::t("error.disk_full").to_owned()));
        assert_eq!(fs::read(&photo).unwrap(), before);
        for mode in [Mode::Copy, Mode::Move] {
            let report = transfer::run(mode, &[incoming.clone()], &full);
            assert_eq!((report.done.len(), report.failed.len()), (0, 1), "{report:?}");
            assert_eq!(report.failed[0].1, crate::lang::t("error.disk_full"));
            assert_eq!(fs::metadata(&incoming).unwrap().len(), 2_000_000);
        }
        run("/bin/chmod", &["+a", "everyone deny delete"], &incoming);
        assert!(copy_file(&incoming, &full.join("large.jpg")).is_err());
        assert_eq!(names(&full), names_before, "nothing half written");
    }
}

/// Memory as a second disk, where there is one.
#[cfg(target_os = "linux")]
#[test]
fn to_another_disk() {
    let folder = Folder::new("to-memory");
    let memory = Path::new("/dev/shm");
    if !fs::metadata(memory).is_ok_and(|data| data.dev() != fs::metadata(&*folder).unwrap().dev()) {
        println!("left out: no second disk");
        return;
    }
    let other = memory.join(format!("photo-desk-{}", std::process::id()));
    fs::create_dir_all(&other).unwrap();
    // Memory takes no notes of a user's own on older systems.
    let notes = rustix::fs::setxattr(&other, "user.note", b"x", rustix::fs::XattrFlags::empty()).is_ok();
    let _ = rustix::fs::removexattr(&other, "user.note");
    if notes {
        moves_to_another_disk(&folder, &other, false);
    } else {
        let photo = folder.join("a.jpg");
        picture(&photo);
        let bytes = fs::read(&photo).unwrap();
        move_file(&photo, &other.join("a.jpg")).unwrap();
        assert_eq!((fs::read(other.join("a.jpg")).unwrap(), photo.exists()), (bytes, false));
    }
    let _ = fs::remove_dir_all(other);
}

/// Files and folders of a Mac can have a list of rights beyond the usual
/// ones. It can forbid to delete a file, and to the system that is also what
/// replaces it or gives it another name.
#[cfg(target_os = "macos")]
mod lists {
    use super::*;

    /// A photo's own rights, and those of a folder: nothing in it may be
    /// deleted, or every new file there gets a list that says so.
    const KEPT: &str = "everyone deny delete,writeattr,writeextattr,writesecurity,chown";
    const ADD_ONLY: &str = "everyone deny delete_child";
    const PASSED_ON: &str = "everyone deny delete,writeattr,writeextattr,file_inherit";
    const RECEIVED: &str = "0: group:everyone inherited deny delete,writeattr,writeextattr\n";

    fn list(rights: &str, path: &Path) {
        run("/bin/chmod", &["+a", rights], path);
    }
    fn no_list(path: &Path) {
        run("/bin/chmod", &["-N"], path);
    }
    fn rights(path: &Path) -> String {
        around(path).rights
    }
    fn part(folder: &Folder, name: &str, rights: &str) -> PathBuf {
        let part = folder.join(name);
        fs::create_dir_all(&part).unwrap();
        if !rights.is_empty() {
            list(rights, &part);
        }
        part
    }

    /// The photo stays, the app hears why, and nothing is left beside it, no
    /// matter how often it is tried.
    #[test]
    fn a_photo_that_may_not_be_replaced_stays_as_it_is() {
        let folder = Folder::new("kept");
        for (own, rule) in [("", ADD_ONLY), (KEPT, "")] {
            let part = part(&folder, if own.is_empty() { "folder" } else { "own" }, "");
            let photo = part.join("a.jpg");
            picture(&photo);
            decorate(&photo);
            for (rights, path) in [(own, &photo), (rule, &part)] {
                if !rights.is_empty() {
                    list(rights, path);
                }
            }
            let (bytes, before) = (fs::read(&photo).unwrap(), around(&photo));
            let used = || fs::metadata(&part).unwrap().modified().unwrap();
            let used_before = used();
            for stars in [5, 3] {
                assert_eq!(rate(&photo, stars), Err(crate::lang::t("error.replace_protected").to_owned()));
                assert_eq!(used(), used_before, "nothing was written in vain");
                assert_eq!((fs::read(&photo).unwrap() == bytes, around(&photo)), (true, before.clone()));
                assert_eq!(names(&part), ["a.jpg"]);
            }
            no_list(&part);
            no_list(&photo);
            rate(&photo, 5).unwrap();
            assert_eq!(rating(&photo), Some(5), "and now it can be saved");
        }
    }

    /// What a folder gives to new files is not the photo's, and does not keep
    /// the app from saving. What it forbids for the photo's notes and dates
    /// does not either.
    #[test]
    fn a_photo_older_than_its_folders_rules_can_be_saved() {
        let folder = Folder::new("older");
        let photo = folder.join("a.jpg");
        picture(&photo);
        decorate(&photo);
        list("everyone deny writeattr,writeextattr,writesecurity", &photo);
        list(PASSED_ON, &folder);
        let before = around(&photo);
        for stars in [4, 1] {
            rate(&photo, stars).unwrap();
            assert_eq!((rating(&photo), around(&photo)), (Some(stars), before.clone()));
        }
        assert_eq!(names(&folder), ["a.jpg"]);
    }

    /// New files find their name there, and are protected like any other.
    #[test]
    fn a_protected_folder_takes_new_files() {
        for (rule, received) in [(ADD_ONLY, ""), (PASSED_ON, RECEIVED)] {
            let folder = Folder::new("new");
            let part = part(&folder, "part", rule);
            let (photo, sidecar, export) = (part.join("a.nef"), part.join("a.xmp"), part.join("list.csv"));
            fs::write(&photo, b"raw").unwrap();
            rate(&photo, 4).unwrap();
            crate::library::atomic_write(&export, b"first").unwrap();
            for made in [&sidecar, &export] {
                assert_eq!(rights(made), received, "{made:?}");
            }
            // From now on they may not be replaced.
            assert_eq!(rate(&photo, 2), Err(crate::lang::t("error.replace_protected").to_owned()));
            assert!(crate::library::atomic_write(&export, b"second").is_err());
            assert_eq!((rating(&photo), fs::read(&export).unwrap()), (Some(4), b"first".to_vec()));
            assert_eq!(names(&part), ["a.nef", "a.xmp", "list.csv"]);
        }
    }

    /// A copy has the photo's own rights, and those its new folder gives.
    #[test]
    fn a_photo_that_may_not_be_deleted_is_copied_with_its_rights() {
        let folder = Folder::new("copy-kept");
        let from = folder.join("a.jpg");
        picture(&from);
        decorate(&from);
        let modified = |path: &Path| fs::metadata(path).unwrap().modified().unwrap();
        // As it is, then with a list of its own, then locked in the Finder too.
        for (round, own) in ["", KEPT, KEPT].into_iter().enumerate() {
            if round == 1 {
                list(own, &from);
            } else if round == 2 {
                run("/usr/bin/chflags", &["uchg"], &from);
            }
            let before = around(&from);
            for (name, rule, received) in [("plain", "", ""), ("add-only", ADD_ONLY, ""), ("passed-on", PASSED_ON, RECEIVED)] {
                let part = part(&folder, &format!("{name}-{round}"), rule);
                let to = part.join("a.jpg");
                copy_file(&from, &to).unwrap_or_else(|error| panic!("{name}, {round}: {error}"));
                assert_eq!(fs::read(&from).unwrap(), fs::read(&to).unwrap());
                // The folder's part comes last, so it has another number there.
                let received = received.replacen('0', &before.rights.lines().count().to_string(), 1);
                let expected = Around { rights: before.rights.clone() + &received, ..before.clone() };
                assert_eq!((around(&to), modified(&to)), (expected, past()), "{name}, {round}");
                let locked = std::os::macos::fs::MetadataExt::st_flags(&fs::metadata(&to).unwrap()) & 2 != 0;
                assert_eq!(locked, round == 2);
                // A second one is refused, and leaves no trace either.
                assert_eq!(copy_file(&from, &to).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
                assert_eq!(names(&part), ["a.jpg"], "{name}, {round}");
            }
            assert_eq!(around(&from), before, "the original stays as it is");
        }
    }

    /// A list can even forbid to read it. Then nobody knows what would have to
    /// be kept, so nothing is changed or made, and nothing is left.
    #[test]
    fn rights_that_cannot_be_read_leave_everything_as_it_is() {
        const UNREADABLE: &str = "everyone deny delete,readsecurity";
        let folder = Folder::new("unreadable");
        let (photo, raw) = (folder.join("a.jpg"), folder.join("b.nef"));
        picture(&photo);
        fs::write(&raw, b"raw").unwrap();
        let bytes = fs::read(&photo).unwrap();
        let there = part(&folder, "there", &format!("{UNREADABLE},file_inherit"));
        assert!(copy_file(&raw, &there.join("b.nef")).is_err());
        fs::write(there.join("c.nef"), b"raw").unwrap();
        assert!(rate(&there.join("c.nef"), 3).is_err());
        assert_eq!(names(&there), ["c.nef"]);
        for rights in ["everyone deny readsecurity", UNREADABLE] {
            list(rights, &photo);
            assert!(rate(&photo, 3).is_err());
            assert_eq!(fs::read(&photo).unwrap(), bytes);
            no_list(&photo);
        }
        assert_eq!(names(&folder), ["a.jpg", "b.nef", "there"]);
    }

    /// Neither is moved when one of the two has to stay, the photo or its
    /// sidecar.
    #[test]
    fn a_photo_that_may_not_be_deleted_is_not_moved() {
        let folder = Folder::new("move-kept");
        let (from, to) = (part(&folder, "from", ""), part(&folder, "to", ADD_ONLY));
        let (photo, sidecar) = (from.join("a.nef"), from.join("a.xmp"));
        fs::write(&photo, b"raw").unwrap();
        rate(&photo, 3).unwrap();
        for kept in [&photo, &sidecar] {
            list(KEPT, kept);
            let report = transfer::run(Mode::Move, &[photo.clone()], &to);
            assert_eq!(report.failed, [(photo.clone(), crate::lang::t("transfer.original_kept").to_owned())]);
            assert_eq!((names(&from), names(&to)), (vec!["a.nef".into(), "a.xmp".into()], Vec::<String>::new()));
            no_list(kept);
        }
        // Into such a folder a photo can go, with the rights it has.
        list("everyone allow readattr", &photo);
        let report = transfer::run(Mode::Move, &[photo.clone()], &to);
        assert_eq!((report.done.len(), report.failed.len()), (1, 0), "{report:?}");
        assert_eq!((names(&from), names(&to)), (Vec::<String>::new(), vec!["a.nef".into(), "a.xmp".into()]));
        assert_eq!(rights(&to.join("a.nef")), "0: group:everyone allow readattr\n");
        assert_eq!(rating(&to.join("a.nef")), Some(3));
    }

    /// The sidecar cannot be read: then the photo's copy goes again too, also
    /// when it is as protected as the photo.
    #[test]
    fn a_copy_without_its_sidecar_goes_again() {
        if rustix::process::geteuid().is_root() {
            println!("left out: run by the administrator");
            return;
        }
        let folder = Folder::new("undo");
        let photo = folder.join("a.nef");
        fs::write(&photo, b"raw").unwrap();
        rate(&photo, 3).unwrap();
        fs::set_permissions(folder.join("a.xmp"), fs::Permissions::from_mode(0o000)).unwrap();
        list(KEPT, &photo);
        run("/usr/bin/chflags", &["uchg"], &photo);
        for rule in ["", ADD_ONLY, PASSED_ON] {
            let to = part(&folder, &format!("to-{}", rule.len()), rule);
            let report = transfer::run(Mode::Copy, &[photo.clone()], &to);
            assert_eq!((report.done.len(), report.failed.len()), (0, 1), "{report:?}");
            assert_eq!(names(&to), Vec::<String>::new(), "{rule}");
        }
        assert_eq!(names(&folder).iter().filter(|name| name.starts_with("a.")).count(), 2);
    }
}
