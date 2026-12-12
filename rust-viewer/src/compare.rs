//! Lightroom Classic's Compare view (C): the selected photo, the "Select",
//! beside a second one, the "Candidate", to choose the better of similar
//! shots. ←/→ step the candidate through the folder, ↑ makes the candidate
//! the select, ↓ swaps the two. Ratings, flags, zoom, and rotation act on the
//! active side (outlined; click a side to make it active). Zoom and position
//! are linked unless the link is switched off, as with Lightroom's Link Focus.
//!
//! The select is the app's normal current photo with its usual loading. The
//! candidate is decoded on a lane of its own, so stepping it never disturbs
//! the select.

use super::*;

/// Candidate tokens live far above the select's, so a finished decode can
/// never be taken for the other side's.
const CANDIDATE_TOKENS: u64 = 1 << 62;
/// Room under each photo for its role, name, rating, and flag.
const LABEL_HEIGHT: f32 = 30.;
const GAP: f32 = 2.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Side {
    Select,
    Candidate,
}

pub(super) struct Compare {
    pub candidate: PathBuf,
    token: u64,
    image: Option<Arc<Decoded>>,
    stage: Option<Stage>,
    texture: Option<TextureHandle>,
    pub view: View,
    pub active: Side,
    full_pending: bool,
    detail_unavailable: bool,
    error: String,
    /// Each side's photo area as painted last frame: select, candidate.
    pub photo_rects: [Rect; 2],
}

impl Compare {
    fn accepts(&self, result: &crate::loading::Completion) -> bool {
        result.token == self.token
            && result.path == self.candidate
            && !self.stage.is_some_and(|stage| stage > result.stage)
    }
}

/// Make `to` show the same zoom and the same relative position as `from`
/// (Lightroom's Link Focus). Each photo keeps its own rotation.
fn link_view(from: &View, to: &mut View, to_area: Vec2) {
    let shown = from.dimensions() * from.zoom;
    let relative = egui::vec2(
        if shown.x > 0. { from.pan.x / shown.x } else { 0. },
        if shown.y > 0. { from.pan.y / shown.y } else { 0. },
    );
    to.sizing = from.sizing;
    if from.sizing == Sizing::Manual {
        to.zoom = from.zoom;
    }
    to.update_scale(to_area);
    let target = to.dimensions() * to.zoom;
    to.pan = egui::vec2(relative.x * target.x, relative.y * target.y);
    to.clamp(to_area);
}

impl PhotoApp {
    pub(super) fn comparing(&self) -> bool {
        self.compare.is_some()
    }
    pub(super) fn compare_active(&self) -> Side {
        self.compare.as_ref().map_or(Side::Select, |c| c.active)
    }
    /// The photo that ratings, flags, the information panel, and the photo
    /// menu are about: the active side while comparing, else the selection.
    pub(super) fn review_target(&self) -> Option<PathBuf> {
        match &self.compare {
            Some(c) if c.active == Side::Candidate => Some(c.candidate.clone()),
            _ => self.current.clone(),
        }
    }
    /// The decoded photo of the side `review_target` names.
    pub(super) fn target_image(&self) -> Option<Arc<Decoded>> {
        match &self.compare {
            Some(c) if c.active == Side::Candidate => c.image.clone(),
            _ => self.image.clone(),
        }
    }
    /// The view that zoom, sizing, and rotation change.
    pub(super) fn active_view_mut(&mut self) -> &mut View {
        match self.compare.as_mut() {
            Some(c) if c.active == Side::Candidate => &mut c.view,
            _ => &mut self.view,
        }
    }
    /// Where the active side's photo is painted (the whole canvas otherwise).
    pub(super) fn active_area(&self) -> Rect {
        match &self.compare {
            Some(c) => c.photo_rects[if c.active == Side::Candidate { 1 } else { 0 }],
            None => self.canvas_rect,
        }
    }

