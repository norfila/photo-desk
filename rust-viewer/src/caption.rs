//! Trial: the app's top row in the place of the window's title bar.
//!
//! The window keeps its Windows frame (so shadow, rounded corners, snapping
//! and resizing stay Windows' own) and only gives up the caption: the client
//! area is extended over it, and Windows is told which parts of the top row
//! are caption, minimize, maximize and close. The maximize button answers as
//! Windows' own, which is what brings up Windows 11's snap menu over it.
//!
//! The hook below runs on the UI thread, also in the middle of a frame (a
//! folder dialog runs its own message loop). It therefore shares nothing but
//! atomics with the app and cannot panic.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicU8, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_STYLE, GetClientRect, GetWindowLongPtrW, GetWindowRect, IsZoomed, NCCALCSIZE_PARAMS, PostMessageW,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SendMessageW, SetWindowPos,
};

const WM_NCCALCSIZE: u32 = 0x0083;
const WM_NCHITTEST: u32 = 0x0084;
const WM_NCMOUSEMOVE: u32 = 0x00A0;
const WM_NCLBUTTONDOWN: u32 = 0x00A1;
const WM_NCLBUTTONUP: u32 = 0x00A2;
const WM_NCLBUTTONDBLCLK: u32 = 0x00A3;
const WM_SYSCOMMAND: u32 = 0x0112;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_NCMOUSELEAVE: u32 = 0x02A2;
#[cfg(test)]
const HTCLIENT: isize = 1;
const HTCAPTION: isize = 2;
const HTMINBUTTON: isize = 8;
const HTMAXBUTTON: isize = 9;
const HTTOP: isize = 12;
const HTTOPLEFT: isize = 13;
const HTTOPRIGHT: isize = 14;
const HTCLOSE: isize = 20;
const SC_MINIMIZE: usize = 0xF020;
const SC_MAXIMIZE: usize = 0xF030;
const SC_CLOSE: usize = 0xF060;
const SC_RESTORE: usize = 0xF120;
const WS_CAPTION: isize = 0x00C0_0000;
const WS_THICKFRAME: isize = 0x0004_0000;
const WS_MAXIMIZEBOX: isize = 0x0001_0000;

/// The caption buttons, as `hover` and `pressed` name them.
pub const MINIMIZE: u8 = 1;
pub const MAXIMIZE: u8 = 2;
pub const CLOSE: u8 = 3;

/// The preference: the top row takes the title bar's place.
static MERGED: AtomicBool = AtomicBool::new(false);
static WINDOW: AtomicIsize = AtomicIsize::new(0);
/// What the app drew last, in pixels of the window: the width of one caption
/// button (three stand at the right edge), the height of the row, and the
/// empty stretch that is caption (from the left edge, and its end from the
/// right edge).
static BUTTON_WIDTH: AtomicI32 = AtomicI32::new(0);
static ROW_HEIGHT: AtomicI32 = AtomicI32::new(0);
static GAP_LEFT: AtomicI32 = AtomicI32::new(i32::MAX);
static GAP_RIGHT: AtomicI32 = AtomicI32::new(0);
/// The thickness of the frame Windows gives the window at its scaling.
static FRAME: AtomicI32 = AtomicI32::new(8);
static HOVER: AtomicU8 = AtomicU8::new(0);
static PRESSED: AtomicU8 = AtomicU8::new(0);

