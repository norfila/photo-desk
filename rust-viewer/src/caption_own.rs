//! The app's top row in the place of the window's title bar, on Linux.
//!
//! The desktop then gives the window neither buttons nor edges to pull it by,
//! so the app reads the mouse for them itself, before anything it draws does:
//! moving, a double-click that maximizes, the three buttons and the edges work
//! at any time, also while a dialog is open. The desktop does the moving and
//! resizing, so its snapping works as usual.
//!
//! On a Mac the window keeps the system's title bar (see platform/macos.rs) and
//! only the tests use this. Windows has its own way, in caption.rs.

use egui::viewport::ResizeDirection;
use egui::{Context, CursorIcon, Event, PointerButton, Pos2, RawInput, Rect, ViewportCommand, ViewportId};
use std::collections::HashMap;
use std::path::PathBuf;

pub const MINIMIZE: u8 = 1;
pub const MAXIMIZE: u8 = 2;
pub const CLOSE: u8 = 3;

/// How far from its edge a window is resized, and how far from a corner in
/// both directions at once.
const EDGE: f32 = 5.;
const CORNER: f32 = 14.;
/// How far the pressed mouse moves before the window goes with it.
const START: f32 = 4.;
/// Two clicks within this many seconds are a double-click.
const DOUBLE: f64 = 0.4;

/// The windows are without a title bar of the desktop.
pub fn installed() -> bool {
    cfg!(target_os = "linux")
}
pub fn install(_merged: bool) -> bool {
    installed()
}
pub fn set_merged(_merged: bool) {}

/// Where a window has its row, as it was drawn last.
#[derive(Clone, Copy)]
struct Place {
    window: Rect,
    row: Rect,
    button: f32,
    gap: Option<(f32, f32)>,
    /// Not maximized: it has edges to pull.
    loose: bool,
}
impl Place {
    fn button_at(&self, at: Pos2) -> u8 {
        if !self.row.contains(at) {
            return 0;
        }
        let from_right = self.row.right() - at.x;
        [CLOSE, MAXIMIZE, MINIMIZE].into_iter().zip(1..).find(|(_, place)| from_right < self.button * *place as f32).map_or(0, |(button, _)| button)
    }
    fn in_gap(&self, at: Pos2) -> bool {
        self.row.contains(at) && self.gap.is_some_and(|(from, to)| (from..to).contains(&at.x))
    }
    fn edge_at(&self, at: Pos2) -> Option<ResizeDirection> {
        use ResizeDirection::*;
        let window = self.window;
        if !self.loose || !window.contains(at) || window.shrink(EDGE).contains(at) {
            return None;
        }
        let (left, right) = (at.x < window.left() + CORNER, at.x > window.right() - CORNER);
        let (top, bottom) = (at.y < window.top() + CORNER, at.y > window.bottom() - CORNER);
        Some(match (left, right, top, bottom) {
            (true, _, true, _) => NorthWest,
            (_, true, true, _) => NorthEast,
            (true, _, _, true) => SouthWest,
            (_, true, _, true) => SouthEast,
            (true, ..) => West,
            (_, true, ..) => East,
            (_, _, true, _) => North,
            _ => South,
        })
    }
}

#[derive(Default)]
struct Window {
    place: Option<Place>,
    pointer: Option<Pos2>,
    /// The button that is held down.
    held: u8,
    /// The press belongs to the frame: what follows of it is not the app's.
    taken: bool,
    /// Where the empty stretch was pressed.
    grip: Option<Pos2>,
    /// When and where it was pressed before.
    clicked: Option<(f64, Pos2)>,
}

/// Reads the mouse for the windows' rows. One for all windows of the app.
#[derive(Default)]
pub struct Frames(HashMap<ViewportId, Window>);

