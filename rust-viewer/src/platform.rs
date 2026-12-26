//! What the app asks of the system it runs on. Every system has a file of its
//! own with the same functions, so that the rest of the app does not know
//! which one it is on.

#[cfg(windows)]
#[path = "platform/windows.rs"]
mod system;

pub use system::*;