fn window() -> Option<HWND> {
    let window = WINDOW.load(Relaxed);
    (window != 0).then_some(HWND(window as *mut core::ffi::c_void))
}
fn recalculate(window: HWND) {
    unsafe {
        let _ = SetWindowPos(
            window,
            HWND::default(),
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}
fn client_size(window: HWND) -> (i32, i32) {
    let mut client = RECT::default();
    unsafe {
        let _ = GetClientRect(window, &mut client);
    }
    (client.right, client.bottom)
}

/// Hooks the window this thread has just created. Call on the UI thread
/// while the window is still out of sight. With `merged`, the window keeps
/// the inner size it was created with (it was sized for a caption that it
/// then gives up).
pub fn install(merged: bool) -> bool {
    let Some(window) = crate::platform::own_window() else {
        return false;
    };
    if !unsafe { SetWindowSubclass(window, Some(hook), 1, 0) }.as_bool() {
        return false;
    }
    WINDOW.store(window.0 as isize, Relaxed);
    if merged {
        let before = client_size(window);
        MERGED.store(true, Relaxed);
        recalculate(window);
        let grown = client_size(window).1 - before.1;
        let mut outer = RECT::default();
        if grown > 0 && unsafe { GetWindowRect(window, &mut outer) }.is_ok() {
            unsafe {
                let _ = SetWindowPos(
                    window,
                    HWND::default(),
                    0,
                    0,
                    outer.right - outer.left,
                    outer.bottom - outer.top - grown,
                    SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
    }
    true
}
/// Whether the hook is in place: only then can the top row be the caption.
pub fn installed() -> bool {
    WINDOW.load(Relaxed) != 0
}
/// The preference changed while the window is open.
pub fn set_merged(merged: bool) {
    if MERGED.swap(merged, Relaxed) != merged {
        HOVER.store(0, Relaxed);
        PRESSED.store(0, Relaxed);
        if let Some(window) = window() {
            recalculate(window);
        }
    }
}
/// What the app drew this frame, in pixels of the window (see the statics).
pub fn report(button_width: i32, row_height: i32, gap_left: i32, gap_right: i32) {
    BUTTON_WIDTH.store(button_width, Relaxed);
    ROW_HEIGHT.store(row_height, Relaxed);
    GAP_LEFT.store(gap_left, Relaxed);
    GAP_RIGHT.store(gap_right, Relaxed);
}
/// The caption button under the pointer and the one held down (0: none).
pub fn buttons() -> (u8, u8) {
    (HOVER.load(Relaxed), PRESSED.load(Relaxed))
}

fn style(window: HWND) -> isize {
    unsafe { GetWindowLongPtrW(window, GWL_STYLE) }
}
/// The top row is the caption right now: the preference is on and the window
/// has a caption to give up (in fullscreen it has none).
fn merged(window: HWND) -> bool {
    MERGED.load(Relaxed) && style(window) & WS_CAPTION == WS_CAPTION
}
fn button_at(code: isize) -> u8 {
    match code {
        HTMINBUTTON => MINIMIZE,
        HTMAXBUTTON => MAXIMIZE,
        HTCLOSE => CLOSE,
        _ => 0,
    }
}
fn repaint(window: HWND) {
    unsafe {
        let _ = InvalidateRect(window, None, BOOL(0));
    }
}
/// What lies at this point of the screen, if it is part of the merged row.
fn hit(window: HWND, x: i32, y: i32) -> Option<isize> {
    let mut origin = POINT::default();
    if !unsafe { ClientToScreen(window, &mut origin) }.as_bool() {
        return None;
    }
    let (width, _) = client_size(window);
    let (x, y) = (x - origin.x, y - origin.y);
    let row = ROW_HEIGHT.load(Relaxed);
    if x < 0 || x >= width || y < 0 || y >= row {
        return None;
    }
    // The top edge resizes, as a title bar's does.
    let frame = FRAME.load(Relaxed).max(4);
    if !unsafe { IsZoomed(window) }.as_bool() && y < frame {
        return Some(if x < frame * 2 {
            HTTOPLEFT
        } else if x >= width - frame * 2 {
            HTTOPRIGHT
        } else {
            HTTOP
        });
    }
    let button = BUTTON_WIDTH.load(Relaxed);
    if button > 0 && x >= width - button * 3 {
        return Some(match (width - 1 - x) / button {
            0 => HTCLOSE,
            1 => HTMAXBUTTON,
            _ => HTMINBUTTON,
        });
    }
    (x >= GAP_LEFT.load(Relaxed) && x < width - GAP_RIGHT.load(Relaxed)).then_some(HTCAPTION)
}

unsafe extern "system" fn hook(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM, _id: usize, _data: usize) -> LRESULT {
    let pass = || unsafe { DefSubclassProc(window, message, wparam, lparam) };
    if !merged(window) {
        return pass();
    }
    match message {
        WM_NCCALCSIZE if wparam.0 != 0 && lparam.0 != 0 => {
            // Windows works out the frame at the sides and below; the top
            // edge goes back to where the window begins. A maximized window
            // reaches past the screen by its frame on every side.
            let params = lparam.0 as *mut NCCALCSIZE_PARAMS;
            let before = unsafe { (*params).rgrc[0] };
            let result = pass();
            let frame = unsafe { (*params).rgrc[0].left } - before.left;
            if frame > 0 {
                FRAME.store(frame, Relaxed);
            }
            let zoomed = unsafe { IsZoomed(window) }.as_bool();
            unsafe { (*params).rgrc[0].top = before.top + if zoomed { frame.max(0) } else { 0 } };
            result
        }
        WM_NCHITTEST => {
            let (x, y) = ((lparam.0 & 0xFFFF) as i16 as i32, ((lparam.0 >> 16) & 0xFFFF) as i16 as i32);
            match hit(window, x, y) {
                Some(code) => LRESULT(code),
                None => pass(),
            }
        }
        WM_NCMOUSEMOVE => {
            let over = button_at(wparam.0 as isize);
            let moved = HOVER.swap(over, Relaxed) != over;
            // A button that was pressed is let go by moving off it.
            let held = PRESSED.load(Relaxed);
            if held != 0 && held != over {
                PRESSED.store(0, Relaxed);
            }
            if moved || (held != 0 && held != over) {
                repaint(window);
            }
            if over != 0 {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE | TME_NONCLIENT,
                    hwndTrack: window,
                    dwHoverTime: 0,
                };
                let _ = unsafe { TrackMouseEvent(&mut track) };
            }
            pass()
        }
        WM_NCMOUSELEAVE | WM_MOUSEMOVE => {
            // Off the buttons: none is under the pointer and none is held.
            let (over, held) = (HOVER.swap(0, Relaxed), PRESSED.swap(0, Relaxed));
            if over != 0 || held != 0 {
                repaint(window);
            }
            pass()
        }
        // Windows would draw its old buttons and wait for the mouse itself.
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if button_at(wparam.0 as isize) != 0 => {
            PRESSED.store(button_at(wparam.0 as isize), Relaxed);
            repaint(window);
            LRESULT(0)
        }
        WM_NCLBUTTONUP if button_at(wparam.0 as isize) != 0 => {
            let button = button_at(wparam.0 as isize);
            if PRESSED.swap(0, Relaxed) == button {
                // The same road as the title bar's own buttons, so closing
                // asks what it always asks.
                let command = match button {
                    MINIMIZE => SC_MINIMIZE,
                    MAXIMIZE if unsafe { IsZoomed(window) }.as_bool() => SC_RESTORE,
                    MAXIMIZE => SC_MAXIMIZE,
                    _ => SC_CLOSE,
                };
                let _ = unsafe { PostMessageW(window, WM_SYSCOMMAND, WPARAM(command), lparam) };
            }
            repaint(window);
            LRESULT(0)
        }
        // Let go somewhere else on the frame.
        WM_NCLBUTTONUP => {
            if PRESSED.swap(0, Relaxed) != 0 {
                repaint(window);
            }
            pass()
        }
        _ => pass(),
    }
}

/// What a probe run asks the app to do next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProbeAction {
    Wait,
    Maximize(bool),
    Fullscreen(bool),
    Close,
}
/// An opt-in check of the merged row on the real window
/// (`--probe-caption <record.json>`, isolated settings): what Windows is told
/// lies at the edges, the corners, the buttons, the gap and a control, and
/// where the window's area ends, as it starts, maximized, restored, in
/// fullscreen and back. It asks the window's own procedure; no input is sent
/// and nothing of the screen is read.
pub struct Probe {
    output: PathBuf,
    step: usize,
    since: Instant,
    steps: Vec<serde_json::Value>,
}
impl Probe {
    pub fn new(output: PathBuf) -> Self {
        Self { output, step: 0, since: Instant::now(), steps: Vec::new() }
    }
    /// Once a frame, when the window's start is over. `control` is a point
    /// on one of the top row's own controls, in pixels of the window.
    pub fn frame(&mut self, control: (i32, i32)) -> ProbeAction {
        // A maximize or a fullscreen change takes Windows a moment.
        if self.since.elapsed() < Duration::from_millis(900) {
            return ProbeAction::Wait;
        }
        self.since = Instant::now();
        self.step += 1;
        let names = ["start", "maximized", "restored", "fullscreen", "windowed"];
        if let Some(name) = names.get(self.step - 1) {
            self.steps.push(snapshot(name, control));
        }
        match self.step {
            1 => ProbeAction::Maximize(true),
            2 => ProbeAction::Maximize(false),
            3 => ProbeAction::Fullscreen(true),
            4 => ProbeAction::Fullscreen(false),
            _ => {
                if let Some(parent) = self.output.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let record = serde_json::json!({ "steps": self.steps, "press_and_move_off": press_and_move_off() });
                let _ = std::fs::write(&self.output, serde_json::to_vec_pretty(&record).unwrap_or_default());
                ProbeAction::Close
            }
        }
    }
}
/// Close is pressed and the pointer then moves into the app's area: what is
/// held after the press, and after the move (nothing may be). The button is
/// never let go on Close, which would close the window. These are messages
/// to the window's own procedure, not input to the desktop.
fn press_and_move_off() -> serde_json::Value {
    let Some(window) = window() else {
        return serde_json::Value::Null;
    };
    let mut origin = POINT::default();
    unsafe {
        let _ = ClientToScreen(window, &mut origin);
    }
    let (width, _) = client_size(window);
    let (row, button) = (ROW_HEIGHT.load(Relaxed), BUTTON_WIDTH.load(Relaxed));
    let point = |x: i32, y: i32| LPARAM(((y as u16 as isize) << 16) | (x as u16 as isize));
    let on_close = point(origin.x + width - button / 2, origin.y + row / 2);
    unsafe {
        SendMessageW(window, WM_NCMOUSEMOVE, WPARAM(HTCLOSE as usize), on_close);
        SendMessageW(window, WM_NCLBUTTONDOWN, WPARAM(HTCLOSE as usize), on_close);
    }
    let pressed = buttons();
    unsafe {
        SendMessageW(window, WM_MOUSEMOVE, WPARAM(0), point(width / 2, row + 60));
    }
    let moved_off = buttons();
    serde_json::json!({ "after_press": [pressed.0, pressed.1], "after_moving_off": [moved_off.0, moved_off.1] })
}
fn snapshot(name: &str, control: (i32, i32)) -> serde_json::Value {
    let Some(window) = window() else {
        return serde_json::json!({ "step": name, "error": "no window" });
    };
    let list = |rect: RECT| [rect.left, rect.top, rect.right, rect.bottom];
    let (mut outer, mut bounds, mut origin) = (RECT::default(), RECT::default(), POINT::default());
    let mut monitor = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe {
        let _ = GetWindowRect(window, &mut outer);
        let _ = DwmGetWindowAttribute(
            window,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut bounds as *mut RECT as *mut core::ffi::c_void,
            size_of::<RECT>() as u32,
        );
        let _ = ClientToScreen(window, &mut origin);
        let _ = GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut monitor);
    }
    let (width, height) = client_size(window);
    let client = RECT { left: origin.x, top: origin.y, right: origin.x + width, bottom: origin.y + height };
    let at = |x: i32, y: i32| {
        let point = ((y as u16 as isize) << 16) | (x as u16 as isize);
        unsafe { SendMessageW(window, WM_NCHITTEST, WPARAM(0), LPARAM(point)) }.0
    };
    let (row, button) = (ROW_HEIGHT.load(Relaxed), BUTTON_WIDTH.load(Relaxed));
    let gap = (client.left + GAP_LEFT.load(Relaxed) + client.right - GAP_RIGHT.load(Relaxed)) / 2;
    let (middle_x, middle_y) = ((outer.left + outer.right) / 2, (outer.top + outer.bottom) / 2);
    let style = style(window);
    serde_json::json!({
        "step": name,
        "caption_style": style & WS_CAPTION == WS_CAPTION,
        "resizable_style": style & WS_THICKFRAME != 0,
        "maximize_box": style & WS_MAXIMIZEBOX != 0,
        "zoomed": unsafe { IsZoomed(window) }.as_bool(),
        "frame": FRAME.load(Relaxed),
        "row": row,
        "button": button,
        "gap": [GAP_LEFT.load(Relaxed), width - GAP_RIGHT.load(Relaxed)],
        "window": list(outer),
        "visible": list(bounds),
        "client": list(client),
        "work_area": list(monitor.rcWork),
        "monitor": list(monitor.rcMonitor),
        "hits": {
            "top_edge": at(gap, client.top + 1),
            "top_left": at(client.left + 1, client.top + 1),
            "top_right": at(client.right - 2, client.top + 1),
            "top_row_over_close": at(client.right - 4, client.top),
            "gap": at(gap, client.top + row / 2),
            "minimize": at(client.right - button * 5 / 2, client.top + row / 2),
            "maximize": at(client.right - button * 3 / 2, client.top + row / 2),
            "close": at(client.right - button / 2, client.top + row / 2),
            "control": at(client.left + control.0, client.top + control.1),
            "below_row": at(gap, client.top + row + 40),
            "left_edge": at(outer.left + 2, middle_y),
            "right_edge": at(outer.right - 3, middle_y),
            "bottom_edge": at(middle_x, outer.bottom - 3),
            "bottom_left": at(outer.left + 2, outer.bottom - 3),
            "bottom_right": at(outer.right - 3, outer.bottom - 3),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caption_buttons_are_named_from_what_windows_reports() {
        assert_eq!([button_at(HTMINBUTTON), button_at(HTMAXBUTTON), button_at(HTCLOSE)], [MINIMIZE, MAXIMIZE, CLOSE]);
        assert_eq!([button_at(HTCAPTION), button_at(HTCLIENT), button_at(HTTOP)], [0, 0, 0]);
    }
}
