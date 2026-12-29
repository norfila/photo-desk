//! What macOS and Linux do in the same way: files only one program may hold,
//! and photos handed to the window that is already open.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::lang::t;
use eframe::egui::Context;

/// Opens a file, new if there is none, and holds it for this program until it
/// is closed; `WouldBlock` while another one holds it. Unlike on Windows this
/// binds only programs that ask in the same way, as Photo Desk does.
pub fn open_alone(path: &Path) -> io::Result<File> {
    let file = File::options().read(true).write(true).create(true).truncate(false).open(path)?;
    file.try_lock()?;
    Ok(file)
}

/// What a person reads about an error with a file. These systems have their
/// texts in English only, so the common ones are the app's own.
pub fn reason(error: &io::Error) -> String {
    use io::ErrorKind as Kind;
    match error.kind() {
        // One that came with a text of its own says it already.
        _ if error.get_ref().is_some() => error.to_string(),
        Kind::PermissionDenied => t("error.no_permission").into(),
        Kind::ReadOnlyFilesystem => t("error.disk_write_protected").into(),
        Kind::StorageFull | Kind::QuotaExceeded => t("error.disk_full").into(),
        Kind::NotFound => t("error.gone").into(),
        _ => error.to_string(),
    }
}

/// How making the app the default for photos went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MadeDefault {
    /// This many of the kinds open in the app now, and so many were meant.
    Kinds(usize, usize),
    /// The app is somewhere it cannot be found again later.
    WrongPlace,
    Failed,
}

/// A clock for measurements that every program on the computer reads alike.
pub fn counter() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_nanos() as i64)
}
/// How far `counter` gets in a second.
pub fn counter_frequency() -> i64 {
    1_000_000_000
}

/// More paths than anyone opens at once.
const MAX_MESSAGE: u64 = 16 * 1024 * 1024;
/// How long either side waits for the other.
const PATIENCE: Duration = Duration::from_secs(3);

/// The open window holds this file, and listens at the other one. Both are in
/// the app's own folder: a trial with a folder of its own has its own window.
fn lock_and_socket(folder: &Path) -> (PathBuf, PathBuf) {
    (folder.join("window.lock"), folder.join("window.socket"))
}

/// Hands photos to the window that is already open; an empty list only brings
/// it to the front. `false` when there is none, or when it does not answer.
pub fn try_forward(paths: &[PathBuf]) -> bool {
    forward(&crate::library::app_data_dir(), paths)
}
/// Makes this window the one that photos opened later are handed to. Fails
/// with `AlreadyExists` when another one is.
pub fn start_instance(tx: Sender<Vec<PathBuf>>) -> io::Result<()> {
    listen(&crate::library::app_data_dir(), tx, wake)
}

static WINDOW: OnceLock<Context> = OnceLock::new();
/// Names the window that something may come for from outside.
pub fn wakes(window: Context) {
    let _ = WINDOW.set(window);
}
/// Something came: the window, which may be resting, is to look.
pub fn wake() {
    if let Some(window) = WINDOW.get() {
        window.request_repaint();
    }
}

fn forward(folder: &Path, paths: &[PathBuf]) -> bool {
    let (lock, socket) = lock_and_socket(folder);
    let deadline = Instant::now() + Duration::from_millis(700);
    let mut stream = loop {
        match UnixStream::connect(&socket) {
            Ok(stream) => break stream,
            // A window that has just started may hold the file already and
            // not listen yet. Avoid two windows when starts follow quickly.
            Err(_) if held(&lock) && Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            Err(_) => return false,
        }
    };
    let mut message = Vec::new();
    for path in paths {
        message.extend_from_slice(path.as_os_str().as_bytes());
        message.push(0);
    }
    let mut answer = [0];
    stream.set_read_timeout(Some(PATIENCE)).is_ok()
        && stream.set_write_timeout(Some(PATIENCE)).is_ok()
        && stream.write_all(&message).is_ok()
        && stream.shutdown(std::net::Shutdown::Write).is_ok()
        && stream.read_exact(&mut answer).is_ok()
        && answer == [1]
}

fn held(lock: &Path) -> bool {
    File::open(lock).is_ok_and(|file| matches!(file.try_lock_shared(), Err(fs::TryLockError::WouldBlock)))
}

fn listen(folder: &Path, tx: Sender<Vec<PathBuf>>, came: impl Fn() + Send + 'static) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    let (lock, socket) = lock_and_socket(folder);
    let lock = open_alone(&lock).map_err(|error| match error.kind() {
        io::ErrorKind::WouldBlock => io::Error::new(io::ErrorKind::AlreadyExists, "Photo Desk is already running"),
        _ => error,
    })?;
    // One that a window left behind when it did not end by itself.
    match fs::remove_file(&socket) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let listener = UnixListener::bind(&socket)?;
    fs::set_permissions(&socket, fs::Permissions::from_mode(0o600))?;
    std::thread::Builder::new().name("open-photos".into()).spawn(move || {
        let _lock = lock;
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let paths = received(&mut stream);
            let asked = paths.is_some();
            let accepted = paths.is_some_and(|paths| tx.send(paths).is_ok());
            if accepted {
                came();
            }
            let _ = stream.write_all(&[u8::from(accepted)]);
            if asked && !accepted {
                // The window is gone.
                break;
            }
        }
    })?;
    Ok(())
}

