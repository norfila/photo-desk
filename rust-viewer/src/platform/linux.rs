//! What the app asks of a Linux desktop: its dialogs for files, the file
//! manager, the screens, and the web.

use crate::lang::t;
use crate::library::{OTHER_EXTENSIONS, RAW_EXTENSIONS};
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawWindowHandle, WindowHandle, XlibWindowHandle,
};
use std::ffi::c_ulong;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

pub use super::unix::{start_instance, try_forward};
use super::unix::MadeDefault;

/// Keeps a new window out of sight until it has drawn, which eframe does by
/// itself here.
pub struct StartupCloak;
impl StartupCloak {
    pub fn begin() -> Option<Self> {
        None
    }
}

/// How many lines one notch of the mouse wheel scrolls: the usual three.
pub fn wheel_scroll_lines() -> f32 {
    3.
}

/// The title bar belongs to the desktop. egui tells it whether the window is
/// light or dark, and that is all it takes.
pub fn tint_title_bar(_background: [u8; 3], _text: [u8; 3]) -> Option<bool> {
    Some(false)
}
/// The same for the other windows of the app.
pub fn tint_other_title_bars(_background: [u8; 3], _text: [u8; 3]) -> Option<bool> {
    Some(false)
}

static WINDOW: OnceLock<c_ulong> = OnceLock::new();
/// The app's window, once it is there: its dialogs belong to it. A desktop
/// may open others behind it.
pub fn dialogs_belong_to(window: &impl HasWindowHandle) {
    if let Ok(RawWindowHandle::Xlib(handle)) = window.window_handle().map(|handle| handle.as_raw()) {
        let _ = WINDOW.set(handle.window);
    }
}
fn dialog(title: &str) -> rfd::FileDialog {
    struct Parent(c_ulong);
    impl HasWindowHandle for Parent {
        fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
            // SAFETY: a number that names the window, which stays for as long
            // as the program runs.
            Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Xlib(XlibWindowHandle::new(self.0))) })
        }
    }
    impl HasDisplayHandle for Parent {
        fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
            // The desktop knows the window by its number alone.
            Err(HandleError::NotSupported)
        }
    }
    let dialog = rfd::FileDialog::new().set_title(title);
    match WINDOW.get() {
        Some(window) => dialog.set_parent(&Parent(*window)),
        None => dialog,
    }
}

/// The desktop's dialog for one or more photos. Cancelling returns an empty list.
pub fn open_files() -> Result<Vec<PathBuf>, String> {
    // Here a pattern for `.jpg` does not find a camera's `.JPG`.
    let photos: Vec<String> = RAW_EXTENSIONS.iter().chain(OTHER_EXTENSIONS).flat_map(|e| [e.to_string(), e.to_uppercase()]).collect();
    let dialog = dialog(t("dialog.open_photos"))
        .add_filter(t("dialog.type_photos"), &photos)
        .add_filter(t("dialog.type_all"), &["*"]);
    Ok(dialog.pick_files().unwrap_or_default())
}

pub fn open_folder() -> Result<Option<PathBuf>, String> {
    Ok(dialog(t("dialog.open_folder")).pick_folder())
}
/// Where to copy or move photos. It starts where the last one went. The
/// desktop names the button itself. `None` when cancelled.
pub fn destination_folder(title: &str, _button: &str) -> Result<Option<PathBuf>, String> {
    static LAST: Mutex<Option<PathBuf>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut dialog = dialog(title);
    if let Some(folder) = last.as_ref().filter(|folder| folder.is_dir()) {
        dialog = dialog.set_directory(folder);
    }
    let chosen = dialog.pick_folder();
    if chosen.is_some() {
        last.clone_from(&chosen);
    }
    Ok(chosen)
}

pub fn save_csv_path() -> Result<Option<PathBuf>, String> {
    save_path(t("dialog.export_reviews"), "photo-reviews.csv", t("dialog.type_csv"), "csv")
}
/// Where to save a settings or presets file. `None` when cancelled.
pub fn save_json_path(title: &str, file_name: &str) -> Result<Option<PathBuf>, String> {
    save_path(title, file_name, "JSON", "json")
}
fn save_path(title: &str, file_name: &str, kind: &str, extension: &str) -> Result<Option<PathBuf>, String> {
    let dialog = dialog(title).set_file_name(file_name).add_filter(kind, &[extension]);
    // The name is taken as it was typed; it gets its ending here.
    Ok(dialog.save_file().map(|path| if path.extension().is_none() { path.with_extension(extension) } else { path }))
}
/// A settings or presets file to read. `None` when cancelled.
pub fn open_json_path(title: &str) -> Result<Option<PathBuf>, String> {
    Ok(dialog(title).add_filter("JSON", &["json"]).pick_file())
}

/// A message on its own, for when there is no window to show it in: in the
/// terminal, and in the first small dialog program that is there.
pub fn show_error(message: &str) {
    eprintln!("{message}");
    let programs: [(&str, &[&str]); 3] = [
        ("zenity", &["--error", "--no-markup", "--title=Photo Desk", "--text"]),
        ("kdialog", &["--title", "Photo Desk", "--error"]),
        ("xmessage", &["-center"]),
    ];
    for (program, arguments) in programs {
        if quietly(Command::new(program).args(arguments).arg(message)).status().is_ok() {
            return;
        }
    }
}

