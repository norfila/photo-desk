//! Every colour of the app: one palette with a dark and a light set.
//!
//! Code that draws asks `pal()` for a colour by what it is for (`text`,
//! `muted`, `accent`, ...), never for a number. Which set is in use follows
//! Windows or the preference; `follow` picks it at the start of each frame.
//! The photo area and what lies on it (the floating toolbar, labels) follow
//! the same set, unless a fixed dark photo background is chosen in the
//! preferences: see `on_photo`.
use std::cell::Cell;

use eframe::egui::{
    self, Color32, Stroke,
    ecolor::{gamma_u8_from_linear_f32, linear_f32_from_gamma_u8},
};

/// The colours of one appearance.
pub struct Palette {
    pub dark: bool,
    /// The window behind everything: filmstrip, filter bar.
    pub window: Color32,
    /// Surfaces that sit on the window: top bar, information panel, cards, dialogs.
    pub raised: Color32,
    /// Recessed areas: the frame a thumbnail sits in, the histogram.
    pub well: Color32,
    /// Fields, dropdowns and checkboxes, and the same hovered and pressed.
    pub control: Color32,
    pub control_hover: Color32,
    pub control_active: Color32,
    /// Buttons, and the same hovered and pressed.
    pub button: Color32,
    pub button_hover: Color32,
    pub button_active: Color32,
    /// Selected text and selected rows in lists.
    pub selection: Color32,
    /// A thumbnail's cell: the photo shown, one of several selected, hovered.
    pub thumb_selected: Color32,
    pub thumb_marked: Color32,
    pub thumb_hover: Color32,
    /// The name under those thumbnails.
    pub thumb_text_selected: Color32,
    pub thumb_text_marked: Color32,
    /// Text, from the strongest to the weakest.
    pub text_strong: Color32,
    pub text: Color32,
    pub text_soft: Color32,
    pub muted: Color32,
    pub dim: Color32,
    /// Icons and text of controls that cannot be used right now.
    pub disabled: Color32,
    /// Marks that are there but not set: an unlit star, a slider's track.
    pub faint: Color32,
    /// The app's one accent: the selected state, links between a control and its value.
    pub accent: Color32,
    /// Text and icons of a lit control, on its accent wash (`accent_tint`):
    /// a warm white in the dark set, a deep accent in the light set.
    pub lit: Color32,
    /// Flags.
    pub pick: Color32,
    pub reject: Color32,
    /// The built-in map.
    pub map_ocean: Color32,
    pub map_land: Color32,
    pub map_border: Color32,
    /// Bars and columns in Statistics.
    pub chart_bar: Color32,
    /// Red, green and blue curves of the histogram.
    pub histogram: [Color32; 3],
    /// What a see-through accent is mixed from (see `accent_tint`).
    accent_wash: [u8; 3],
}

pub static DARK: Palette = Palette {
    dark: true,
    window: Color32::from_rgb(27, 29, 33),
    raised: Color32::from_rgb(30, 32, 36),
    well: Color32::from_rgb(17, 19, 21),
    control: Color32::from_rgb(38, 41, 47),
    control_hover: Color32::from_rgb(48, 52, 59),
    control_active: Color32::from_rgb(70, 54, 42),
    button: Color32::from_rgb(60, 60, 60),
    button_hover: Color32::from_rgb(70, 70, 70),
    button_active: Color32::from_rgb(55, 55, 55),
    selection: Color32::from_rgb(67, 50, 38),
    thumb_selected: Color32::from_rgb(48, 43, 39),
    thumb_marked: Color32::from_rgb(42, 39, 36),
    thumb_hover: Color32::from_rgb(40, 45, 51),
    thumb_text_selected: Color32::from_rgb(239, 219, 202),
    thumb_text_marked: Color32::from_rgb(214, 200, 188),
    text_strong: Color32::from_rgb(235, 237, 241),
    text: Color32::from_rgb(220, 224, 231),
    text_soft: Color32::from_rgb(170, 177, 188),
    muted: Color32::from_rgb(143, 150, 161),
    dim: Color32::from_rgb(112, 120, 133),
    disabled: Color32::from_rgb(80, 85, 94),
    faint: Color32::from_rgb(70, 76, 87),
    accent: Color32::from_rgb(213, 160, 121),
    // On the accent wash the accent itself is only 3.2:1; a warm white is 4.7:1.
    lit: Color32::from_rgb(246, 222, 200),
    pick: Color32::from_rgb(146, 200, 161),
    reject: Color32::from_rgb(219, 150, 147),
    map_ocean: Color32::from_rgb(22, 27, 34),
    map_land: Color32::from_rgb(47, 53, 61),
    map_border: Color32::from_rgb(76, 84, 96),
    chart_bar: Color32::from_rgb(120, 128, 140),
    histogram: [
        Color32::from_rgb(220, 121, 121),
        Color32::from_rgb(130, 189, 146),
        Color32::from_rgb(128, 159, 214),
    ],
    accent_wash: [213, 160, 121],
};

