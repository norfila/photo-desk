//! The app's own controls, built once and used by every screen: the menu
//! entry (with its icon column, tick and key), the submenu entry, the
//! segmented control and the switch line of a panel.

use super::*;

/// Width of a menu entry's left column, where its icon or tick goes. Every
/// entry keeps it, so all names in a menu start at the same line.
const MARK: f32 = 18.;

/// What a menu entry shows in its left column.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Mark {
    /// Nothing; the column is kept.
    None,
    /// The command's icon, the same as on its button.
    Icon(IslandIcon),
    /// An option or a choice: ticked while it is on or chosen, empty when not.
    Tick(bool),
    /// A star: rating.
    Star,
    /// A flag: "pick", "none" or "reject".
    Flag(&'static str),
}

impl Mark {
    /// The left column as an atom of the entry, painted in the entry's text
    /// colour (greyed with a disabled entry).
    fn atom<'a>(self) -> egui::Atom<'a> {
        egui::Atom::paint(egui::vec2(MARK, 16.), move |ui, args| {
            let (painter, center, color) = (ui.painter(), args.rect.center(), args.fallback_text_color);
            match self {
                Self::None | Self::Tick(false) => {}
                Self::Icon(icon) => icons::paint(painter, center, icon.glyph(), 15., color),
                Self::Tick(true) => icons::paint(painter, center, icons::CHECK, 15., color),
                Self::Star => paint_star(painter, center, 7., color),
                Self::Flag(flag) => paint_flag(painter, center, flag, 13., color),
            }
        })
    }
}

impl PhotoApp {
    /// A menu entry: its mark, its name, and the key of `command` on the
    /// right. Returns whether it was chosen; choosing closes the menu.
    ///
    /// It fills the menu's width once that is known: while egui first
    /// measures a new menu, the width on offer is its default of 600 points,
    /// and an entry that took it made a right-click menu that wide.
    pub(super) fn menu_line(
        &self,
        ui: &mut egui::Ui,
        mark: Mark,
        label: &str,
        command: Option<Command>,
        enabled: bool,
        hint: Option<&str>,
    ) -> bool {
        let width = if ui.is_sizing_pass() { 0. } else { ui.available_width() };
        let mut button = egui::Button::new((mark.atom(), label)).min_size(egui::vec2(width, 0.));
        if let Some(key) = command.and_then(|c| self.keymap.label(c)) {
            // On a lit entry the key's faint grey would all but vanish (in
            // the dark appearance it is nearly the light's own grey). Lit as
            // egui decides it: by the last frame.
            let lit = enabled
                && ui.ctx().read_response(ui.next_auto_id()).is_some_and(|last| last.hovered() || last.is_pointer_button_down_on());
            button = if lit { button.shortcut_text(RichText::new(key).color(pal().text_soft)) } else { button.shortcut_text(key) };
        }
        let mut response = menu_button(ui, enabled, button);
        if let Mark::Tick(on) = mark {
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, on, label));
        }
        if let Some(hint) = hint {
            response = response.on_hover_text(hint);
        }
        let clicked = response.clicked();
        if clicked {
            ui.close();
        }
        clicked
    }
    /// An entry that opens a submenu to its right, drawn like the others
    /// and lit while its submenu is open.
    pub(super) fn submenu_line<R>(&self, ui: &mut egui::Ui, mark: Mark, label: &str, enabled: bool, add: impl FnOnce(&mut egui::Ui) -> R) -> Option<R> {
        use egui::containers::menu::SubMenuButton;
        let width = if ui.is_sizing_pass() { 0. } else { ui.available_width() };
        let entry = egui::Button::new((mark.atom(), label))
            .right_text(SubMenuButton::arrow_atom(None))
            .min_size(egui::vec2(width, 0.));
        if !enabled {
            ui.add_enabled(false, entry);
            return None;
        }
        let backdrop = ui.painter().add(egui::Shape::Noop);
        let (response, shown) = SubMenuButton::from_button(entry).ui(ui, |ui| {
            popup_style(ui, 180.);
            add(ui)
        });
        light_menu_entry(ui, backdrop, &response, shown.is_some());
        shown.map(|shown| shown.inner)
    }
}

/// One choice of a segmented control.
pub(super) struct Segment<'a> {
    /// Identifies the control across frames.
    pub key: &'a str,
    pub icon: Option<IslandIcon>,
    pub label: &'a str,
    pub hint: Option<String>,
}

