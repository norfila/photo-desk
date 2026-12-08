//! Colours shared by the whole app.
//!
//! The app's see-through colours were chosen with egui 0.31, which mixed them
//! in linear light. egui now mixes in gamma space, where the same numbers come
//! out far dimmer over a dark surface. `white_alpha` and `translucent` keep the
//! chosen look: they give the colour the old mixing produced.
use eframe::egui::{
    Color32,
    ecolor::{gamma_u8_from_linear_f32, linear_f32_from_gamma_u8},
};

/// White at this opacity (0 to 255).
pub fn white_alpha(alpha: u8) -> Color32 {
    let value = gamma_u8_from_linear_f32(f32::from(alpha) / 255.);
    Color32::from_rgba_premultiplied(value, value, value, alpha)
}

/// The colour `r`, `g`, `b` at this opacity (0 to 255).
pub fn translucent(r: u8, g: u8, b: u8, alpha: u8) -> Color32 {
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
        }
        assert_eq!(white_alpha(255), Color32::WHITE);
        assert_eq!(white_alpha(0), Color32::TRANSPARENT);
        assert_eq!(translucent(213, 160, 121, 40).to_array(), [91, 66, 48, 40]);
        assert_eq!(translucent(213, 160, 121, 170).to_array(), [178, 133, 100, 170]);
        assert_eq!(translucent(27, 29, 33, 150).to_array(), [19, 20, 24, 150]);
        assert_eq!(translucent(24, 26, 30, 244).to_array(), [23, 25, 29, 244]);
        assert_eq!(translucent(1, 2, 3, 255), Color32::from_rgb(1, 2, 3));
        assert_eq!(translucent(1, 2, 3, 0), Color32::TRANSPARENT);
    }
}