pub static LIGHT: Palette = Palette {
    dark: false,
    window: Color32::from_rgb(243, 244, 246),
    raised: Color32::from_rgb(251, 251, 252),
    well: Color32::from_rgb(226, 228, 232),
    control: Color32::from_rgb(234, 236, 240),
    control_hover: Color32::from_rgb(224, 227, 232),
    control_active: Color32::from_rgb(241, 223, 208),
    button: Color32::from_rgb(230, 232, 237),
    button_hover: Color32::from_rgb(219, 222, 228),
    button_active: Color32::from_rgb(207, 211, 218),
    selection: Color32::from_rgb(246, 226, 209),
    thumb_selected: Color32::from_rgb(245, 229, 216),
    thumb_marked: Color32::from_rgb(246, 238, 231),
    thumb_hover: Color32::from_rgb(231, 234, 239),
    thumb_text_selected: Color32::from_rgb(110, 60, 22),
    thumb_text_marked: Color32::from_rgb(126, 82, 48),
    text_strong: Color32::from_rgb(17, 19, 23),
    text: Color32::from_rgb(31, 35, 41),
    text_soft: Color32::from_rgb(70, 77, 88),
    muted: Color32::from_rgb(94, 101, 113),
    dim: Color32::from_rgb(118, 125, 137),
    disabled: Color32::from_rgb(174, 179, 188),
    faint: Color32::from_rgb(198, 202, 209),
    accent: Color32::from_rgb(150, 88, 40),
    lit: Color32::from_rgb(126, 72, 30),
    pick: Color32::from_rgb(40, 122, 70),
    reject: Color32::from_rgb(186, 58, 54),
    map_ocean: Color32::from_rgb(205, 219, 232),
    map_land: Color32::from_rgb(242, 241, 236),
    map_border: Color32::from_rgb(160, 170, 182),
    chart_bar: Color32::from_rgb(150, 157, 168),
    histogram: [
        Color32::from_rgb(200, 80, 80),
        Color32::from_rgb(66, 148, 92),
        Color32::from_rgb(70, 110, 190),
    ],
    accent_wash: [196, 120, 60],
};

impl Palette {
    /// A see-through layer that sets a surface apart: hover, pressed, a row's
    /// background, a hairline. `strength` (0 to 255) is the scale the dark set
    /// was tuned on; it lightens a dark surface and darkens a light one.
    pub fn tint(&self, strength: u8) -> Color32 {
        if self.dark {
            white_alpha(strength)
        } else {
            Color32::from_black_alpha((f32::from(strength) * 1.6).min(255.) as u8)
        }
    }
    /// The accent as a see-through layer, for selected and lit backgrounds.
    pub fn accent_tint(&self, strength: u8) -> Color32 {
        let [r, g, b] = self.accent_wash;
        self.wash(Color32::from_rgb(r, g, b), strength)
    }
    /// Any colour as a see-through layer of this strength (0 to 255).
    pub fn wash(&self, color: Color32, strength: u8) -> Color32 {
        if self.dark {
            translucent(color.r(), color.g(), color.b(), strength)
        } else {
            let opacity = (f32::from(strength) * 1.3).min(255.) as u8;
            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), opacity)
        }
    }
}

thread_local! {
    static CURRENT: Cell<&'static Palette> = const { Cell::new(&DARK) };
}

/// The palette in use where this is called.
pub fn pal() -> &'static Palette {
    CURRENT.with(Cell::get)
}

/// Use the palette of the appearance the window has this frame.
pub fn follow(ctx: &egui::Context) {
    let palette = match ctx.theme() {
        egui::Theme::Dark => &DARK,
        egui::Theme::Light => &LIGHT,
    };
    CURRENT.with(|current| current.set(palette));
}