    pub(super) fn toggle_compare(&mut self) {
        if self.comparing() {
            self.end_compare();
        } else {
            self.start_compare();
        }
    }
    /// The selected photo becomes the select, the photo after it (or before
    /// it, at the end of the folder) the candidate. With several photos
    /// selected, as in Lightroom, the candidate is the next selected one.
    pub(super) fn start_compare(&mut self) {
        let Some(current) = self.current.clone() else {
            return;
        };
        let chosen = self.selection.selected(&self.visible, Some(&current));
        let next_chosen = chosen
            .iter()
            .skip_while(|p| **p != current)
            .nth(1)
            .or_else(|| chosen.iter().find(|p| **p != current))
            .cloned();
        let Some(candidate) = next_chosen.or_else(|| self.neighbor_of(&current, &current, 1)) else {
            self.notice(t("compare.needs_two"));
            return;
        };
        self.selection.clear();
        // Compare is a view of the folder, like Lightroom's: the filmstrip
        // stays below it for choosing candidates.
        self.focused = false;
        self.slideshow = false;
        self.folder_view = FolderView::Photo;
        self.view.sizing = Sizing::Fit;
        self.view.pan = Vec2::ZERO;
        self.compare = Some(Compare {
            candidate: PathBuf::new(),
            token: CANDIDATE_TOKENS,
            image: None,
            stage: None,
            texture: None,
            view: View::default(),
            active: Side::Select,
            full_pending: false,
            detail_unavailable: false,
            error: String::new(),
            photo_rects: [Rect::NOTHING; 2],
        });
        self.set_candidate(candidate);
    }
    pub(super) fn end_compare(&mut self) {
        if self.compare.take().is_some() {
            // Comparing was done in the photo view; browsing goes on where
            // it was (the grid, perhaps).
            if !self.focused {
                self.folder_view = self.home;
            }
            self.loader.cancel_candidate();
            self.view.sizing = if self.focused || self.fullscreen { self.preferred_sizing() } else { Sizing::Fit };
            self.view.pan = Vec2::ZERO;
            self.scroll_to_current = true;
        }
    }
    /// Leave the compare view showing the active side's photo, for the photo
    /// view (E, or a double-click in the filmstrip).
    pub(super) fn end_compare_on_active(&mut self) {
        let target = self.review_target();
        self.end_compare();
        if let Some(path) = target {
            self.select(path);
        }
    }

    /// The visible photo `step` places from `from`, passing over `skip`.
    fn neighbor_of(&self, from: &Path, skip: &Path, step: isize) -> Option<PathBuf> {
        let index = self.visible.iter().position(|p| p == from)? as isize;
        let direction = step.signum();
        let mut remaining = step.abs();
        let mut at = index;
        loop {
            at += direction;
            let path = self.visible.get(usize::try_from(at).ok()?)?;
            if path != skip {
                remaining -= 1;
                if remaining == 0 {
                    return Some(path.clone());
                }
            }
        }
    }
    /// A candidate for `select`: the photo after it, else the one before it.
    fn candidate_for(&self, select: &Path) -> Option<PathBuf> {
        self.neighbor_of(select, select, 1)
            .or_else(|| self.neighbor_of(select, select, -1))
    }

