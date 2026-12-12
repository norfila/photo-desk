//! The map view: where the photos the filter shows were taken. Photos close
//! together share a numbered marker; clicking one selects the photo, or zooms
//! into a group. Holding Shift and dragging a box, or "Filter to this area",
//! adds a GPS rule to the filter.
//!
//! Photos are placed here too (see `place.rs`): dragged from the filmstrip
//! onto the map, or dragged on the map to another place. What is placed
//! waits, in another colour, for Apply.
//!
//! The built-in map (Natural Earth country outlines) works offline. Street
//! tiles from OpenStreetMap or satellite images from EOX are an opt-in preference.

use super::*;
use crate::filters::{Area, Rule};
use crate::gps::Position;
use crate::tiles::{TileKey, TileLoader, TileSource};
use crate::world::{self, MapView};
use std::rc::Rc;

const MARKER_CELL: f32 = 44.;
/// A marker that shows its photo: the side of its square, and how many
/// markers in view may be drawn this way before they become dots.
const PHOTO_MARKER: f32 = 36.;
const PHOTO_MARKERS: usize = 60;
/// Online map tiles kept on the graphics card.
const TILE_TEXTURES: usize = 256;

pub(super) struct MapUi {
    pub view: MapView,
    /// The folder (scan) the view was fitted to, and how many located photos
    /// it showed then; it refits as metadata arrives until the user moves.
    pub fitted: Option<(u64, usize)>,
    user_moved: bool,
    /// The rendered land and the view and canvas it was rendered for.
    land: Option<(MapView, Rect, TextureHandle)>,
    last_view: Option<MapView>,
    changed_at: Instant,
    box_start: Option<Pos2>,
    pub route: bool,
    /// Where to look once the map opens (from a GPS rule's editor).
    pending_area: Option<Area>,
    tiles: Option<TileLoader>,
    tile_textures: HashMap<TileKey, TextureHandle>,
    tile_order: VecDeque<TileKey>,
    tile_failed: HashMap<TileKey, Instant>,
    /// The photos of the marker being dragged to another place.
    dragging: Option<Vec<PathBuf>>,
    /// Where the map was right-clicked, and the photos of the marker there.
    menu: Option<(Pos2, Vec<PathBuf>)>,
    /// The shown photo the map last made sure is in view.
    followed: Option<PathBuf>,
    /// The located photos, and what they were worked out from.
    located: Option<(LocatedKey, Rc<Vec<Located>>)>,
}
/// What the located photos depend on: the folder, a count of the changes to
/// positions and to what is shown, and how many photos, read files and
/// waiting changes there are.
type LocatedKey = (u64, u64, usize, usize, usize, bool);
impl Default for MapUi {
    fn default() -> Self {
        Self {
            view: MapView::default(),
            fitted: None,
            user_moved: false,
            land: None,
            last_view: None,
            changed_at: Instant::now(),
            box_start: None,
            route: false,
            pending_area: None,
            tiles: None,
            tile_textures: HashMap::new(),
            tile_order: VecDeque::new(),
            tile_failed: HashMap::new(),
            dragging: None,
            menu: None,
            followed: None,
            located: None,
        }
    }
}

/// A located photo: its place in the shown list, its world position, and
/// whether that position waits to be written.
struct Located {
    path: PathBuf,
    at: [f64; 2],
    waits: bool,
}

/// How a marker is drawn and hit: a photo's square or a dot.
fn marker_radius(photos: usize, pictures: bool) -> f32 {
    if pictures {
        PHOTO_MARKER / 2.
    } else if photos == 1 {
        6.
    } else {
        (9. + (photos as f32).log2() * 2.2).min(19.)
    }
}
fn marker_holds(cluster: &world::Cluster, pictures: bool, pointer: Pos2) -> bool {
    let reach = marker_radius(cluster.members.len(), pictures) + 3.;
    if pictures {
        Rect::from_center_size(cluster.at, Vec2::splat(reach * 2.)).contains(pointer)
    } else {
        cluster.at.distance(pointer) <= reach
    }
}

impl PhotoApp {
    /// Open the map; with an area (from a GPS rule), show that area.
    pub(super) fn open_map(&mut self, area: Option<Area>) {
        self.show_folder_view(FolderView::Map);
        if let Some(area) = area {
            self.map.pending_area = Some(area);
        }
    }