/// Draw what lies on the photo area. It uses the window's set, except on a
/// `dark` background chosen in the preferences in the light appearance:
/// there it uses the dark set, so text stays readable. `ui`'s own widgets
/// (labels, buttons, menus' buttons) follow.
pub fn on_photo<R>(ui: &mut egui::Ui, dark: bool, draw: impl FnOnce(&mut egui::Ui) -> R) -> R {
    if !dark || pal().dark {
        return draw(ui);
    }
    let outer = CURRENT.with(|current| current.replace(&DARK));
    let result = ui
        .scope(|ui| {
            ui.style_mut().visuals = visuals(&DARK);
            draw(ui)
        })
        .inner;
    CURRENT.with(|current| current.set(outer));
    result
}

/// The appearance named in the preferences: "light", "dark", anything else follows Windows.
pub fn preference(name: &str) -> egui::ThemePreference {
    match name {
        "light" => egui::ThemePreference::Light,
        "dark" => egui::ThemePreference::Dark,
        _ => egui::ThemePreference::System,
    }
}

/// egui's own widget colours for a palette.
pub fn visuals(palette: &Palette) -> egui::Visuals {
    let mut visuals = if palette.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    visuals.panel_fill = palette.window;
    visuals.window_fill = palette.raised;
    visuals.window_corner_radius = 6.into();
    visuals.selection.bg_fill = palette.selection;
    visuals.selection.stroke = Stroke::new(1.0_f32, palette.accent);
    visuals.weak_text_color = Some(if palette.dark { Color32::from_gray(83) } else { palette.disabled });
    visuals.handle_shape = egui::style::HandleShape::Circle;
    let widgets = &mut visuals.widgets;
    widgets.noninteractive.corner_radius = 2.into();
    widgets.inactive.corner_radius = 2.into();
    widgets.inactive.bg_fill = palette.control;
    widgets.inactive.weak_bg_fill = palette.button;
    widgets.hovered.corner_radius = 3.into();
    widgets.hovered.bg_fill = palette.control_hover;
    widgets.hovered.weak_bg_fill = palette.button_hover;
    widgets.hovered.expansion = 1.;
    widgets.active.corner_radius = 2.into();
    widgets.active.bg_fill = palette.control_active;
    widgets.active.weak_bg_fill = palette.button_active;
    widgets.active.expansion = 1.;
    widgets.open.corner_radius = 2.into();
    if palette.dark {
        widgets.inactive.fg_stroke = Stroke::new(1.0_f32, Color32::from_gray(180));
        widgets.hovered.fg_stroke = Stroke::new(1.5_f32, Color32::from_gray(240));
    } else {
        widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, palette.text_soft);
        widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, palette.faint);
        // On a light surface a field or a box is only seen by its outline.
        widgets.inactive.bg_stroke = Stroke::new(1.0_f32, palette.faint);
        widgets.hovered.bg_stroke = Stroke::new(1.0_f32, palette.disabled);
        widgets.active.bg_stroke = Stroke::new(1.0_f32, palette.accent);
        widgets.inactive.fg_stroke = Stroke::new(1.0_f32, palette.text);
        widgets.hovered.fg_stroke = Stroke::new(1.5_f32, palette.text_strong);
        widgets.active.fg_stroke = Stroke::new(1.5_f32, palette.text_strong);
    }
    visuals
}

/// Tint for drawing a picture as it is.
pub const NO_TINT: Color32 = Color32::WHITE;
/// The photo area when the saved background colour cannot be read.
/// Text that is read (notes, hints, field rows, status lines), in points:
/// the smallest size for it. Body text is 12.5 (`classic_metrics`).
pub const SMALL: f32 = 12.;
/// Labels squeezed into a fixed room: chart axes, thumbnail captions,
/// counts and badges.
pub const TINY: f32 = 11.;
/// The floating toolbar over a photo: the top bar's surface, nearly opaque.
pub fn island_fill() -> Color32 {
    if pal().dark {
        translucent(24, 26, 30, 244)
    } else {
        let raised = pal().raised;
        Color32::from_rgba_unmultiplied(raised.r(), raised.g(), raised.b(), 244)
    }
}
/// Shadow under the floating toolbar.
pub fn island_shadow() -> Color32 {
    Color32::from_black_alpha(if pal().dark { 100 } else { 40 })
}
/// Backing of a label on a photo or on the map, and its text: dark with
/// light text in the dark set, light with dark text in the light set.
pub fn label_scrim() -> Color32 {
    scrim(180, 225)
}
/// The same, softer, for small print such as the map's credit.
pub fn label_scrim_soft() -> Color32 {
    scrim(150, 200)
}
fn scrim(dark: u8, light: u8) -> Color32 {
    if pal().dark {
        Color32::from_black_alpha(dark)
    } else {
        let raised = pal().raised;
        Color32::from_rgba_unmultiplied(raised.r(), raised.g(), raised.b(), light)
    }
}
pub fn label_text() -> Color32 {
    if pal().dark { Color32::from_rgb(211, 211, 211) } else { pal().text }
}
pub fn label_text_strong() -> Color32 {
    if pal().dark { Color32::WHITE } else { pal().text_strong }
}