    pub(super) fn set_candidate(&mut self, path: PathBuf) {
        let Some(compare) = self.compare.as_mut() else {
            return;
        };
        if compare.candidate == path && compare.image.is_some() {
            return;
        }
        let previous = std::mem::replace(&mut compare.candidate, path.clone());
        compare.token += 1;
        compare.image = None;
        compare.stage = None;
        compare.texture = None;
        compare.full_pending = false;
        compare.detail_unavailable = false;
        compare.error.clear();
        // Unlinked, a new candidate starts whole; linked, it follows the select.
        let sizing = if self.view.sizing == Sizing::Manual { Sizing::Fit } else { self.view.sizing };
        compare.view.reset([1, 1], sizing);
        let token = compare.token;
        // A candidate rated or flagged out of the filter leaves the list once
        // the candidate moves on, as a select does.
        if let Some(held) = self.fui.held.take_if(|held| *held == previous) {
            let today = crate::filters::today();
            if !self.filter.matches(&self.photo(&held), &today) {
                self.visible.retain(|p| *p != held);
                self.positions_rev += 1;
            }
        }
        let cached = self.loader.cached(&path);
        let stages: &[Stage] = match &cached {
            None => &[Stage::Thumbnail, Stage::Preview],
            Some((Stage::Preview, data)) if self.loader.is_ready(data) => &[],
            Some(_) => &[Stage::Preview],
        };
        self.loader.request_candidate(&path, token, stages);
        if let Some((stage, data)) = cached {
            self.display_candidate(stage, data);
        }
        self.boost_neighbors();
        self.ctx.request_repaint();
    }
    fn display_candidate(&mut self, stage: Stage, data: Arc<Decoded>) {
        let Some(compare) = self.compare.as_mut() else {
            return;
        };
        if compare.stage.is_some_and(|s| s > stage) {
            return;
        }
        compare.view.original = data.original_size;
        compare.texture = Some(self.ctx.load_texture(
            "compare-candidate",
            color_image(&data.pixels, data.width, data.height),
            TextureOptions::LINEAR,
        ));
        compare.stage = Some(stage);
        compare.full_pending = false;
        compare.image = Some(data);
    }
    /// Take a finished decode that belongs to the candidate. Returns it back
    /// when it is the select's (or nobody's).
    pub(super) fn candidate_completion(
        &mut self,
        result: crate::loading::Completion,
    ) -> Option<crate::loading::Completion> {
        if !self.compare.as_ref().is_some_and(|c| c.accepts(&result)) {
            return Some(result);
        }
        match result.result {
            Ok(data) => self.display_candidate(result.stage, data),
            Err(error) => {
                if let Some(compare) = self.compare.as_mut() {
                    if result.stage != Stage::Thumbnail {
                        compare.full_pending = false;
                        if result.stage == Stage::Full {
                            compare.detail_unavailable = true;
                        }
                        if compare.image.is_none() {
                            compare.error = error;
                        }
                    }
                }
            }
        }
        None
    }
    /// Once a frame: keep the pair valid while the folder or the filter
    /// changes, and fetch full detail when the candidate is zoomed in.
    pub(super) fn compare_poll(&mut self) {
        let Some(compare) = &self.compare else {
            return;
        };
        let Some(current) = self.current.clone() else {
            self.end_compare();
            return;
        };
        if compare.candidate == current || !self.visible.contains(&compare.candidate) {
            match self.candidate_for(&current) {
                Some(path) => self.set_candidate(path),
                None => {
                    self.end_compare();
                    return;
                }
            }
        }
        let pixels_per_point = self.ctx.pixels_per_point();
        let Some(compare) = self.compare.as_mut() else {
            return;
        };
        if let Some(data) = compare.image.clone() {
            if compare.stage != Some(Stage::Thumbnail)
                && data.preview
                && !compare.full_pending
                && !compare.detail_unavailable
                && compare.view.zoom * data.original_size[0] as f32 * pixels_per_point
                    > data.width as f32 * 1.15
            {
                compare.full_pending = true;
                self.loader
                    .request_candidate(&compare.candidate, compare.token, &[Stage::Full]);
            }
        }
    }

