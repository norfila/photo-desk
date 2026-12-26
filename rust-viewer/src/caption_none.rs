//! Only on Windows can the app's top row stand in for the title bar (see
//! caption.rs). Elsewhere the window keeps the system's title bar, the
//! setting is not shown, and nothing here does anything.

use std::path::PathBuf;

pub const MINIMIZE: u8 = 1;
pub const MAXIMIZE: u8 = 2;
pub const CLOSE: u8 = 3;

pub fn install(_merged: bool) -> bool {
    false
}
pub fn installed() -> bool {
    false
}
pub fn set_merged(_merged: bool) {}
pub fn report(_button_width: i32, _row_height: i32, _gap_left: i32, _gap_right: i32) {}
/// The button under the pointer, and the one held down: none.
pub fn buttons() -> (u8, u8) {
    (0, 0)
}

/// What a probe run of the merged row asks for; here it only ends.
#[allow(dead_code)]
pub enum ProbeAction {
    Wait,
    Maximize(bool),
    Fullscreen(bool),
    Close,
}
pub struct Probe;
impl Probe {
    pub fn new(_output: PathBuf) -> Self {
        Self
    }
    pub fn frame(&mut self, _control: (i32, i32)) -> ProbeAction {
        ProbeAction::Close
    }
}
