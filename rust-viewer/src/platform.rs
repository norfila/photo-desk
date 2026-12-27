//! What the app asks of the system it runs on. Every system has a file of its
//! own with the same functions, so that the rest of the app does not know
//! which one it is on.

#[cfg_attr(windows, path = "platform/windows.rs")]
#[cfg_attr(target_os = "macos", path = "platform/macos.rs")]
#[cfg_attr(not(any(windows, target_os = "macos")), path = "platform/linux.rs")]
mod system;

// What macOS and Linux do in the same way.
#[cfg(not(windows))]
#[path = "platform/files.rs"]
mod files;
#[cfg(not(windows))]
#[path = "platform/unix.rs"]
mod unix;
#[cfg(target_os = "macos")]
#[path = "platform/menu_bar.rs"]
mod menu_bar;
// Linux only; on a Mac for its tests.
#[cfg(any(target_os = "linux", all(target_os = "macos", test)))]
#[path = "platform/curl.rs"]
mod curl;

#[cfg(all(unix, test))]
#[path = "platform/web_tests.rs"]
mod web_tests;

#[cfg(not(windows))]
pub use unix::MadeDefault;
#[cfg(not(windows))]
pub use files::{can_leave, copy_file, discard, move_file, replace, save, sync};
#[cfg(all(target_os = "macos", test))]
pub use menu_bar::choose_in_menu;
#[cfg(target_os = "macos")]
pub use menu_bar::{Chosen, MenuEntry, MenuLine, PROGRAM_MENU, chosen_in_menu, menus_answered_by, no_window_in_front, show_menu_bar};
pub use system::*;
#[cfg(not(windows))]
pub use unix::{counter, counter_frequency, open_alone, reason, wakes};

/// The folder with the app's other files, its texts and licences: the one the
/// program is in, and in a Mac app the one macOS has for them.
pub fn resources() -> Option<std::path::PathBuf> {
    let program = std::env::current_exe().ok()?;
    let folder = program.parent()?;
    if cfg!(target_os = "macos") && folder.ends_with("Contents/MacOS") {
        return Some(folder.parent()?.join("Resources"));
    }
    Some(folder.to_path_buf())
}