    /// ←/→: the next or previous candidate. The select stays.
    pub(super) fn step_candidate(&mut self, step: isize) {
        let (Some(compare), Some(current)) = (&self.compare, &self.current) else {
            return;
        };
        if let Some(path) = self.neighbor_of(&compare.candidate, current, step) {
            self.last_step = step;
            self.set_candidate(path);
        }
    }
    /// Home/End while comparing: the first or last photo that is not the select.
    pub(super) fn candidate_at_end(&mut self, last: bool) {
        let Some(current) = self.current.clone() else {
            return;
        };
        let mut photos = self.visible.iter().filter(|p| **p != current);
        let found = if last { photos.next_back() } else { photos.next() }.cloned();
        if let Some(path) = found {
            self.set_candidate(path);
        }
    }
    /// ↓: the select and the candidate change places, each keeping its zoom
    /// and rotation; the active side stays where it is.
    pub(super) fn swap_compare(&mut self) {
        let (Some(compare), Some(current)) = (self.compare.as_mut(), self.current.clone()) else {
            return;
        };
        let candidate = compare.candidate.clone();
        let candidate_view = std::mem::take(&mut compare.view);
        let select_view = std::mem::take(&mut self.view);
        // The select's former photo is shown at once on the candidate side.
        compare.candidate = current.clone();
        compare.token += 1;
        compare.image = self.image.clone();
        compare.stage = self.stage.filter(|s| *s != Stage::Full);
        compare.texture = self.texture.clone();
        compare.full_pending = false;
        compare.detail_unavailable = false;
        compare.error.clear();
        compare.view = select_view;
        let token = compare.token;
        if compare.stage != Some(Stage::Preview) {
            self.loader.request_candidate(&current, token, &[Stage::Preview]);
        }
        self.select(candidate);
        self.view = candidate_view;
    }
    /// ↑ (Lightroom's Make Select): the candidate becomes the select, and the
    /// photo after it the new candidate. The old select is passed over, so
    /// this never just swaps the two: at the end of the folder the photo
    /// before the candidate is taken, and only with two photos is the old
    /// select the one left.
    pub(super) fn make_select(&mut self) {
        let Some(compare) = &self.compare else {
            return;
        };
        let candidate = compare.candidate.clone();
        let framing = (compare.view.sizing, compare.view.zoom, compare.view.pan, compare.view.quarter_turns);
        let old_select = self.current.clone().unwrap_or_default();
        let next = self
            .neighbor_of(&candidate, &old_select, 1)
            .or_else(|| self.neighbor_of(&candidate, &old_select, -1))
            .or_else(|| self.current.clone());
        self.select(candidate);
        (self.view.sizing, self.view.zoom, self.view.pan, self.view.quarter_turns) = framing;
        if let Some(next) = next {
            self.set_candidate(next);
        }
        if let Some(compare) = self.compare.as_mut() {
            compare.active = Side::Select;
        }
    }
    pub(super) fn toggle_compare_link(&mut self) {
        self.compare_linked = !self.compare_linked;
    }
    /// A photo clicked in the filmstrip replaces the active side's photo.
    /// Clicking the other side's photo makes that side active: the outline
    /// moves and the photos stay where they are (Down swaps them).
    pub(super) fn compare_pick(&mut self, path: PathBuf) {
        let Some(compare) = self.compare.as_mut() else {
            return;
        };
        let (other, other_side) = match compare.active {
            Side::Select => (Some(&compare.candidate), Side::Candidate),
            Side::Candidate => (self.current.as_ref(), Side::Select),
        };
        if other == Some(&path) {
            compare.active = other_side;
        } else if compare.active == Side::Candidate {
            self.set_candidate(path);
        } else {
            self.select(path);
        }
    }