// Fixed colours: what lies on a photo itself or on map tiles has to read on
// any picture, so it does not change with the appearance.
/// A thumbnail held back from the filter is dimmed with this.
pub fn held_veil() -> Color32 {
    let window = pal().window;
    if pal().dark {
        translucent(window.r(), window.g(), window.b(), 150)
    } else {
        Color32::from_rgba_unmultiplied(window.r(), window.g(), window.b(), 150)
    }
}
/// The "has a position" badge on a thumbnail: backing, pin, the pin's hole.
pub const BADGE_SCRIM: Color32 = Color32::from_black_alpha(170);
pub const BADGE_PIN: Color32 = Color32::from_rgb(236, 230, 222);
pub const BADGE_HOLE: Color32 = Color32::from_rgb(40, 40, 42);
/// Markers on the map: fill, the same hovered, outline and count, the ring
/// around the shown photo's marker.
pub const MARKER: Color32 = Color32::from_rgb(213, 160, 121);
pub const MARKER_HOVER: Color32 = Color32::from_rgb(236, 190, 156);
pub const MARKER_OUTLINE: Color32 = Color32::from_rgb(20, 22, 26);
pub const MARKER_RING: Color32 = Color32::WHITE;
/// A marker whose position waits to be written.
pub const MARKER_PENDING: Color32 = Color32::from_rgb(96, 176, 255);
/// The info overlay's lines over a photo, and the dark edge around them.
pub const OVERLAY_TEXT: Color32 = Color32::WHITE;
pub const OVERLAY_EDGE: Color32 = Color32::from_black_alpha(140);
/// Text about positions that wait to be written.
pub fn pending() -> Color32 {
    if pal().dark { MARKER_PENDING } else { Color32::from_rgb(20, 104, 196) }
}
/// The route between the markers: a line in their colour along a dark
/// edge, which shows on the built-in map, the street map and satellite
/// images alike.
pub const ROUTE: Color32 = MARKER;
pub const ROUTE_EDGE: Color32 = MARKER_OUTLINE;

/// White at this opacity (0 to 255), as egui 0.31 mixed it: the dark set's
/// see-through layers were chosen with that mixing, which comes out far
/// brighter over a dark surface than today's.
fn white_alpha(alpha: u8) -> Color32 {
    let value = gamma_u8_from_linear_f32(f32::from(alpha) / 255.);
    Color32::from_rgba_premultiplied(value, value, value, alpha)
}

