//! The map view: where the photos the filter shows were taken. Photos close
//! together share a numbered marker; clicking one selects the photo, or zooms
//! into a group. Holding Shift and dragging a box, or "Filter to this area",
//! adds a GPS rule to the filter.
//!
//! The built-in map (Natural Earth country outlines) works offline. Street
//! tiles from OpenStreetMap or satellite images from EOX are an opt-in preference.

use super::*;
use crate::filters::{Area, Rule, coordinates};
use crate::tiles::{TileKey, TileLoader, TileSource};
use crate::world::{self, MapView};

const OCEAN: Color32 = Color32::from_rgb(22, 27, 34);
const LAND: Color32 = Color32::from_rgb(47, 53, 61);
const BORDER: Color32 = Color32::from_rgb(76, 84, 96);
const MARKER_CELL: f32 = 38.;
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
}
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
        }
    }
}

/// A located photo: its place in the shown list, its world position.
struct Located {
    path: PathBuf,
    at: [f64; 2],
}

impl PhotoApp {
    /// Open the map; with an area (from a GPS rule), show that area.
    pub(super) fn open_map(&mut self, area: Option<Area>) {
        self.show_folder_view(FolderView::Map);
        if let Some(area) = area {
            self.map.pending_area = Some(area);
        }
    }