    /// The two photos side by side, each with its label underneath.
    pub(super) fn compare_canvas(&mut self, ui: &mut egui::Ui, area: Rect) {
        let ctx = ui.ctx().clone();
        let middle = area.center().x;
        let panes = [
            Rect::from_min_max(area.min, egui::pos2(middle - GAP / 2., area.max.y)),
            Rect::from_min_max(egui::pos2(middle + GAP / 2., area.min.y), area.max),
        ];
        ui.painter()
            .rect_filled(Rect::from_x_y_ranges(middle - GAP / 2.0..=middle + GAP / 2., area.y_range()), 0., pal().well);
        let photo_rects = panes.map(|pane| {
            Rect::from_min_max(pane.min, egui::pos2(pane.max.x, pane.max.y - LABEL_HEIGHT))
        });
        let linked = self.compare_linked;
        let Some(compare) = self.compare.as_mut() else {
            return;
        };
        compare.photo_rects = photo_rects;
        // The active side leads; with the link on, the other follows it.
        self.view.update_scale(photo_rects[0].size());
        compare.view.update_scale(photo_rects[1].size());
        if linked && compare.image.is_some() && self.image.is_some() {
            match compare.active {
                Side::Select => link_view(&self.view, &mut compare.view, photo_rects[1].size()),
                Side::Candidate => link_view(&compare.view, &mut self.view, photo_rects[0].size()),
            }
        }
        let active = compare.active;
        let zoom = zoom_delta(&ctx, self.wheel_in_lines);
        let mut activate = None;
        let mut double_click = None;
        for (index, side) in [Side::Select, Side::Candidate].into_iter().enumerate() {
            let rect = photo_rects[index];
            let response = ui.interact(rect, Id::unique(("compare-pane", index)), Sense::click_and_drag());
            if response.clicked() || response.drag_started() || response.secondary_clicked() {
                activate = Some(side);
            }
            let compare = self.compare.as_mut().unwrap();
            let (view, texture, waiting, error) = match side {
                Side::Select => (
                    &mut self.view,
                    self.texture.as_ref().map(TextureHandle::id),
                    self.full_pending,
                    &self.error,
                ),
                Side::Candidate => (
                    &mut compare.view,
                    compare.texture.as_ref().map(TextureHandle::id),
                    compare.full_pending,
                    &compare.error,
                ),
            };
            if response.dragged() {
                view.pan += ctx.input(|i| i.pointer.delta());
                view.clamp(rect.size());
                ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
            }
            if response.hovered() {
                let delta = zoom;
                if delta.abs() > 0.1 {
                    let pointer = ctx.input(|i| i.pointer.hover_pos()).unwrap_or(rect.center());
                    view.set_zoom(view.zoom * (delta * 0.002).exp(), rect, pointer);
                    activate = Some(side);
                }
            }
            match texture {
                Some(texture) => {
                    paint_photo(ui.painter(), texture, rect, view);
                    if waiting {
                        let label = Rect::from_min_size(rect.min + egui::vec2(12., 12.), egui::vec2(114., 26.));
                        ui.painter().rect_filled(label, 4., theme::label_scrim());
                        ui.painter().text(
                            label.center(),
                            egui::Align2::CENTER_CENTER,
                            t("canvas.loading_detail"),
                            FontId::proportional(theme::TINY),
                            theme::label_text(),
                        );
                    }
                }
                None => {
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        if error.is_empty() { t("canvas.loading") } else { error.as_str() },
                        FontId::proportional(14.),
                        pal().muted,
                    );
                }
            }
            if response.double_clicked() {
                let pointer = ctx.input(|i| i.pointer.interact_pos()).unwrap_or(rect.center());
                double_click = Some((side, rect, pointer));
            }
            response.context_menu(|ui| {
                ui.set_min_width(250.);
                self.shown_photo_menu(ui)
            });
            let path = match side {
                Side::Select => self.current.clone(),
                Side::Candidate => self.compare.as_ref().map(|c| c.candidate.clone()),
            };
            self.compare_label(ui, panes[index], side, path.as_deref(), side == active);
        }
        if self.texture.is_some() && self.first_painted.is_none() {
            self.first_painted = Some(self.current_started.elapsed().as_secs_f64() * 1000.);
        }
        if let (Some(side), Some(compare)) = (activate, self.compare.as_mut()) {
            compare.active = side;
        }
        if let Some((side, rect, pointer)) = double_click {
            if let Some(compare) = self.compare.as_mut() {
                compare.active = side;
            }
            self.toggle_zoom_at(rect, pointer);
        }
        // The active side is outlined, as in Lightroom.
        let index = if self.compare_active() == Side::Candidate { 1 } else { 0 };
        ui.painter().rect_stroke(
            panes[index].shrink(1.),
            0.,
            Stroke::new(1.5_f32, pal().accent),
            egui::StrokeKind::Inside,
        );
    }
    /// "Select · name   ★★★   flag" under a photo.
    fn compare_label(&self, ui: &egui::Ui, pane: Rect, side: Side, path: Option<&Path>, active: bool) {
        let strip = Rect::from_min_max(egui::pos2(pane.min.x, pane.max.y - LABEL_HEIGHT), pane.max);
        let painter = ui.painter();
        painter.rect_filled(strip, 0., pal().window);
        let role = match side {
            Side::Select => t("compare.select"),
            Side::Candidate => t("compare.candidate"),
        };
        let y = strip.center().y;
        let role_rect = painter.text(
            egui::pos2(strip.left() + 12., y),
            egui::Align2::LEFT_CENTER,
            role,
            FontId::proportional(12.),
            if active { pal().accent } else { pal().text },
        );
        let Some(path) = path else {
            return;
        };
        // Stars and flag on the right; the name takes the room between.
        let rating = self.reviews.rating(path);
        let flag = self.reviews.flag(path);
        let mut x = strip.right() - 14.;
        if flag != "none" {
            paint_flag(
                painter,
                egui::pos2(x - 4., y),
                flag,
                11.,
                if flag == "pick" { pal().pick } else { pal().reject },
            );
            x -= 22.;
        }
        for star in (0..5).rev() {
            let center = egui::pos2(x - 5., y);
            if star < rating {
                paint_star(painter, center, 5., pal().accent);
            } else {
                painter.circle_filled(center, 1.2, pal().faint);
            }
            x -= 13.;
        }
        let name_left = role_rect.right() + 10.;
        let room = (x - 12. - name_left).max(0.);
        let mut job = egui::text::LayoutJob::simple_singleline(file_name(path), FontId::proportional(theme::TINY), pal().muted);
        job.wrap = egui::text::TextWrapping::truncate_at_width(room);
        let galley = painter.layout_job(job);
        painter.galley(egui::pos2(name_left, y - galley.size().y / 2.), galley, pal().muted);
    }

    /// Compare's controls in the folder toolbar, after the Compare button:
    /// swap, make select, and the zoom link.
    pub(super) fn compare_controls(&mut self, ui: &mut egui::Ui) {
        if island_icon(
            ui,
            "bar-compare-swap",
            IslandIcon::Swap,
            &self.hint(t("command.compare-swap"), Command::CompareSwap),
            true,
            false,
        )
        .clicked()
        {
            self.swap_compare();
        }
        if island_icon(
            ui,
            "bar-compare-make-select",
            IslandIcon::MakeSelect,
            &self.hint(t("command.compare-make-select"), Command::CompareMakeSelect),
            true,
            false,
        )
        .clicked()
        {
            self.make_select();
        }
        let linked = self.compare_linked;
        if island_icon(
            ui,
            "bar-compare-link",
            IslandIcon::Link(linked),
            if linked { t("compare.unlink") } else { t("compare.link") },
            true,
            linked,
        )
        .clicked()
        {
            self.toggle_compare_link();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linked_view_keeps_the_same_zoom_and_relative_position() {
        let mut from = View::default();
        from.reset([6000, 4000], Sizing::Manual);
        from.zoom = 0.5;
        from.pan = egui::vec2(300., -100.);
        let mut to = View::default();
        to.reset([3000, 2000], Sizing::Fit);
        link_view(&from, &mut to, egui::vec2(800., 600.));
        assert_eq!(to.sizing, Sizing::Manual);
        assert_eq!(to.zoom, 0.5);
        // The same point of the photo stays under the pane's centre.
        assert!((to.pan.x - 150.).abs() < 0.01 && (to.pan.y + 50.).abs() < 0.01);
    }

    #[test]
    fn linked_fit_follows_fit() {
        let mut from = View::default();
        from.reset([6000, 4000], Sizing::Fit);
        from.update_scale(egui::vec2(800., 600.));
        let mut to = View::default();
        to.reset([4000, 6000], Sizing::Manual);
        to.zoom = 3.;
        link_view(&from, &mut to, egui::vec2(800., 600.));
        assert_eq!(to.sizing, Sizing::Fit);
        assert_eq!(to.pan, Vec2::ZERO);
        assert_eq!(to.zoom, to.fit_scale(egui::vec2(800., 600.)));
    }
}

#[cfg(test)]
impl PhotoApp {
    /// Show `data` as the candidate, as a finished decode would.
    pub(super) fn display_candidate_for_test(&mut self, data: Arc<Decoded>) {
        self.display_candidate(Stage::Preview, data);
    }
}