/// Several choices side by side on a track, the chosen one lit: the one
/// control for "one of these". `named` false shows the icons alone, with
/// their names as tooltips. `track` is a colour that sets the group apart
/// from the surface it sits on. Returns the choice clicked.
pub(super) fn segmented(ui: &mut egui::Ui, segments: &[Segment], chosen: Option<usize>, named: bool, track: Color32) -> Option<usize> {
    let behind = ui.painter().add(egui::Shape::Noop);
    let mut bounds: Option<Rect> = None;
    let mut clicked = None;
    ui.add_space(2.);
    for (index, segment) in segments.iter().enumerate() {
        let lit = chosen == Some(index);
        let response = match segment.icon {
            Some(icon) if !named => island_icon(ui, segment.key, icon, segment.hint.as_deref().unwrap_or(segment.label), true, lit),
            icon => {
                let response = bar_chip(ui, segment.key, icon, segment.label, false, lit, 160.);
                match &segment.hint {
                    Some(hint) => response.on_hover_text(hint),
                    None => response,
                }
            }
        };
        bounds = Some(bounds.map_or(response.rect, |all| all.union(response.rect)));
        if response.clicked() {
            clicked = Some(index);
        }
    }
    ui.add_space(2.);
    if let Some(bounds) = bounds {
        ui.painter().set(behind, egui::Shape::rect_filled(bounds.expand(1.), 15., track));
    }
    clicked
}

/// A setting in a panel: its name on the left, the app's switch on the
/// right. As with a checkbox, a click anywhere on the line switches it.
/// Returns whether it was clicked.
pub(super) fn switch_line(ui: &mut egui::Ui, label: &str, on: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 28.), Sense::click());
    let color = if response.hovered() { pal().text } else { pal().text_soft };
    ui.painter().text(rect.left_center(), egui::Align2::LEFT_CENTER, label, FontId::proportional(12.), color);
    let place = Rect::from_min_max(egui::pos2(rect.right() - 36., rect.top()), rect.right_bottom());
    let switched = ui.scope_builder(egui::UiBuilder::new().max_rect(place), |ui| crate::dialogs::switch(ui, on, true).clicked()).inner;
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, label));
    switched || response.clicked()
}

/// What a progress ring shows besides how far the work has come.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Ring {
    /// At work: the share done, or `None` while it is not known yet how
    /// much there is to do.
    Working(Option<f32>),
    /// Waiting for other work to finish first: the arc greys.
    Waiting(Option<f32>),
    /// Stopped for a reason the user can act on: a warning mark in place of
    /// the arc.
    Halted,
}

/// The ring's radius, to the middle of its line, and the line's width: 16
/// points across, about as large as the toolbar icons' drawing.
const RING_RADIUS: f32 = 7.;
const RING_LINE: f32 = 2.;

/// Points along the ring's middle, from the top clockwise, `share` of the
/// way round.
fn ring_points(center: Pos2, share: f32) -> Vec<Pos2> {
    let steps = (share * 64.).ceil().max(2.) as usize;
    (0..=steps)
        .map(|step| {
            let angle = std::f32::consts::TAU * share * step as f32 / steps as f32 - std::f32::consts::FRAC_PI_2;
            center + RING_RADIUS * egui::vec2(angle.cos(), angle.sin())
        })
        .collect()
}

/// A small ring that fills clockwise from the top as work gets done, in a
/// slot as high as the toolbar icons. With no `ring` the slot stays empty,
/// so what comes after it keeps its place. It does nothing when clicked:
/// the caller adds the tooltip, and `label` tells screen readers what it
/// shows.
pub(super) fn progress_ring(ui: &mut egui::Ui, ring: Option<Ring>, label: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(16., 28.), Sense::hover());
    let Some(ring) = ring else {
        return response;
    };
    let painter = ui.painter();
    let center = rect.center();
    let (share, color) = match ring {
        Ring::Working(share) => (share, pal().accent),
        Ring::Waiting(share) => (share, pal().muted),
        Ring::Halted => (None, pal().reject),
    };
    let share = share.map(|share| share.clamp(0., 1.));
    // Track and arc are the same kind of line along the same middle, so the
    // arc covers the track exactly: egui draws a circle's outline outside
    // its radius, but a line on both sides of its path.
    let line = |share: f32, color: Color32| {
        let stroke = Stroke::new(RING_LINE, color);
        if share >= 1. {
            let mut points = ring_points(center, 1.);
            points.pop();
            painter.add(egui::Shape::closed_line(points, stroke));
        } else if share > 0. {
            painter.add(egui::Shape::line(ring_points(center, share), stroke));
        }
    };
    line(1., if ring == Ring::Halted { color } else { pal().faint });
    if let Some(share) = share {
        line(share, color);
    }
    if ring == Ring::Halted {
        // An exclamation mark inside.
        painter.line_segment([center - egui::vec2(0., 3.), center + egui::vec2(0., 0.6)], Stroke::new(1.5, color));
        painter.circle_filled(center + egui::vec2(0., 2.6), 0.9, color);
    }
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, label);
        info.value = share.map(|share| (f64::from(share) * 100.).floor());
        info
    });
    response
}