    /// The map looks at all its photos again, as when it opens.
    pub(super) fn map_refit(&mut self) {
        self.map.fitted = None;
        self.map.user_moved = false;
        self.positions_rev += 1;
    }
    /// The photos that have a position: of those the filter shows, or of
    /// the location editor's list. Worked out again only when something
    /// they depend on changed, since a folder with its subfolders can hold
    /// many thousands and the map is drawn many times a second.
    fn located(&mut self) -> Rc<Vec<Located>> {
        let editing = self.location_editing();
        let list = match &self.place.editor {
            Some(editor) if editing => &editor.photos,
            _ => &self.visible,
        };
        let key = (self.scan_token, self.positions_rev, list.len(), self.metadata.len(), self.place.pending.len(), editing);
        if let Some((known, located)) = &self.map.located {
            if *known == key {
                return located.clone();
            }
        }
        let located: Vec<Located> = list
            .iter()
            .filter_map(|path| {
                let position = self.position_of(path)?;
                Some(Located {
                    path: path.clone(),
                    at: world::project(position.latitude(), position.longitude()),
                    waits: self.place.pending.contains_key(path),
                })
            })
            .collect();
        let located = Rc::new(located);
        self.map.located = Some((key, located.clone()));
        located
    }
    /// The markers for the view as it is: where each located photo is on
    /// screen, the groups, and whether they show their photos (few enough
    /// in view) or are dots.
    fn markers(&self, located: &[Located], area: Rect) -> (Vec<Pos2>, Vec<world::Cluster>, bool) {
        let screen: Vec<Pos2> = located.iter().map(|p| self.map.view.to_screen(p.at, area)).collect();
        let clusters = world::cluster(&screen, MARKER_CELL);
        let in_view = clusters.iter().filter(|cluster| area.expand(PHOTO_MARKER).contains(cluster.at)).count();
        (screen, clusters, in_view <= PHOTO_MARKERS)
    }
    /// The place on Earth under a point of the map.
    fn position_at(&self, pointer: Pos2, area: Rect) -> Option<Position> {
        let (latitude, longitude) = world::unproject(self.map.view.to_world(pointer, area));
        // To the six decimals (a decimetre) positions are shown and copied with.
        let shown = |degrees: f64| (degrees * 1e6).round() / 1e6;
        Position::new(shown(latitude), shown(longitude))
    }
    /// Photos let go on the map: that is their place, until Apply or Discard.
    pub(super) fn drop_on_map(&mut self, photos: &[PathBuf], pointer: Pos2, area: Rect) -> usize {
        let Some(position) = self.position_at(pointer, area) else {
            return 0;
        };
        // The map stays where it is instead of fitting to the new marker.
        self.map.user_moved = true;
        self.place(photos, Some(position))
    }
    /// What is being dragged, drawn at the pointer above everything: the
    /// first photo and, for several, how many.
    fn paint_dragged(&mut self, ctx: &Context, pointer: Pos2, photos: &[PathBuf]) {
        let Some(first) = photos.first() else {
            return;
        };
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::unique("map-dragged")));
        self.paint_photo_marker(&painter, pointer, first, photos.len(), theme::MARKER_PENDING, false);
    }
    /// A marker that shows its photo: the photo cut square in a frame, and
    /// for a group its count in the corner.
    fn paint_photo_marker(&mut self, painter: &egui::Painter, at: Pos2, photo: &Path, count: usize, frame: Color32, current: bool) {
        let rect = Rect::from_center_size(at, Vec2::splat(PHOTO_MARKER));
        if current {
            // White with a dark edge: seen on dark and on light land alike.
            painter.rect_stroke(rect.expand(6.), 8., Stroke::new(1.0_f32, theme::MARKER_OUTLINE), egui::StrokeKind::Outside);
            painter.rect_stroke(rect.expand(4.), 6., Stroke::new(2.0_f32, theme::MARKER_RING), egui::StrokeKind::Outside);
        }
        painter.rect(rect.expand(2.), 4., frame, Stroke::new(1.0_f32, theme::MARKER_OUTLINE), egui::StrokeKind::Outside);
        painter.rect_filled(rect, 2., theme::MARKER_OUTLINE);
        if let Some((texture, size)) = self.ensure_thumb(photo) {
            // The middle of the photo, as wide as it is high.
            let (width, height) = (size.x.max(1.), size.y.max(1.));
            let cut = egui::vec2((1. - height / width).max(0.) / 2., (1. - width / height).max(0.) / 2.);
            let uv = Rect::from_min_max(Pos2::ZERO + cut, egui::pos2(1., 1.) - cut);
            painter.image(texture, rect, uv, theme::NO_TINT);
        }
        if count > 1 {
            let text = lang::count(count);
            let galley = painter.layout_no_wrap(text, FontId::proportional(theme::TINY), theme::MARKER_OUTLINE);
            let size = egui::vec2((galley.size().x + 8.).max(16.), 16.);
            let badge = Rect::from_center_size(rect.right_top() + egui::vec2(-2., 2.), size);
            painter.rect(badge, 8., frame, Stroke::new(1.0_f32, theme::MARKER_OUTLINE), egui::StrokeKind::Outside);
            painter.galley(badge.center() - galley.size() / 2., galley, theme::MARKER_OUTLINE);
        }
    }

    fn fit_located(&mut self, located: &[Located], rect: Rect) {
        if located.is_empty() {
            self.map.view = MapView::default();
            self.map.view.clamp(rect);
            return;
        }
        let mut min = [f64::MAX; 2];
        let mut max = [f64::MIN; 2];
        for photo in located {
            for i in 0..2 {
                min[i] = min[i].min(photo.at[i]);
                max[i] = max[i].max(photo.at[i]);
            }
        }
        self.map.view.fit(min, max, rect, 15.);
        self.leave_room_for_controls(rect);
    }
    /// Fitting centres on the photos; move them below the controls' strip.
    fn leave_room_for_controls(&mut self, rect: Rect) {
        const CONTROLS: f64 = 84.;
        let view = &mut self.map.view;
        view.scale *= (f64::from(rect.height()) - CONTROLS) / f64::from(rect.height());
        view.center[1] -= CONTROLS / 2. / view.scale;
        view.clamp(rect);
    }

    /// Narrow the filter to photos taken inside `area`, replacing an earlier area.
    fn filter_to_area(&mut self, area: Area) {
        let mut filter = self.filter.clone();
        filter.enabled = true;
        filter.rules.retain(|r| r.field != "location");
        let rule = Rule::new("location", "within", area.values());
        let describe = rule.describe();
        filter.rules.push(rule);
        self.set_filter(filter);
        self.map.user_moved = true;
        self.notice(tf("stats.filtered", &[("rule", &describe), ("count", &self.count_text())]));
    }
    /// Show only the photos that have no position yet (a rule of the
    /// filter, so the filter bar shows it too), or all again.
    pub(super) fn show_unplaced(&mut self, only: bool) {
        let mut filter = self.filter.clone();
        filter.rules.retain(|rule| rule.field != "location");
        if only {
            filter.enabled = true;
            filter.rules.push(Rule::new("location", "empty", vec![]));
        }
        self.set_filter(filter);
        self.map.user_moved = true;
    }
    fn area_between(&self, a: Pos2, b: Pos2, rect: Rect) -> Area {
        let (lat_a, lon_a) = world::unproject(self.map.view.to_world(a, rect));
        let (lat_b, lon_b) = world::unproject(self.map.view.to_world(b, rect));
        Area {
            south: lat_a.min(lat_b).max(-90.),
            north: lat_a.max(lat_b).min(90.),
            west: lon_a.min(lon_b).max(-180.),
            east: lon_a.max(lon_b).min(180.),
        }
    }

    pub(super) fn map_canvas(&mut self, ui: &mut egui::Ui, area: Rect) {
        self.ensure_index();
        let ctx = ui.ctx().clone();
        let located = self.located();
        // In the location editor the map belongs to the list: its photos,
        // and its picked row in place of the shown photo.
        let editing = self.location_editing();
        let current = if editing { self.location_active().cloned() } else { self.current.clone() };
        // Where to look: an area asked for, else all located photos (again
        // as their positions are read, until the user moves the map).
        if let Some(wanted) = self.map.pending_area.take() {
            let corner_a = world::project(wanted.north, wanted.west);
            let corner_b = world::project(wanted.south, wanted.east);
            self.map.view.fit(corner_a, corner_b, area, 17.);
            self.leave_room_for_controls(area);
            self.map.fitted = Some((self.scan_token, located.len()));
            self.map.user_moved = true;
            self.map.followed = self.current.clone();
        } else {
            let key = (self.scan_token, located.len());
            let new_folder = self.map.fitted.is_none_or(|(scan, _)| scan != self.scan_token);
            if new_folder {
                self.map.user_moved = false;
            }
            if self.map.fitted != Some(key) && (new_folder || !self.map.user_moved) {
                self.fit_located(&located, area);
                self.map.fitted = Some(key);
            }
        }
        self.map.view.clamp(area);
        if editing {
            // A row was picked in the list: the map goes to its place, once
            // its file is read. Asked for close up, it comes nearer.
            let known = current.as_ref().is_some_and(|path| self.row_state(path) != place_list::RowState::Reading);
            let go = self.place.editor.as_mut().filter(|_| known).and_then(|editor| editor.go.take());
            let at = located.iter().find(|photo| Some(&photo.path) == current.as_ref()).map(|photo| photo.at);
            if let (Some(close_up), Some(at)) = (go, at) {
                // Streets tell a place from close by; the built-in map
                // of countries only from further away.
                let near = if self.settings.preferences.map_layer == "builtin" { 7. } else { 15. };
                if close_up && self.map.view.level() < near - 2. {
                    self.map.view.fit(at, at, area, near);
                }
                self.map.view.center = at;
                self.map.view.clamp(area);
                self.map.user_moved = true;
            }
            self.map.followed = None;
        } else if self.map.followed != self.current {
            self.map.followed = self.current.clone();
            let at = located.iter().find(|photo| Some(&photo.path) == self.current.as_ref()).map(|photo| photo.at);
            if let Some(at) = at {
                if !area.shrink(24.).contains(self.map.view.to_screen(at, area)) {
                    self.map.view.center = at;
                    self.map.view.clamp(area);
                    self.map.user_moved = true;
                }
            }
        }

        // Moving the map, zooming, drawing a box, and dragging a marker.
        let response = ui.interact(area, Id::unique("map-canvas"), Sense::click_and_drag());
        let pointer = response.hover_pos();
        let shift = ctx.input(|i| i.modifiers.shift);
        if response.drag_started() && shift && !editing {
            self.map.box_start = response.interact_pointer_pos();
        } else if response.drag_started_by(egui::PointerButton::Primary) {
            // The marker the button went down on, not where the pointer is by now.
            let (_, clusters, pictures) = self.markers(&located, area);
            let pressed = ctx.input(|i| i.pointer.press_origin());
            let marker = pressed.and_then(|at| clusters.iter().rev().find(|cluster| marker_holds(cluster, pictures, at)));
            self.map.dragging = marker.map(|cluster| cluster.members.iter().map(|&i| located[i].path.clone()).collect());
        }
        if response.dragged() {
            if self.map.box_start.is_none() && self.map.dragging.is_none() {
                self.map.view.pan(ctx.input(|i| i.pointer.delta()), area);
                self.map.user_moved = true;
            }
            if self.map.box_start.is_none() {
                ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
            }
        }
        let mut box_area = None;
        if response.drag_stopped() {
            let end = response.interact_pointer_pos();
            if let Some(photos) = self.map.dragging.take() {
                if let Some(end) = end.filter(|end| area.contains(*end)) {
                    self.drop_on_map(&photos, end, area);
                }
            } else if let (Some(start), Some(end)) = (self.map.box_start.take(), end) {
                if start.distance(end) > 6. {
                    box_area = Some(self.area_between(start, end, area));
                }
            }
        }
        // Photos dragged from the filmstrip land where the button is let go.
        let carried = self.place.dragged.clone().or(self.map.dragging.clone());
        let over = ctx.input(|i| i.pointer.latest_pos());
        if let (Some(photos), Some(over)) = (&self.place.dragged, over) {
            if area.contains(over) && ctx.input(|i| i.pointer.any_released()) {
                let photos = photos.clone();
                self.place.dragged = None;
                self.drop_on_map(&photos, over, area);
            }
        }
        // What changed above shows in this frame.
        let located = if response.drag_stopped() || ctx.input(|i| i.pointer.any_released()) { self.located() } else { located };
        if response.hovered() {
            let delta = zoom_delta(&ctx, self.wheel_in_lines);
            if delta.abs() > 0.1 {
                let anchor = pointer.unwrap_or(area.center());
                self.map.view.zoom_at(f64::from(delta * 0.0025).exp(), anchor, area);
                self.map.user_moved = true;
            }
        }
        if self.map.last_view != Some(self.map.view) {
            self.map.last_view = Some(self.map.view);
            self.map.changed_at = Instant::now();
        }

        let painter = ui.painter_at(area);
        painter.rect_filled(area, 0., pal().map_ocean);
        self.paint_land(&painter, area, &ctx);
        let online = match self.settings.preferences.map_layer.as_str() {
            "streets" => Some(TileSource::Streets),
            "satellite" => Some(TileSource::Satellite),
            _ => None,
        };
        let online_down = online.is_some_and(|source| self.paint_tiles(&painter, area, &ctx, source));
        if online.is_none() {
            for line in world::outlines(&self.map.view, area, 1.5) {
                painter.add(egui::Shape::closed_line(line, Stroke::new(0.8_f32, pal().map_border)));
            }
        }

        // The route: the located photos joined in the order they were taken.
        let (screen, clusters, pictures) = self.markers(&located, area);
        if self.map.route && located.len() > 1 {
            let mut order: Vec<usize> = (0..located.len()).collect();
            let taken = |i: usize| {
                self.metadata.get(&located[i].path).and_then(|m| m.get("captured_at")).cloned().unwrap_or_default()
            };
            order.sort_by_key(|&i| taken(i));
            painter.add(egui::Shape::line(
                order.iter().map(|&i| screen[i]).collect(),
                Stroke::new(1.6_f32, theme::route()),
            ));
        }

        // Markers: one per group of photos close together on screen. With
        // few in view each shows its (first) photo; many are dots.
        let hovered = pointer
            .filter(|_| carried.is_none())
            .and_then(|p| clusters.iter().rev().find(|cluster| marker_holds(cluster, pictures, p)));
        for cluster in &clusters {
            if !area.expand(PHOTO_MARKER).contains(cluster.at) {
                continue;
            }
            let photos = cluster.members.len();
            let shown = cluster.members.iter().any(|&i| Some(&located[i].path) == current.as_ref());
            let is_hovered = hovered.is_some_and(|h| h.at == cluster.at);
            // A position that waits for Apply has its own colour.
            let fill = if cluster.members.iter().any(|&i| located[i].waits) {
                theme::MARKER_PENDING
            } else if is_hovered {
                theme::MARKER_HOVER
            } else {
                theme::MARKER
            };
            // The marker being dragged is drawn at the pointer instead.
            let lifted = self.map.dragging.as_ref().is_some_and(|dragged| dragged.contains(&located[cluster.members[0]].path));
            if lifted {
                continue;
            }
            if pictures {
                let first = cluster.members.iter().find(|&&i| Some(&located[i].path) == current.as_ref()).unwrap_or(&cluster.members[0]);
                self.paint_photo_marker(&painter, cluster.at, &located[*first].path, photos, fill, shown);
                continue;
            }
            let r = marker_radius(photos, false);
            if shown {
                painter.circle_stroke(cluster.at, r + 3.5, Stroke::new(2.0_f32, theme::MARKER_RING));
            }
            painter.circle(cluster.at, r, fill, Stroke::new(1.5_f32, theme::MARKER_OUTLINE));
            if photos > 1 {
                painter.text(
                    cluster.at,
                    egui::Align2::CENTER_CENTER,
                    lang::count(photos),
                    FontId::proportional(theme::TINY),
                    theme::MARKER_OUTLINE,
                );
            }
        }
        if let (Some(photos), Some(over)) = (&carried, over) {
            self.paint_dragged(&ctx, over, photos);
            ctx.request_repaint();
        }
        if response.secondary_clicked() {
            let photos = hovered.map(|cluster| cluster.members.iter().map(|&i| located[i].path.clone()).collect()).unwrap_or_default();
            self.map.menu = response.interact_pointer_pos().or(pointer).map(|at| (at, photos));
        }
        if let Some(cluster) = hovered {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
            let members: Vec<PathBuf> = cluster.members.iter().map(|&i| located[i].path.clone()).collect();
            let thumb = self.ensure_thumb(&members[0]);
            egui::Tooltip::always_open(ctx.clone(), ui.layer_id(), Id::unique("map-marker-tip"), egui::PopupAnchor::Pointer).gap(12.).show(|ui| {
                if let Some((texture, size)) = thumb {
                    let scale = (160. / size.x).min(110. / size.y);
                    ui.image((texture, size * scale));
                }
                if members.len() == 1 {
                    ui.label(RichText::new(file_name(&members[0])).strong());
                    if let Some(date) = self.metadata.get(&members[0]).and_then(|m| m.get("captured_at")) {
                        ui.label(RichText::new(crate::filters::value_label("captured_at", date)).color(pal().muted));
                    }
                } else {
                    ui.label(RichText::new(tn("filter.photos", members.len())).strong());
                    ui.label(RichText::new(t("map.zoom_in")).color(pal().muted));
                }
            });
        }
        if response.clicked() {
            if let Some(cluster) = hovered {
                let members: Vec<&Located> = cluster.members.iter().map(|&i| &located[i]).collect();
                let mut min = [f64::MAX; 2];
                let mut max = [f64::MIN; 2];
                for photo in &members {
                    for i in 0..2 {
                        min[i] = min[i].min(photo.at[i]);
                        max[i] = max[i].max(photo.at[i]);
                    }
                }
                let together = (max[0] - min[0]).max(max[1] - min[1]) * self.map.view.scale < 4.;
                if members.len() == 1 || together || self.map.view.level() >= world::MAX_LEVEL - 0.5 {
                    let path = members[0].path.clone();
                    if editing {
                        self.location_pick(path);
                    } else {
                        self.select(path);
                    }
                } else {
                    self.map.view.fit(min, max, area, 18.);
                    self.leave_room_for_controls(area);
                    self.map.user_moved = true;
                }
            }
        }
        if response.double_clicked() {
            match hovered {
                Some(cluster) if cluster.members.len() == 1 => {
                    if !editing {
                        self.focus()
                    }
                }
                Some(_) => {}
                None => {
                    let anchor = pointer.unwrap_or(area.center());
                    self.map.view.zoom_at(2., anchor, area);
                    self.map.user_moved = true;
                }
            }
        }

        // The box being drawn.
        if let (Some(start), Some(now)) = (self.map.box_start, pointer.or(ctx.input(|i| i.pointer.hover_pos()))) {
            let rect = Rect::from_two_pos(start, now);
            painter.rect_filled(rect, 0., pal().accent_tint(30));
            painter.rect_stroke(rect, 0., Stroke::new(1.2_f32, pal().accent), egui::StrokeKind::Inside);
        }

        if located.is_empty() && carried.is_none() {
            let message = if self.meta_done < self.meta_total {
                t("map.reading")
            } else if editing {
                t("map.none_list")
            } else {
                t("map.none")
            };
            let galley = painter.layout_no_wrap(message.to_owned(), FontId::proportional(14.), theme::label_text());
            let bubble = Rect::from_center_size(area.center(), galley.size() + egui::vec2(28., 18.));
            painter.rect_filled(bubble, 8., theme::label_scrim());
            painter.galley(bubble.center() - galley.size() / 2., galley, theme::label_text_strong());
        }

        // Controls in the top-left corner, credits in the bottom-right.
        let mut choose_layer: Option<Option<TileSource>> = None;
        let mut fit = false;
        let mut view_area = false;
        let unplaced = self.filter.enabled && self.filter.rules.iter().any(|rule| rule.field == "location" && rule.op == "empty");
        let mut toggle_unplaced = false;
        let listed = self.place.editor.as_ref().filter(|_| editing).map_or(self.visible.len(), |editor| editor.photos.len());
        egui::Area::new(Id::unique("map-controls"))
            .order(egui::Order::Middle)
            .fixed_pos(area.min + egui::vec2(12., 12.))
            .show(&ctx, |ui| {
                egui::Frame::popup(ui.style()).corner_radius(8).inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
                    // One row, wrapping only where the map is too narrow for it.
                    ui.set_max_width((area.width() - 40.).max(240.));
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.;
                        ui.label(
                            RichText::new(tf(
                                "map.located",
                                &[("located", &lang::count(located.len())), ("total", &lang::count(listed))],
                            ))
                            .size(theme::SMALL)
                            .color(pal().muted),
                        );
                        island_separator(ui);
                        if island_text(ui, "map-fit", t("map.fit"), 80., false).on_hover_text(t("map.fit_hint")).clicked() {
                            fit = true;
                        }
                        if island_text(ui, "map-route", t("map.route"), 60., self.map.route)
                            .on_hover_text(t("map.route_hint"))
                            .clicked()
                        {
                            self.map.route = !self.map.route;
                        }
                        // The filter belongs to the folder, not to the editor's list.
                        if !editing
                            && island_text(ui, "map-area", t("map.filter_area"), 120., false).on_hover_text(t("map.filter_area_hint")).clicked()
                        {
                            view_area = true;
                        }
                        island_separator(ui);
                        // Street map or satellite; neither lit: the built-in map.
                        for (source, id, label, hint) in [
                            (TileSource::Streets, "map-streets", t("map.streets"), t("map.streets_hint")),
                            (TileSource::Satellite, "map-satellite", t("map.satellite"), t("map.satellite_hint")),
                        ] {
                            let lit = online == Some(source);
                            if island_text(ui, id, label, 80., lit).on_hover_text(hint).clicked() {
                                choose_layer = Some((!lit).then_some(source));
                            }
                        }
                        // The photos still to place (the editor's list says it
                        // there).
                        if !editing {
                            island_separator(ui);
                            if island_text(ui, "map-unplaced", t("map.unplaced"), 150., unplaced)
                                .on_hover_text(t("map.unplaced_hint"))
                                .clicked()
                            {
                                toggle_unplaced = true;
                            }
                        }
                    });
                    // What waits for Apply, on a row of its own (the editor's
                    // buttons say it there).
                    if !editing && self.positions_wait() {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.;
                            self.pending_controls(ui, "map");
                        });
                    }
                    if online_down {
                        ui.label(RichText::new(t("map.online_unavailable")).size(theme::SMALL).color(pal().muted));
                    }
                });
            });
        let credit = online.map_or("Natural Earth", TileSource::attribution);
        let galley = painter.layout_no_wrap(credit.to_owned(), FontId::proportional(theme::TINY), theme::label_text());
        let credit_rect = Rect::from_min_size(area.max - galley.size() - egui::vec2(14., 8.), galley.size() + egui::vec2(10., 4.));
        painter.rect_filled(credit_rect, 3., theme::label_scrim_soft());
        painter.galley(credit_rect.min + egui::vec2(5., 2.), galley, theme::label_text_strong());
        if let Some(source) = online {
            let link = ui.interact(credit_rect, Id::unique("map-credit"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if link.clicked() {
                let _ = webbrowser::open(source.credit_url());
            }
        }

        if let Some(chosen) = box_area {
            self.filter_to_area(chosen);
        }
        if view_area {
            self.filter_to_area(self.area_between(area.min, area.max, area));
        }
        if fit {
            self.fit_located(&located, area);
            self.map.user_moved = false;
        }
        if toggle_unplaced {
            self.show_unplaced(!unplaced);
        }
        if let Some(chosen) = choose_layer {
            self.settings.preferences.map_layer = match chosen {
                Some(TileSource::Streets) => "streets",
                Some(TileSource::Satellite) => "satellite",
                None => "builtin",
            }
            .into();
            // Back on the built-in map: the downloads stop and the tiles go.
            if chosen.is_none() {
                self.map.tiles = None;
                self.map.tile_textures.clear();
                self.map.tile_order.clear();
                self.map.tile_failed.clear();
            }
            self.save_settings();
        }
        response.context_menu(|ui| {
            ui.set_min_width(220.);
            let (at, photos) = self.map.menu.clone().unwrap_or((area.center(), Vec::new()));
            if let Some(clicked) = photos.first() {
                // A marker: its photos' coordinates.
                if let Some(ask) = self.coordinates_menu(ui, clicked, &photos) {
                    self.coordinates_asked(ask, &photos);
                }
            } else {
                // A place on the map: for the selected photos, or to copy.
                let targets = self.place_targets();
                let label = tn("map.place_here", targets.len().max(1));
                if self.menu_line(ui, Mark::Icon(IslandIcon::MapPin), &label, None, !targets.is_empty(), None) {
                    self.drop_on_map(&targets, at, area);
                    ui.close();
                }
                if self.menu_line(ui, Mark::Icon(IslandIcon::Copy), t("map.copy_place"), None, true, None) {
                    if let Some(position) = self.position_at(at, area) {
                        ui.ctx().copy_text(position.text());
                        self.notice(tf("position.copied", &[("text", &position.text())]));
                    }
                    ui.close();
                }
            }
            ui.separator();
            if self.menu_line(ui, Mark::Icon(IslandIcon::Fullscreen(false)), t("map.fit"), None, true, None) {
                let all = self.located();
                self.fit_located(&all, area);
                ui.close();
            }
            if !editing && self.menu_line(ui, Mark::Icon(IslandIcon::Filter), t("map.filter_area"), None, true, None) {
                self.filter_to_area(self.area_between(area.min, area.max, area));
                ui.close();
            }
        });
    }

    /// The built-in land, rendered for the view once it settles; while the
    /// map moves, the last rendering is moved and scaled with it.
    fn paint_land(&mut self, painter: &egui::Painter, area: Rect, ctx: &Context) {
        let moving = ctx.input(|i| i.pointer.any_down()) || self.map.changed_at.elapsed() < Duration::from_millis(120);
        let stale = match &self.map.land {
            Some((view, rect, _)) => *view != self.map.view || rect.size() != area.size() || rect.min != area.min,
            None => true,
        };
        let size_changed = self.map.land.as_ref().is_some_and(|(_, rect, _)| rect.size() != area.size());
        if stale && (!moving || self.map.land.is_none() || size_changed) {
            let image = world::rasterize_land(&self.map.view, area, ctx.pixels_per_point(), theme::NO_TINT);
            let texture = ctx.load_texture("map-land", image, TextureOptions::LINEAR);
            self.map.land = Some((self.map.view, area, texture));
        } else if stale {
            ctx.request_repaint_after(Duration::from_millis(130));
        }
        if let Some((view, rect, texture)) = &self.map.land {
            let top_left = self.map.view.to_screen(view.to_world(rect.min, *rect), area);
            let bottom_right = self.map.view.to_screen(view.to_world(rect.max, *rect), area);
            painter.image(
                texture.id(),
                Rect::from_min_max(top_left, bottom_right),
                Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.)),
                pal().map_land,
            );
        }
    }

    /// Online tiles at the view's level (at most the source's finest, shown
    /// enlarged beyond it); where one is still loading, a coarser tile
    /// already here is shown scaled up. Returns whether every tile in view
    /// failed to load (offline, or the server refuses).
    fn paint_tiles(&mut self, painter: &egui::Painter, area: Rect, ctx: &Context, source: TileSource) -> bool {
        let map = &mut self.map;
        if map.tiles.is_none() {
            let repaint = ctx.clone();
            let cache = library::local_data_dir().join("Photo viewer").join("map-tiles");
            map.tiles = Some(TileLoader::new(cache, move || repaint.request_repaint()));
        }
        if let Some(loader) = &map.tiles {
            while let Ok(fetched) = loader.results.try_recv() {
                match fetched.result {
                    Ok(image) => {
                        let size = [image.width() as usize, image.height() as usize];
                        let texture = ctx.load_texture(
                            format!("tile-{:?}-{}-{}-{}", fetched.key.source, fetched.key.level, fetched.key.x, fetched.key.y),
                            egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw()),
                            TextureOptions::LINEAR,
                        );
                        map.tile_failed.remove(&fetched.key);
                        map.tile_textures.insert(fetched.key, texture);
                        map.tile_order.retain(|k| *k != fetched.key);
                        map.tile_order.push_back(fetched.key);
                        while map.tile_order.len() > TILE_TEXTURES {
                            if let Some(old) = map.tile_order.pop_front() {
                                map.tile_textures.remove(&old);
                            }
                        }
                    }
                    Err(_) => {
                        map.tile_failed.insert(fetched.key, Instant::now());
                    }
                }
            }
        }
        let level = map.view.level().round().clamp(0., world::MAX_LEVEL) as u8;
        let level = level.min(source.max_level());
        let mut missing = Vec::new();
        let (mut shown, mut failed) = (0, 0);
        let full = Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.));
        for (x, y) in world::tiles_in_view(&map.view, area, level) {
            let key = TileKey { source, level, x, y };
            shown += 1;
            let rect = world::tile_rect(&map.view, area, level, x, y);
            if let Some(texture) = map.tile_textures.get(&key) {
                painter.image(texture.id(), rect, full, theme::NO_TINT);
                continue;
            }
            // A coarser tile, cut to this tile's part of it.
            for up in 1..=4u8 {
                if up > level {
                    break;
                }
                let parent = TileKey { source, level: level - up, x: x >> up, y: y >> up };
                if let Some(texture) = map.tile_textures.get(&parent) {
                    let n = f32::from(1u16 << up);
                    let (dx, dy) = ((x & ((1 << up) - 1)) as f32, (y & ((1 << up) - 1)) as f32);
                    let uv = Rect::from_min_size(egui::pos2(dx / n, dy / n), egui::vec2(1. / n, 1. / n));
                    painter.image(texture.id(), rect, uv, theme::NO_TINT);
                    break;
                }
            }
            let failed_recently = map.tile_failed.get(&key).is_some_and(|at| at.elapsed() < Duration::from_secs(30));
            if failed_recently {
                failed += 1;
            } else {
                missing.push(key);
            }
        }
        if let Some(loader) = &map.tiles {
            // Only once the map rests: tiles scrolled past are never fetched.
            if !ctx.input(|i| i.pointer.any_down()) {
                loader.want(missing.iter().copied());
            }
        }
        failed > 0 && failed == shown
    }
}
