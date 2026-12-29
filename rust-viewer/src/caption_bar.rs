//! The window's buttons in the app's top row, and the slim strip that stands
//! in for the top row where there is none (always on Linux, a trial on
//! Windows; see `crate::caption`).

use super::*;
use crate::caption::{CLOSE, MAXIMIZE, MINIMIZE};

/// A caption button's width and the strip's height, in points: Windows' own
/// at 100 %.
const BUTTON: f32 = 46.;
pub(super) const STRIP: f32 = 32.;
/// The desktop gives the app's windows no title bar.
pub(super) const OWN_FRAME: bool = cfg!(target_os = "linux");
/// The least stretch of the top row that stays empty, to take hold of the
/// window by.
pub(super) const HANDLE: f32 = 56.;

impl PhotoApp {
    /// The top row is the title bar: always on Linux; on Windows when the
    /// preference is on and the window's messages are hooked. Not in fullscreen.
    pub(super) fn merged(&self) -> bool {
        let preferred = self.settings.preferences.merge_title_bar;
        let merged = if cfg!(test) { preferred } else { crate::caption::installed() && (preferred || OWN_FRAME) };
        merged
            && !self.fullscreen
            && !self.window_fullscreen
    }
    /// The room at the right end of the top row for the window's buttons.
    pub(super) fn caption_room(&self) -> f32 {
        if self.merged() { BUTTON * 3. } else { 0. }
    }
    /// What the top row's own controls leave free besides: the buttons and
    /// a stretch to take hold of the window by.
    pub(super) fn caption_reserve(&self) -> f32 {
        if self.merged() { BUTTON * 3. + HANDLE } else { 0. }
    }
    /// Draws minimize, maximize and close at the right end of `row` (which
    /// begins at the window's top edge), and tells `crate::caption` where they
    /// are and which stretch of the row (`gap`, from and to, in points) is empty.
    pub(super) fn caption_buttons(&self, ui: &egui::Ui, row: Rect, gap: Option<(f32, f32)>) {
        let scale = ui.ctx().pixels_per_point();
        let maximized = ui.ctx().input(|input| input.viewport().maximized.unwrap_or(false));
        let gap = gap.filter(|(from, to)| to - from >= 24.);
        #[cfg(windows)]
        let (over, held) = {
            let px = |points: f32| (points * scale).round() as i32;
            let (gap_left, gap_right) = gap.map_or((i32::MAX, 0), |(from, to)| (px(from), px(row.right() - to)));
            crate::caption::report(px(BUTTON), px(row.bottom()), gap_left, gap_right);
            crate::caption::buttons()
        };
        #[cfg(not(windows))]
        let (over, held) = crate::caption::place(ui.ctx(), row, BUTTON, gap, maximized);
        if OWN_FRAME && !maximized {
            // Without a frame of the desktop's, a dark window would run into
            // another dark one.
            let layer = egui::LayerId::new(egui::Order::Foreground, Id::unique("window-edge"));
            let line = Stroke::new(1.0_f32, pal().tint(28));
            ui.ctx().layer_painter(layer).rect_stroke(ui.ctx().content_rect(), 0., line, egui::StrokeKind::Inside);
        }
        let painter = ui.painter();
        for (place, button) in [CLOSE, MAXIMIZE, MINIMIZE].into_iter().enumerate() {
            let rect = Rect::from_min_max(
                egui::pos2(row.right() - BUTTON * (place + 1) as f32, row.top()),
                egui::pos2(row.right() - BUTTON * place as f32, row.bottom()),
            );
            let hovered = over == button;
            let pressed = hovered && held == button;
            // Close turns red under the pointer, as it does in Windows.
            let fill = match (button == CLOSE, hovered, pressed) {
                (true, _, true) => Color32::from_rgb(148, 32, 22),
                (true, true, _) => Color32::from_rgb(196, 43, 28),
                (false, _, true) => pal().tint(34),
                (false, true, _) => pal().tint(18),
                _ => Color32::TRANSPARENT,
            };
            painter.rect_filled(rect, 0., fill);
            let color = if button == CLOSE && (hovered || pressed) { Color32::WHITE } else { pal().text };
            let stroke = Stroke::new(1.0_f32, color);
            // On whole pixels, so the thin lines stay sharp.
            let center = egui::pos2((rect.center().x * scale).round() / scale, (rect.center().y * scale).round() / scale);
            let square = |min: Pos2, size: f32| {
                painter.rect_stroke(Rect::from_min_size(min, Vec2::splat(size)), 1., stroke, egui::StrokeKind::Inside);
            };
            match button {
                MINIMIZE => {
                    painter.line_segment([center - egui::vec2(5., 0.), center + egui::vec2(5., 0.)], stroke);
                }
                MAXIMIZE if maximized => {
                    // Restore: a square in front of another.
                    square(center + egui::vec2(-5., -3.), 8.);
                    let back = [center + egui::vec2(-3., -3.), center + egui::vec2(-3., -5.), center + egui::vec2(5., -5.), center + egui::vec2(5., 3.), center + egui::vec2(3., 3.)];
                    painter.add(egui::Shape::line(back.to_vec(), stroke));
                }
                MAXIMIZE => square(center - egui::vec2(5., 5.), 10.),
                _ => {
                    painter.line_segment([center - egui::vec2(5., 5.), center + egui::vec2(5., 5.)], stroke);
                    painter.line_segment([center + egui::vec2(-5., 5.), center + egui::vec2(5., -5.)], stroke);
                }
            }
        }
    }
    /// Where the top row is not shown (the focused photo view): a strip with
    /// the photo's name and the window's buttons, the size of a title bar.
    pub(super) fn caption_strip(&self, root: &mut egui::Ui) {
        let name = self.current.as_deref().map_or_else(|| "Photo Desk".to_owned(), file_name);
        self.title_strip(root, name);
    }
    /// A strip with this name and the window's buttons.
    pub(super) fn title_strip(&self, root: &mut egui::Ui, name: String) {
        let panel = egui::Panel::top("caption-strip")
            .exact_size(STRIP)
            .frame(egui::Frame::new().fill(pal().raised).inner_margin(panel_padding(12, 0, PanelEdge::Bottom)))
            .show(root, |ui| {
                let mut job = egui::text::LayoutJob::simple_singleline(name, FontId::proportional(12.), pal().muted);
                job.wrap = egui::text::TextWrapping::truncate_at_width((ui.available_width() - BUTTON * 3. - 12.).max(40.));
                let galley = ui.painter().layout_job(job);
                let area = ui.max_rect();
                ui.painter().galley(egui::pos2(area.left(), area.center().y - galley.size().y / 2.), galley, pal().muted);
            });
        let row = panel.response.rect;
        self.caption_buttons(root, row, Some((row.left(), row.right() - BUTTON * 3.)));
    }
    /// A probe run of the merged row (`--probe-caption`): does what the
    /// probe asks for next.
    pub(super) fn caption_probe_frame(&mut self, ctx: &Context) {
        if self.startup.is_some() {
            return;
        }
        let Some(probe) = self.caption_probe.as_mut() else {
            return;
        };
        // The button at the left end of the top row.
        let scale = ctx.pixels_per_point();
        match probe.frame(((26. * scale) as i32, (22. * scale) as i32)) {
            crate::caption::ProbeAction::Wait => (),
            crate::caption::ProbeAction::Maximize(value) => ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(value)),
            crate::caption::ProbeAction::Fullscreen(value) => self.set_window_fullscreen(value),
            crate::caption::ProbeAction::Close => {
                self.caption_probe = None;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        ctx.request_repaint();
    }
}