    fn located(&self) -> Vec<Located> {
        self.visible
            .iter()
            .filter_map(|path| {
                let (latitude, longitude) = coordinates(self.metadata.get(path)?)?;
                Some(Located { path: path.clone(), at: world::project(latitude, longitude) })
            })
            .collect()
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
        const CONTROLS: f64 = 56.;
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
        // Where to look: an area asked for, else all located photos (again
        // as their positions are read, until the user moves the map).
        if let Some(wanted) = self.map.pending_area.take() {
            let corner_a = world::project(wanted.north, wanted.west);
            let corner_b = world::project(wanted.south, wanted.east);
            self.map.view.fit(corner_a, corner_b, area, 17.);
            self.leave_room_for_controls(area);
            self.map.fitted = Some((self.scan_token, located.len()));
            self.map.user_moved = true;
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

        // Moving the map, zooming, and drawing a box.
        let response = ui.interact(area, Id::unique("map-canvas"), Sense::click_and_drag());
        let pointer = response.hover_pos();
        let shift = ctx.input(|i| i.modifiers.shift);
        if response.drag_started() && shift {
            self.map.box_start = response.interact_pointer_pos();
        }
        if response.dragged() {
            if self.map.box_start.is_none() {
                self.map.view.pan(ctx.input(|i| i.pointer.delta()), area);
                self.map.user_moved = true;
                ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
            }
        }
        let mut box_area = None;
        if response.drag_stopped() {
            if let (Some(start), Some(end)) = (self.map.box_start.take(), response.interact_pointer_pos()) {
                if start.distance(end) > 6. {
                    box_area = Some(self.area_between(start, end, area));
                }
            }
        }
        if response.hovered() {
            let delta = ctx.input(|i| i.smooth_scroll_delta.y);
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
        painter.rect_filled(area, 0., OCEAN);
        self.paint_land(&painter, area, &ctx);
        let online = match self.settings.preferences.map_layer.as_str() {
            "streets" => Some(TileSource::Streets),
            "satellite" => Some(TileSource::Satellite),
            _ => None,
        };
        let online_down = online.is_some_and(|source| self.paint_tiles(&painter, area, &ctx, source));
        if online.is_none() {
            for line in world::outlines(&self.map.view, area, 1.5) {
                painter.add(egui::Shape::closed_line(line, Stroke::new(0.8_f32, BORDER)));
            }
        }

        // The route: the located photos joined in the order they were taken.
        let screen: Vec<Pos2> = located.iter().map(|p| self.map.view.to_screen(p.at, area)).collect();
        if self.map.route && located.len() > 1 {
            let mut order: Vec<usize> = (0..located.len()).collect();
            let taken = |i: usize| {
                self.metadata.get(&located[i].path).and_then(|m| m.get("captured_at")).cloned().unwrap_or_default()
            };
            order.sort_by_key(|&i| taken(i));
            painter.add(egui::Shape::line(
                order.iter().map(|&i| screen[i]).collect(),
                Stroke::new(1.6_f32, translucent(213, 160, 121, 170)),
            ));
        }

        // Markers: one per group of photos close together on screen.
        let clusters = world::cluster(&screen, MARKER_CELL);
        let radius = |n: usize| if n == 1 { 6. } else { (9. + (n as f32).log2() * 2.2).min(19.) };
        let hovered = pointer.and_then(|p| {
            clusters.iter().rev().find(|c| c.at.distance(p) <= radius(c.members.len()) + 3.)
        });
        for cluster in &clusters {
            let r = radius(cluster.members.len());
            let current = cluster.members.iter().any(|&i| Some(&located[i].path) == self.current.as_ref());
            let is_hovered = hovered.is_some_and(|h| h.at == cluster.at);
            if current {
                painter.circle_stroke(cluster.at, r + 3.5, Stroke::new(2.0_f32, Color32::WHITE));
            }
            let fill = if is_hovered { Color32::from_rgb(236, 190, 156) } else { ACCENT };
            painter.circle(cluster.at, r, fill, Stroke::new(1.5_f32, Color32::from_rgb(20, 22, 26)));
            if cluster.members.len() > 1 {
                painter.text(
                    cluster.at,
                    egui::Align2::CENTER_CENTER,
                    lang::count(cluster.members.len()),
                    FontId::proportional(11.),
                    Color32::from_rgb(20, 22, 26),
                );
            }
        }
        if let Some(cluster) = hovered {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
            let members: Vec<PathBuf> = cluster.members.iter().map(|&i| located[i].path.clone()).collect();
            let thumb = self.ensure_thumb(&members[0]).zip(self.loader.thumbnail(&members[0]));
            egui::Tooltip::always_open(ctx.clone(), ui.layer_id(), Id::unique("map-marker-tip"), egui::PopupAnchor::Pointer).gap(12.).show(|ui| {
                if let Some((texture, data)) = thumb {
                    let size = egui::vec2(data.width as f32, data.height as f32);
                    let scale = (160. / size.x).min(110. / size.y);
                    ui.image((texture, size * scale));
                }
                if members.len() == 1 {
                    ui.label(RichText::new(file_name(&members[0])).strong());
                    if let Some(date) = self.metadata.get(&members[0]).and_then(|m| m.get("captured_at")) {
                        ui.label(RichText::new(crate::filters::value_label("captured_at", date)).color(MUTED));
                    }
                } else {
                    ui.label(RichText::new(tn("filter.photos", members.len())).strong());
                    ui.label(RichText::new(t("map.zoom_in")).color(MUTED));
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
                    self.select(path);
                } else {
                    self.map.view.fit(min, max, area, 18.);
                    self.leave_room_for_controls(area);
                    self.map.user_moved = true;
                }
            }
        }
        if response.double_clicked() {
            match hovered {
                Some(cluster) if cluster.members.len() == 1 => self.focus(),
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
            painter.rect_filled(rect, 0., translucent(213, 160, 121, 30));
            painter.rect_stroke(rect, 0., Stroke::new(1.2_f32, ACCENT), egui::StrokeKind::Inside);
        }

        if located.is_empty() {
            let message = if self.meta_done < self.meta_total { t("map.reading") } else { t("map.none") };
            let galley = painter.layout_no_wrap(message.to_owned(), FontId::proportional(14.), Color32::from_rgb(210, 214, 221));
            let bubble = Rect::from_center_size(area.center(), galley.size() + egui::vec2(28., 18.));
            painter.rect_filled(bubble, 8., Color32::from_black_alpha(170));
            painter.galley(bubble.center() - galley.size() / 2., galley, Color32::WHITE);
        }

        // Controls in the top-left corner, credits in the bottom-right.
        let mut choose_layer: Option<Option<TileSource>> = None;
        let mut fit = false;
        let mut view_area = false;
        egui::Area::new(Id::unique("map-controls"))
            .order(egui::Order::Middle)
            .fixed_pos(area.min + egui::vec2(12., 12.))
            .show(&ctx, |ui| {
                egui::Frame::popup(ui.style()).corner_radius(8).inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.;
                        ui.label(
                            RichText::new(tf(
                                "map.located",
                                &[("located", &lang::count(located.len())), ("total", &lang::count(self.visible.len()))],
                            ))
                            .size(11.)
                            .color(MUTED),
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
                        if island_text(ui, "map-area", t("map.filter_area"), 120., false)
                            .on_hover_text(t("map.filter_area_hint"))
                            .clicked()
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
                    });
                    if online_down {
                        ui.label(RichText::new(t("map.online_unavailable")).size(11.).color(MUTED));
                    }
                });
            });
        let credit = online.map_or("Natural Earth", TileSource::attribution);
        let galley = painter.layout_no_wrap(credit.to_owned(), FontId::proportional(10.), Color32::from_rgb(200, 204, 210));
        let credit_rect = Rect::from_min_size(area.max - galley.size() - egui::vec2(14., 8.), galley.size() + egui::vec2(10., 4.));
        painter.rect_filled(credit_rect, 3., Color32::from_black_alpha(150));
        painter.galley(credit_rect.min + egui::vec2(5., 2.), galley, Color32::WHITE);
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
            if ui.button(t("map.fit")).clicked() {
                self.fit_located(&self.located(), area);
                ui.close();
            }
            if ui.button(t("map.filter_area")).clicked() {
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
            let image = world::rasterize_land(&self.map.view, area, ctx.pixels_per_point(), LAND);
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
                Color32::WHITE,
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
                painter.image(texture.id(), rect, full, Color32::WHITE);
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
                    painter.image(texture.id(), rect, uv, Color32::WHITE);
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
