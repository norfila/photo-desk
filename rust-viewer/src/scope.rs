//! The colour wheel (a vectorscope): which colours the photo holds and how
//! strong they are. Grey lies in the middle; the further out, the more
//! saturated; the direction is the hue, with red at the top left, blue at
//! the right and yellow at the left, as video scopes draw it. The six dots
//! on the rim are the pure colours, and the solid line is where skin tones
//! of any complexion fall.
//!
//! It is worked out from the shown picture when the wheel is on screen, on
//! the same even grid of pixels as the histogram, and kept until another
//! picture is shown.

use super::*;

const CELLS: usize = 96;
/// The pure colours lie up to 0.534 from grey (green and magenta); the
/// wheel's rim is just beyond.
const REACH: f32 = 0.54;
/// Skin tones, in degrees from the right, counter-clockwise.
const SKIN_DEGREES: f32 = 123.;
const PRIMARIES: [[u8; 3]; 6] = [[255, 0, 0], [255, 0, 255], [0, 0, 255], [0, 255, 255], [0, 255, 0], [255, 255, 0]];

/// Where a colour lies on the wheel: right (towards blue) and up (towards
/// red), each from -1 to 1, with grey at 0, 0.
pub(super) fn chroma(r: u8, g: u8, b: u8) -> (f32, f32) {
    let (r, g, b) = (f32::from(r) / 255., f32::from(g) / 255., f32::from(b) / 255.);
    ((-0.168_736 * r - 0.331_264 * g + 0.5 * b) / REACH, (0.5 * r - 0.418_688 * g - 0.081_312 * b) / REACH)
}
/// The colour a place on the wheel stands for, at one lightness.
fn colour_at(x: f32, y: f32, light: f32) -> [u8; 3] {
    let (cb, cr) = (x * REACH, y * REACH);
    [light + 1.402 * cr, light - 0.344_136 * cb - 0.714_136 * cr, light + 1.772 * cb].map(|value| (value.clamp(0., 1.) * 255.) as u8)
}
/// The cell of the wheel's grid a colour falls into: column and row, the
/// first row at the top.
fn cell(r: u8, g: u8, b: u8) -> (usize, usize) {
    let (x, y) = chroma(r, g, b);
    let at = |value: f32| (((value + 1.) / 2. * CELLS as f32) as usize).min(CELLS - 1);
    (at(x), at(-y))
}
/// How many of the photo's pixels fall into each cell. As for the
/// histogram, an even grid of about 256k pixels stands for the photo, and
/// transparent pixels are left out.
pub(super) fn sample(pixels: &[u8], width: usize, height: usize) -> Vec<u32> {
    let mut counts = vec![0u32; CELLS * CELLS];
    let stride = (((width * height) as f64 / 262_144.).sqrt().ceil() as usize).max(1);
    for row in (0..height).step_by(stride) {
        for column in (0..width).step_by(stride) {
            let at = (row * width + column) * 4;
            let Some(pixel) = pixels.get(at..at + 4) else {
                continue;
            };
            if pixel[3] != 0 {
                let (x, y) = cell(pixel[0], pixel[1], pixel[2]);
                counts[y * CELLS + x] += 1;
            }
        }
    }
    counts
}
/// The cells as a picture: each in the colour it stands for, the more
/// pixels it holds the more solid.
fn picture(counts: &[u32], light: f32) -> egui::ColorImage {
    let most = counts.iter().copied().max().unwrap_or(0).max(1) as f32;
    let mut image = egui::ColorImage::filled([CELLS, CELLS], Color32::TRANSPARENT);
    for (index, &count) in counts.iter().enumerate() {
        if count == 0 {
            continue;
        }
        let middle = |cell: usize| (cell as f32 + 0.5) / CELLS as f32 * 2. - 1.;
        let [r, g, b] = colour_at(middle(index % CELLS), -middle(index / CELLS), light);
        // A cell with one pixel still shows; the fullest is solid.
        let share = (1. + count as f32).ln() / (1. + most).ln();
        image.pixels[index] = Color32::from_rgba_unmultiplied(r, g, b, (70. + 185. * share) as u8);
    }
    image
}