fn received(stream: &mut UnixStream) -> Option<Vec<PathBuf>> {
    stream.set_read_timeout(Some(PATIENCE)).ok()?;
    stream.set_write_timeout(Some(PATIENCE)).ok()?;
    let mut message = Vec::new();
    stream.take(MAX_MESSAGE + 1).read_to_end(&mut message).ok()?;
    if message.len() as u64 > MAX_MESSAGE || message.last().is_some_and(|last| *last != 0) {
        return None;
    }
    let paths = message.split(|byte| *byte == 0).filter(|path| !path.is_empty());
    Some(paths.map(|path| PathBuf::from(std::ffi::OsString::from_vec(path.to_vec()))).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn folder(name: &str) -> PathBuf {
        // A socket's path must be short, on a Mac no longer than 103 bytes.
        let folder = std::env::temp_dir().join(format!("pd-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        folder
    }

    /// The common errors in the app's language, and nothing of the system's
    /// beside them; what the app says itself, and rare ones, as they are.
    #[test]
    fn an_error_with_a_file_has_a_text_a_person_can_read() {
        use rustix::io::Errno;
        for (number, key) in [
            (Errno::ACCESS, "error.no_permission"),
            (Errno::PERM, "error.no_permission"),
            (Errno::ROFS, "error.disk_write_protected"),
            (Errno::NOSPC, "error.disk_full"),
            (Errno::DQUOT, "error.disk_full"),
            (Errno::NOENT, "error.gone"),
        ] {
            assert_eq!(reason(&number.into()), t(key), "{number:?}");
        }
        assert_eq!(reason(&io::Error::new(io::ErrorKind::PermissionDenied, "as the app says it")), "as the app says it");
        let rare = io::Error::from(Errno::IO);
        assert_eq!(reason(&rare), rare.to_string());
    }

    #[test]
    fn photos_reach_the_window_that_is_open() {
        let folder = folder("open");
        assert!(!forward(&folder, &[]), "no window yet, not even the folder");
        let (tx, rx) = mpsc::channel();
        let (woke, woken) = mpsc::channel();
        listen(&folder, tx, move || woke.send(()).unwrap()).unwrap();
        let odd = PathBuf::from(std::ffi::OsString::from_vec(b"/photos/not utf-8 \xff, a line\nbreak.jpg".to_vec()));
        let paths = vec![PathBuf::from("/photos/Größe 1.jpg"), odd];
        assert!(forward(&folder, &paths));
        assert_eq!(rx.recv_timeout(PATIENCE).unwrap(), paths);
        assert!(forward(&folder, &[]), "only to the front");
        assert_eq!(rx.recv_timeout(PATIENCE).unwrap(), Vec::<PathBuf>::new());
        assert_eq!(woken.try_iter().count(), 2, "the window, which may be resting, is told each time");
        let mode = fs::metadata(lock_and_socket(&folder).1).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "nobody else can hand anything over");
        // Another window does not take over from the first one.
        let (other, _rx) = mpsc::channel();
        assert_eq!(listen(&folder, other, || {}).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        // The first window closes: nothing is accepted any more, and nothing
        // is lost, because the caller hears about it.
        drop(rx);
        assert!(!forward(&folder, &paths));
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_window_that_did_not_end_by_itself_is_not_in_the_way() {
        let folder = folder("crash");
        fs::create_dir_all(&folder).unwrap();
        let (lock, socket) = lock_and_socket(&folder);
        // What is left after a crash: both files, held by nobody.
        fs::write(&lock, b"").unwrap();
        drop(UnixListener::bind(&socket).unwrap());
        assert!(socket.exists());
        let start = Instant::now();
        assert!(!forward(&folder, &[]));
        assert!(start.elapsed() < Duration::from_millis(500), "and nobody waits for it");
        let (tx, rx) = mpsc::channel();
        listen(&folder, tx, || {}).unwrap();
        assert!(forward(&folder, &[]));
        assert!(rx.recv_timeout(PATIENCE).is_ok());
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn half_a_message_opens_nothing() {
        let folder = folder("half");
        let (tx, rx) = mpsc::channel();
        let (woke, woken) = mpsc::channel();
        listen(&folder, tx, move || woke.send(()).unwrap()).unwrap();
        let mut stream = UnixStream::connect(lock_and_socket(&folder).1).unwrap();
        stream.write_all(b"/photos/a.jpg\0/photos/b.j").unwrap();
        stream.shutdown(std::net::Shutdown::Write).unwrap();
        let mut answer = [9];
        stream.read_exact(&mut answer).unwrap();
        assert_eq!(answer, [0]);
        assert!(rx.try_recv().is_err() && woken.try_recv().is_err());
        assert!(forward(&folder, &[]), "and the window still listens");
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn only_one_program_holds_a_file() {
        let folder = folder("held");
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("note");
        let first = open_alone(&path).unwrap();
        assert_eq!(open_alone(&path).unwrap_err().kind(), io::ErrorKind::WouldBlock);
        assert!(held(&path));
        drop(first);
        // A program that another test starts at this moment has the file open
        // too, until it runs.
        let free = |check: &dyn Fn() -> bool| (0..200).any(|_| check() || { std::thread::sleep(std::time::Duration::from_millis(10)); false });
        assert!(free(&|| !held(&path)));
        assert!(free(&|| open_alone(&path).is_ok()));
        let _ = fs::remove_dir_all(&folder);
    }
}