/// Show `path` in the file manager, selected. One that cannot select a file
/// shows its folder.
pub fn show_in_folder(path: &Path) {
    let (address, folder) = (file_address(path), path.parent().map(Path::to_path_buf));
    in_passing(move || {
        let shown = quietly(Command::new("dbus-send").args([
            "--session",
            "--print-reply",
            "--dest=org.freedesktop.FileManager1",
            "/org/freedesktop/FileManager1",
            "org.freedesktop.FileManager1.ShowItems",
        ]))
        .arg(format!("array:string:{address}"))
        .arg("string:")
        .status();
        if !shown.is_ok_and(|status| status.success()) {
            if let Some(folder) = folder {
                let _ = quietly(&mut Command::new("xdg-open")).arg(folder).status();
            }
        }
    });
}
/// Open a folder in the file manager.
pub fn open_in_file_manager(folder: &Path) {
    let folder = folder.to_path_buf();
    in_passing(move || {
        let _ = quietly(&mut Command::new("xdg-open")).arg(folder).status();
    });
}
/// The entry the package puts into the menu of apps. It lists the kinds of
/// file the app opens.
const ENTRY: &str = "photo-desk.desktop";
fn kinds_in(entry: &str) -> Vec<&str> {
    let kinds = entry.lines().find_map(|line| line.strip_prefix("MimeType="));
    kinds.unwrap_or_default().split(';').filter(|kind| !kind.is_empty()).collect()
}
/// Makes the app the one that opens photos on a double-click, and says later
/// how it went. `_raw` is for a Mac; here all kinds are set at once.
pub fn become_default(_raw: Vec<String>, report: impl FnOnce(MadeDefault) + Send + 'static) {
    in_passing(move || {
        let Ok(entry) = std::fs::read_to_string(Path::new("/usr/share/applications").join(ENTRY)) else {
            return report(MadeDefault::WrongPlace);
        };
        let kinds = kinds_in(&entry);
        let set = quietly(&mut Command::new("xdg-mime")).args(["default", ENTRY]).args(&kinds).status();
        let asked = Command::new("xdg-mime").args(["query", "default", "image/jpeg"]).stdin(Stdio::null()).stderr(Stdio::null()).output();
        let ours = asked.is_ok_and(|answer| String::from_utf8_lossy(&answer.stdout).trim() == ENTRY);
        report(if set.is_ok_and(|status| status.success()) && ours { MadeDefault::Kinds(kinds.len(), kinds.len()) } else { MadeDefault::Failed });
    });
}
/// Waits for another program without keeping the window waiting.
fn in_passing(work: impl FnOnce() + Send + 'static) {
    let _ = std::thread::Builder::new().name("file-manager".into()).spawn(work);
}
fn quietly(command: &mut Command) -> &mut Command {
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
}
/// A `file://` address. Whatever is not a plain letter or digit is written as
/// a number, the comma too, which would divide a list.
fn file_address(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut address = String::from("file://");
    for byte in path.as_os_str().as_bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => address.push(char::from(*byte)),
            other => address.push_str(&format!("%{other:02X}")),
        }
    }
    address
}

/// The font of the desktop's own windows, from where Ubuntu and Debian keep
/// it, or one of the two that most desktops have.
pub fn interface_font() -> io::Result<Vec<u8>> {
    let known = [
        "truetype/ubuntu/UbuntuSans[wdth,wght].ttf",
        "opentype/cantarell/Cantarell-VF.otf",
        "truetype/noto/NotoSans-Regular.ttf",
        "truetype/dejavu/DejaVuSans.ttf",
    ];
    let font = known.iter().find_map(|font| std::fs::read(Path::new("/usr/share/fonts").join(font)).ok());
    font.ok_or_else(|| io::ErrorKind::NotFound.into())
}

/// A file from the web.
pub fn download(url: &str) -> Result<Vec<u8>, String> {
    super::curl::download(url, crate::tiles::USER_AGENT, 4 * 1024 * 1024, Duration::from_secs(15))
}

/// The thread's priority covers what it reads from the disk as well.
pub fn low_disk_priority(_file: &std::fs::File) {}
/// Lowers the calling thread below the window's: it goes first.
pub fn below_normal() {
    let _ = rustix::process::setpriority_process(None, 5);
}
/// The smallest share of processor and disk, for work nobody waits for.
pub fn in_background() {
    let _ = rustix::process::setpriority_process(None, 19);
}

/// Whether a place on the screen, in pixels, lies on a monitor that is
/// connected now.
pub fn point_on_monitor(x: f32, y: f32, _scale: f32) -> bool {
    use x11rb::connection::Connection;
    use x11rb::protocol::randr::ConnectionExt;
    let monitors = || -> Option<bool> {
        let (connection, screen) = x11rb::connect(None).ok()?;
        let root = connection.setup().roots.get(screen)?.root;
        let monitors = connection.randr_get_monitors(root, true).ok()?.reply().ok()?.monitors;
        Some(monitors.iter().any(|monitor| {
            let (left, top) = (f32::from(monitor.x), f32::from(monitor.y));
            (left..left + f32::from(monitor.width)).contains(&x) && (top..top + f32::from(monitor.height)).contains(&y)
        }))
    };
    monitors().unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kinds_of_photos_come_from_the_menu_entry() {
        assert_eq!(kinds_in("[Desktop Entry]\nExec=photo-desk %F\nMimeType=image/jpeg;image/x-sony-arw;\nIcon=a"), ["image/jpeg", "image/x-sony-arw"]);
        assert!(kinds_in("[Desktop Entry]\nExec=photo-desk").is_empty());
    }
    #[test]
    fn a_file_address_holds_any_name() {
        assert_eq!(file_address(Path::new("/home/a/Größe, 100 %.jpg")), "file:///home/a/Gr%C3%B6%C3%9Fe%2C%20100%20%25.jpg");
    }
}