impl Frames {
    fn read(&mut self, input: &mut RawInput) -> Vec<ViewportCommand> {
        let mut commands = Vec::new();
        let Some(window) = self.0.get_mut(&input.viewport_id) else {
            return commands;
        };
        // Drawing puts it back. Where no row is drawn, as in fullscreen,
        // nothing is taken from the app.
        let place = window.place.take();
        let time = input.time.unwrap_or_default();
        let mut events = Vec::with_capacity(input.events.len());
        for event in input.events.drain(..) {
            match event {
                Event::PointerMoved(at) => {
                    window.pointer = Some(at);
                    let pulled = window.grip.filter(|grip| grip.distance(at) > START);
                    events.push(event);
                    if pulled.is_some() {
                        window.grip = None;
                        window.clicked = None;
                        commands.push(ViewportCommand::StartDrag);
                        // From here on the mouse is the desktop's, which keeps
                        // the release to itself.
                        events.push(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: false, modifiers: Default::default() });
                    }
                }
                Event::PointerGone => {
                    window.pointer = None;
                    events.push(event);
                }
                Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, .. } => {
                    window.pointer = Some(pos);
                    (window.taken, window.held, window.grip) = (false, 0, None);
                    let Some(place) = place else {
                        events.push(event);
                        continue;
                    };
                    if let Some(edge) = place.edge_at(pos) {
                        window.taken = true;
                        commands.push(ViewportCommand::BeginResize(edge));
                        continue;
                    }
                    window.held = place.button_at(pos);
                    if window.held != 0 {
                        window.taken = true;
                        continue;
                    }
                    if place.in_gap(pos) {
                        let twice = window.clicked.is_some_and(|(before, at)| time - before < DOUBLE && at.distance(pos) < START);
                        if twice {
                            window.clicked = None;
                            commands.push(ViewportCommand::Maximized(place.loose));
                        } else {
                            window.clicked = Some((time, pos));
                            window.grip = Some(pos);
                        }
                    }
                    // The app sees it too: it closes an open menu.
                    events.push(event);
                }
                Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, .. } => {
                    window.grip = None;
                    let held = std::mem::take(&mut window.held);
                    if !std::mem::take(&mut window.taken) {
                        events.push(event);
                    } else if let Some(place) = place.filter(|place| held != 0 && place.button_at(pos) == held) {
                        commands.push(match held {
                            MINIMIZE => ViewportCommand::Minimized(true),
                            MAXIMIZE => ViewportCommand::Maximized(place.loose),
                            _ => ViewportCommand::Close,
                        });
                    }
                }
                _ => events.push(event),
            }
        }
        input.events = events;
        commands
    }
}
impl egui::Plugin for Frames {
    fn debug_name(&self) -> &'static str {
        "window frames"
    }
    fn input_hook(&mut self, ctx: &Context, input: &mut RawInput) {
        for command in self.read(input) {
            ctx.send_viewport_cmd_to(input.viewport_id, command);
        }
    }
    fn on_end_pass(&mut self, ui: &mut egui::Ui) {
        let Some(window) = self.0.get(&ui.ctx().viewport_id()) else {
            return;
        };
        let edge = window.place.zip(window.pointer).and_then(|(place, at)| place.edge_at(at));
        if let Some(edge) = edge.filter(|_| !ui.ctx().input(|input| input.pointer.any_down())) {
            ui.ctx().set_cursor_icon(match edge {
                ResizeDirection::North => CursorIcon::ResizeNorth,
                ResizeDirection::South => CursorIcon::ResizeSouth,
                ResizeDirection::East => CursorIcon::ResizeEast,
                ResizeDirection::West => CursorIcon::ResizeWest,
                ResizeDirection::NorthEast => CursorIcon::ResizeNorthEast,
                ResizeDirection::SouthEast => CursorIcon::ResizeSouthEast,
                ResizeDirection::NorthWest => CursorIcon::ResizeNorthWest,
                ResizeDirection::SouthWest => CursorIcon::ResizeSouthWest,
            });
        }
    }
}

