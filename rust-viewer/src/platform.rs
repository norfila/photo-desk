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
// Linux only; on a Mac for its tests.
#[cfg(any(target_os = "linux", all(target_os = "macos", test)))]
#[path = "platform/curl.rs"]
mod curl;

#[cfg(all(unix, test))]
#[path = "platform/web_tests.rs"]
mod web_tests;

#[cfg(not(windows))]
pub use files::{copy_file, move_file, replace_existing};
pub use system::*;
#[cfg(not(windows))]
pub use unix::{counter, counter_frequency, open_alone};
