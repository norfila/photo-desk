use eframe::egui::{self, Pos2, Rect, Vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sizing {
    Fit,
    Fill,
    Manual,
}
pub struct View {
    pub sizing: Sizing,
    pub zoom: f32,
    pub pan: Vec2,
    pub quarter_turns: u8,
    pub original: [u32; 2],
}
impl Default for View {
    fn default() -> Self {
        Self {
            sizing: Sizing::Fit,
            zoom: 1.,
            pan: Vec2::ZERO,
            quarter_turns: 0,
            original: [1, 1],
        }
    }
}
impl View {
    pub fn dimensions(&self) -> Vec2 {
        let [w, h] = self.original;
        if self.quarter_turns % 2 == 0 {
            egui::vec2(w as f32, h as f32)
        } else {
            egui::vec2(h as f32, w as f32)
        }
    }
    pub fn fit_scale(&self, area: Vec2) -> f32 {
        let d = self.dimensions();
        (area.x / d.x).min(area.y / d.y).max(0.00001)
    }
    pub fn fill_scale(&self, area: Vec2) -> f32 {
        let d = self.dimensions();
        (area.x / d.x).max(area.y / d.y).max(0.00001)
    }
    pub fn update_scale(&mut self, area: Vec2) {
        match self.sizing {
            Sizing::Fit => self.zoom = self.fit_scale(area),
            Sizing::Fill => self.zoom = self.fill_scale(area),
            Sizing::Manual => (),
        }
        self.clamp(area);
    }
    pub fn reset(&mut self, original: [u32; 2], mode: Sizing) {
        self.original = [original[0].max(1), original[1].max(1)];
        self.sizing = mode;
        self.pan = Vec2::ZERO;
        self.quarter_turns = 0;
    }
    pub fn clamp(&mut self, area: Vec2) {
        let limit = ((self.dimensions() * self.zoom - area) * 0.5).max(Vec2::ZERO);
        self.pan.x = self.pan.x.clamp(-limit.x, limit.x);
        self.pan.y = self.pan.y.clamp(-limit.y, limit.y);
    }
    pub fn set_zoom(&mut self, zoom: f32, area: Rect, anchor: Pos2) {
        let old = self.zoom;
        self.zoom = zoom.clamp(
            self.fit_scale(area.size()).min(0.005) / 8.,
            self.fill_scale(area.size()).max(16.) * 4.,
        );
        self.pan =
            (self.pan + (area.center() - anchor)) * (self.zoom / old) + (anchor - area.center());
        self.sizing = Sizing::Manual;
        self.clamp(area.size());
    }
    #[cfg(test)]
    pub fn image_rect(&self, area: Rect) -> Rect {
        Rect::from_center_size(area.center() + self.pan, self.dimensions() * self.zoom)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fill_reaches_every_boundary() {
        for original in [
            [6000, 4000],
            [4000, 6000],
            [16, 9],
            [10000, 100],
            [100, 10000],
        ] {
            for turns in 0..4 {
                let mut v = View::default();
                v.reset(original, Sizing::Fill);
                v.quarter_turns = turns;
                let area = egui::vec2(1234., 777.);
                v.update_scale(area);
                let d = v.dimensions() * v.zoom;
                assert!(d.x >= area.x - 0.01 && d.y >= area.y - 0.01);
            }
        }
    }
    #[test]
    fn fit_keeps_whole_image() {
        let mut v = View::default();
        v.reset([4000, 6000], Sizing::Fit);
        v.update_scale(egui::vec2(800., 600.));
        assert_eq!(v.dimensions() * v.zoom, egui::vec2(400., 600.));
    }
    #[test]
    fn fill_pan_never_exposes_background() {
        let mut v = View::default();
        v.reset([6000, 4000], Sizing::Fill);
        let a = Rect::from_min_size(Pos2::ZERO, egui::vec2(800., 700.));
        v.update_scale(a.size());
        v.pan = egui::vec2(99999., -99999.);
        v.clamp(a.size());
        let r = v.image_rect(a);
        assert!(
            r.left() <= a.left() + 0.01
                && r.right() >= a.right() - 0.01
                && r.top() <= a.top() + 0.01
                && r.bottom() >= a.bottom() - 0.01
        );
    }
}