/// Tells where the row of the window being drawn is: its three buttons at the
/// right end, each `button` wide, and its empty stretch (from and to). Gives
/// back the button under the pointer and the one held down.
pub fn place(ctx: &Context, row: Rect, button: f32, gap: Option<(f32, f32)>, maximized: bool) -> (u8, u8) {
    let place = Place { window: ctx.content_rect(), row, button, gap, loose: !maximized };
    let viewport = ctx.viewport_id();
    ctx.with_plugin(|frames: &mut Frames| {
        let window = frames.0.entry(viewport).or_default();
        window.place = Some(place);
        let over = window.pointer.filter(|at| place.edge_at(*at).is_none()).map_or(0, |at| place.button_at(at));
        (over, window.held)
    })
    .unwrap_or_default()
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

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2};

    const FREE: Pos2 = pos2(500., 20.);
    const CLOSES: Pos2 = pos2(980., 20.);

    fn moved(at: Pos2) -> Event {
        Event::PointerMoved(at)
    }
    fn mouse(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() }
    }
    /// A window of 1000 by 700 with a row of 44, free from 400 to 800.
    struct Trial {
        frames: Frames,
        maximized: bool,
        row: bool,
    }
    impl Trial {
        fn new() -> Self {
            Self { frames: Frames::default(), maximized: false, row: true }
        }
        /// What the window is asked for, and how many events the app gets.
        fn send(&mut self, time: f64, events: Vec<Event>) -> (Vec<ViewportCommand>, Vec<Event>) {
            let window = Rect::from_min_size(Pos2::ZERO, vec2(1000., 700.));
            let place = Place { window, row: Rect::from_min_size(Pos2::ZERO, vec2(1000., 44.)), button: 46., gap: Some((400., 800.)), loose: !self.maximized };
            self.frames.0.entry(ViewportId::ROOT).or_default().place = self.row.then_some(place);
            let mut input = RawInput { time: Some(time), events, ..Default::default() };
            let commands = self.frames.read(&mut input);
            (commands, input.events)
        }
    }

    #[test]
    fn the_empty_stretch_moves_the_window_and_lets_the_mouse_go() {
        let mut trial = Trial::new();
        let (commands, events) = trial.send(0., vec![moved(FREE), mouse(FREE, true)]);
        assert!(commands.is_empty() && events.len() == 2);
        // A trembling hand does not move it.
        assert!(trial.send(0.1, vec![moved(FREE + vec2(2., 1.))]).0.is_empty());
        let (commands, events) = trial.send(0.2, vec![moved(FREE + vec2(9., 0.))]);
        assert_eq!(commands, [ViewportCommand::StartDrag]);
        assert!(matches!(events[..], [Event::PointerMoved(_), Event::PointerButton { pressed: false, .. }]));
        // Only once, and what comes later is the app's again.
        assert!(trial.send(0.3, vec![moved(FREE + vec2(30., 0.))]).0.is_empty());
        // The place beside it, with the app's own controls, is the app's.
        let control = pos2(100., 20.);
        let (commands, events) = trial.send(1., vec![mouse(control, true), moved(control + vec2(50., 0.)), mouse(control, false)]);
        assert!(commands.is_empty() && events.len() == 3);
    }
    #[test]
    fn a_double_click_maximizes_and_puts_back() {
        let click = || vec![mouse(FREE, true), mouse(FREE, false)];
        let mut trial = Trial::new();
        assert!(trial.send(0., click()).0.is_empty());
        assert_eq!(trial.send(0.2, click()).0, [ViewportCommand::Maximized(true)]);
        // A third click is not another double-click.
        trial.maximized = true;
        assert!(trial.send(0.3, click()).0.is_empty());
        assert_eq!(trial.send(0.5, click()).0, [ViewportCommand::Maximized(false)]);
        // Two slow ones are two.
        assert!(trial.send(2., click()).0.is_empty());
        assert!(trial.send(3., click()).0.is_empty());
    }
    #[test]
    fn the_buttons_answer_when_let_go_over_them() {
        let mut trial = Trial::new();
        let (commands, events) = trial.send(0., vec![mouse(CLOSES, true)]);
        assert!(commands.is_empty() && events.is_empty());
        // Let go elsewhere, nothing happens, and the app hears nothing of it.
        let (commands, events) = trial.send(0.1, vec![mouse(FREE, false)]);
        assert!(commands.is_empty() && events.is_empty());
        let mut press = |x: f32| trial.send(1., vec![mouse(pos2(x, 20.), true), mouse(pos2(x, 20.), false)]).0;
        assert_eq!(press(980.), [ViewportCommand::Close]);
        assert_eq!(press(930.), [ViewportCommand::Maximized(true)]);
        assert_eq!(press(880.), [ViewportCommand::Minimized(true)]);
        assert!(press(850.).is_empty());
    }
    #[test]
    fn the_edges_resize_except_when_maximized() {
        use ResizeDirection::*;
        let places = [
            (pos2(2., 300.), West),
            (pos2(998., 300.), East),
            (pos2(500., 1.), North),
            (pos2(500., 699.), South),
            (pos2(3., 10.), NorthWest),
            (pos2(990., 2.), NorthEast),
            (pos2(8., 698.), SouthWest),
            (pos2(998., 690.), SouthEast),
        ];
        let mut trial = Trial::new();
        for (at, direction) in places {
            let (commands, events) = trial.send(0., vec![mouse(at, true)]);
            assert_eq!(commands, [ViewportCommand::BeginResize(direction)], "{at:?}");
            assert!(events.is_empty());
            // The desktop may or may not pass on the release.
            assert!(trial.send(0.1, vec![mouse(at, false)]).1.is_empty());
        }
        trial.maximized = true;
        let (commands, events) = trial.send(1., vec![mouse(pos2(2., 300.), true)]);
        assert!(commands.is_empty() && events.len() == 1);
        // Then the corner of the screen is the close button's.
        let corner = pos2(999., 0.);
        assert_eq!(trial.send(2., vec![mouse(corner, true), mouse(corner, false)]).0, [ViewportCommand::Close]);
    }
    #[test]
    fn a_press_after_a_lost_release_is_the_apps() {
        let mut trial = Trial::new();
        trial.send(0., vec![mouse(pos2(2., 300.), true)]);
        let inside = pos2(300., 300.);
        assert_eq!(trial.send(1., vec![mouse(inside, true), mouse(inside, false)]).1.len(), 2);
    }
    #[test]
    fn without_a_row_everything_is_the_apps() {
        let mut trial = Trial::new();
        trial.row = false;
        for at in [CLOSES, FREE, pos2(1., 300.)] {
            let (commands, events) = trial.send(0., vec![mouse(at, true), moved(at + vec2(20., 0.)), mouse(at, false)]);
            assert!(commands.is_empty() && events.len() == 3, "{at:?}");
        }
    }
}