/// The colour `r`, `g`, `b` at this opacity (0 to 255), mixed the same way.
fn translucent(r: u8, g: u8, b: u8, alpha: u8) -> Color32 {
    match alpha {
        0 => Color32::TRANSPARENT,
        255 => Color32::from_rgb(r, g, b),
        _ => {
            let opacity = f32::from(alpha) / 255.;
            let [r, g, b] = [r, g, b]
                .map(|value| gamma_u8_from_linear_f32(linear_f32_from_gamma_u8(value) * opacity));
            Color32::from_rgba_premultiplied(r, g, b, alpha)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The values egui 0.31 produced for the same calls, read from egui 0.31.
    #[test]
    fn see_through_colours_match_the_look_they_were_chosen_with() {
        for (alpha, value) in [(10, 56), (22, 83), (34, 102), (128, 188)] {
            assert_eq!(white_alpha(alpha).to_array(), [value, value, value, alpha]);
            assert_eq!(DARK.tint(alpha), white_alpha(alpha));
        }
        assert_eq!(white_alpha(255), Color32::WHITE);
        assert_eq!(white_alpha(0), Color32::TRANSPARENT);
        assert_eq!(DARK.accent_tint(40).to_array(), [91, 66, 48, 40]);
        assert_eq!(translucent(27, 29, 33, 150).to_array(), [19, 20, 24, 150]);
        assert_eq!(island_fill().to_array(), [23, 25, 29, 244]);
        assert_eq!(translucent(1, 2, 3, 255), Color32::from_rgb(1, 2, 3));
        assert_eq!(translucent(1, 2, 3, 0), Color32::TRANSPARENT);
    }

    /// WCAG contrast ratio between two opaque colours.
    fn contrast(a: Color32, b: Color32) -> f32 {
        let luminance = |c: Color32| {
            0.2126 * linear_f32_from_gamma_u8(c.r())
                + 0.7152 * linear_f32_from_gamma_u8(c.g())
                + 0.0722 * linear_f32_from_gamma_u8(c.b())
        };
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// Text has to be readable on every surface it is written on, in both sets.
    #[test]
    fn text_is_readable_on_its_surfaces_in_both_appearances() {
        for palette in [&DARK, &LIGHT] {
            let name = if palette.dark { "dark" } else { "light" };
            for (surface_name, surface) in [("window", palette.window), ("raised", palette.raised)] {
                for (text_name, text, least) in [
                    ("text_strong", palette.text_strong, 7.),
                    ("text", palette.text, 7.),
                    ("text_soft", palette.text_soft, 4.5),
                    ("muted", palette.muted, 4.5),
                    ("accent", palette.accent, 4.5),
                    ("pick", palette.pick, 4.5),
                    ("reject", palette.reject, 4.5),
                    // Secondary marks, not body text: the 3:1 of large text and graphics.
                    ("dim", palette.dim, 3.),
                ] {
                    let ratio = contrast(text, surface);
                    assert!(ratio >= least, "{name}: {text_name} on {surface_name} is {ratio:.2}, needs {least}");
                }
            }
            // The primary button: lit text on the selection colour.
            let ratio = contrast(palette.lit, palette.selection);
            assert!(ratio >= 4.5, "{name}: text on the primary button is {ratio:.2}");
            for (cell_name, cell, text) in [
                ("selected", palette.thumb_selected, palette.thumb_text_selected),
                ("marked", palette.thumb_marked, palette.thumb_text_marked),
            ] {
                let ratio = contrast(text, cell);
                assert!(ratio >= 4.5, "{name}: name under a {cell_name} thumbnail is {ratio:.2}");
            }
        }
    }

    /// Hover and selection layers must stay see-through and must not wash a
    /// light surface out to white or a dark one to black.
    #[test]
    fn see_through_layers_move_a_surface_the_right_way() {
        let over = |layer: Color32, surface: Color32| {
            let keep = 1. - f32::from(layer.a()) / 255.;
            let mix = |top: u8, under: u8| (f32::from(top) + f32::from(under) * keep).round().min(255.) as u8;
            Color32::from_rgb(mix(layer.r(), surface.r()), mix(layer.g(), surface.g()), mix(layer.b(), surface.b()))
        };
        for strength in [6, 14, 18, 30] {
            assert!(over(DARK.tint(strength), DARK.raised).g() > DARK.raised.g());
            let light = over(LIGHT.tint(strength), LIGHT.raised);
            assert!(light.g() < LIGHT.raised.g() && light.g() > 180, "{strength}: {light:?}");
        }
        let selected = over(LIGHT.accent_tint(40), LIGHT.raised);
        assert!(selected.r() > selected.b() + 10 && selected.r() < 250, "a warm, visible wash: {selected:?}");
    }

    /// A lit control's text is readable on its accent wash, on every surface
    /// a control sits on (a segmented control's track is `well`).
    #[test]
    fn lit_text_is_readable_on_its_wash() {
        let over = |layer: Color32, surface: Color32| {
            let keep = 1. - f32::from(layer.a()) / 255.;
            let mix = |top: u8, under: u8| (f32::from(top) + f32::from(under) * keep).round().min(255.) as u8;
            Color32::from_rgb(mix(layer.r(), surface.r()), mix(layer.g(), surface.g()), mix(layer.b(), surface.b()))
        };
        for palette in [&DARK, &LIGHT] {
            for surface in [palette.well, palette.window, palette.raised] {
                let ratio = contrast(palette.lit, over(palette.accent_tint(40), surface));
                assert!(ratio >= 4.5, "dark {}: lit text on a lit control is {ratio:.2}", palette.dark);
            }
            // An unlit star or mark is still seen (3:1 for graphics).
            for surface in [palette.window, palette.raised] {
                let ratio = contrast(palette.dim, surface);
                assert!(ratio >= 3., "dark {}: an unlit star is {ratio:.2}", palette.dark);
            }
        }
    }
}