impl PhotoApp {
    /// Histogram or colour wheel: the switch above them. Returns whether
    /// the wheel is chosen.
    pub(super) fn tones_switch(&mut self, ui: &mut egui::Ui) -> bool {
        let wheel = self.settings.preferences.tones == "wheel";
        let mut choose = None;
        let segments = [
            Segment { key: "tones-histogram", icon: None, label: t("info.histogram_short"), hint: None },
            Segment { key: "tones-wheel", icon: None, label: t("info.wheel"), hint: Some(t("info.wheel_hint").to_owned()) },
        ];
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.;
            choose = segmented(ui, &segments, Some(usize::from(wheel)), true, pal().well).map(|index| ["histogram", "wheel"][index]);
        });
        ui.add_space(4.);
        if let Some(tones) = choose.filter(|tones| *tones != self.settings.preferences.tones) {
            self.settings.preferences.tones = tones.into();
            self.save_settings();
        }
        self.settings.preferences.tones == "wheel"
    }
    /// The colour wheel of the shown picture.
    pub(super) fn tone_wheel(&mut self, ui: &mut egui::Ui, data: Option<&Decoded>) {
        let side = ui.available_width().min(230.);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), side), Sense::hover());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0., pal().well);
        let (centre, radius) = (rect.center(), side / 2. - 12.);
        let dark = pal().dark;
        if let Some(data) = data {
            // The same picture as last frame: the same wheel.
            let key = (data.pixels.as_ptr() as usize, dark);
            if self.scope.as_ref().is_none_or(|(known, _)| *known != key) {
                let counts = sample(&data.pixels, data.width as usize, data.height as usize);
                let image = picture(&counts, if dark { 0.7 } else { 0.45 });
                self.scope = Some((key, ui.ctx().load_texture("colour-wheel", image, TextureOptions::LINEAR)));
            }
            if let Some((_, texture)) = &self.scope {
                painter.image(texture.id(), Rect::from_center_size(centre, Vec2::splat(radius * 2.)), Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.)), theme::NO_TINT);
            }
        }
        let towards = |x: f32, y: f32, share: f32| centre + egui::vec2(x, -y) * radius * share;
        let guide = Stroke::new(1.0_f32, pal().muted);
        for [r, g, b] in PRIMARIES {
            let (x, y) = chroma(r, g, b);
            let length = x.hypot(y);
            let (x, y) = (x / length, y / length);
            painter.extend(egui::Shape::dashed_line(&[centre, towards(x, y, 0.94)], guide, 4., 4.));
            // Three quarters of the way out: a colour as strong as that is strong.
            let across = egui::vec2(y, x) * 5.;
            painter.line_segment([towards(x, y, 0.75) - across, towards(x, y, 0.75) + across], guide);
        }
        let skin = SKIN_DEGREES.to_radians();
        painter.line_segment([centre, towards(skin.cos(), skin.sin(), 0.97)], Stroke::new(1.5_f32, pal().text_soft));
        // The rim, in the colour of each direction.
        const STEPS: usize = 120;
        let rim: Vec<Pos2> = (0..=STEPS).map(|step| step as f32 / STEPS as f32 * std::f32::consts::TAU).map(|angle| towards(angle.cos(), angle.sin(), 1.)).collect();
        for (step, ends) in rim.windows(2).enumerate() {
            let angle = (step as f32 + 0.5) / STEPS as f32 * std::f32::consts::TAU;
            let [r, g, b] = colour_at(angle.cos(), angle.sin(), 0.5);
            painter.line_segment([ends[0], ends[1]], Stroke::new(2.0_f32, Color32::from_rgb(r, g, b)));
        }
        for [r, g, b] in PRIMARIES {
            let (x, y) = chroma(r, g, b);
            let length = x.hypot(y);
            painter.circle(towards(x / length, y / length, 1.), 5., Color32::from_rgb(r, g, b), Stroke::new(1.0_f32, pal().well));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_lie_where_a_vectorscope_draws_them() {
        let (x, y) = chroma(128, 128, 128);
        assert!(x.abs() < 1e-3 && y.abs() < 1e-3, "grey is the middle");
        let (x, y) = chroma(255, 0, 0);
        assert!(x < 0. && y > 0. && y > -x * 2., "red: up, a little to the left ({x}, {y})");
        let (x, y) = chroma(0, 0, 255);
        assert!(x > 0.9 && y.abs() < x / 4., "blue: at the right ({x}, {y})");
        let (x, y) = chroma(255, 255, 0);
        assert!(x < -0.9 && y.abs() < -x / 4., "yellow: at the left ({x}, {y})");
        let (x, y) = chroma(0, 255, 0);
        assert!(x < 0. && y < 0., "green: bottom left ({x}, {y})");
        let (x, y) = chroma(0, 255, 255);
        assert!(x > 0. && y < 0. && -y > x * 2., "cyan: down, a little to the right ({x}, {y})");
        let (x, y) = chroma(255, 0, 255);
        assert!(x > 0. && y > 0., "magenta: top right ({x}, {y})");
        for [r, g, b] in PRIMARIES {
            let (x, y) = chroma(r, g, b);
            assert!((0.9..1.).contains(&x.hypot(y)), "the pure colours lie just inside the rim");
            // A place on the wheel stands for the colour that falls there.
            let [r2, g2, b2] = colour_at(x, y, 0.5);
            let (x2, y2) = chroma(r2, g2, b2);
            assert!((y2.atan2(x2) - y.atan2(x)).abs() < 0.2, "{r} {g} {b} comes back as {r2} {g2} {b2}");
        }
    }

    #[test]
    fn the_wheel_counts_an_even_grid_and_leaves_out_what_is_transparent() {
        // Left half red, right half grey; the bottom row transparent.
        let (width, height) = (8, 4);
        let mut pixels = Vec::new();
        for row in 0..height {
            for column in 0..width {
                let alpha = if row == height - 1 { 0 } else { 255 };
                pixels.extend(if column < width / 2 { [255, 0, 0, alpha] } else { [128, 128, 128, alpha] });
            }
        }
        let counts = sample(&pixels, width, height);
        let (red, grey) = (cell(255, 0, 0), cell(128, 128, 128));
        assert_eq!(counts[red.1 * CELLS + red.0], 12);
        assert_eq!(counts[grey.1 * CELLS + grey.0], 12);
        assert_eq!(counts.iter().sum::<u32>(), 24);
        assert!(red.1 < CELLS / 8 && grey == (CELLS / 2, CELLS / 2), "red near the top, grey in the middle");
        let image = picture(&counts, 0.7);
        assert!(image.pixels[red.1 * CELLS + red.0].a() == 255 && image.pixels[0].a() == 0);
        let [r, g, b, _] = image.pixels[red.1 * CELLS + red.0].to_array();
        assert!(r > g && r > b, "the red cell is drawn reddish");
    }
}
