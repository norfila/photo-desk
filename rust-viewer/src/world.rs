//! The map's geometry: Web Mercator projection (the same as online street
//! maps, so street tiles line up), the built-in world map from Natural Earth
//! country outlines (public domain), and grouping of nearby photos.
//!
//! The world is a unit square: x from 0 (180° W) to 1 (180° E), y from 0
//! (about 85° N) to 1 (about 85° S).

use eframe::egui::{Color32, ColorImage, Pos2, Rect, Vec2};
use std::sync::OnceLock;

static DATA: &[u8] = include_bytes!("../assets/map/world.bin");
/// Web Mercator stops here; the poles would be infinitely far away.
pub const MAX_LATITUDE: f64 = 85.051_128_78;
/// Street tiles exist down to this level (about a house per tile).
pub const MAX_LEVEL: f64 = 19.;
pub const TILE_SIZE: f64 = 256.;

/// (latitude, longitude) in degrees → world position.
pub fn project(latitude: f64, longitude: f64) -> [f64; 2] {
    let latitude = latitude.clamp(-MAX_LATITUDE, MAX_LATITUDE).to_radians();
    let x = (longitude + 180.) / 360.;
    let y = (1. - (latitude.tan() + 1. / latitude.cos()).ln() / std::f64::consts::PI) / 2.;
    [x, y]
}
/// World position → (latitude, longitude) in degrees.
pub fn unproject([x, y]: [f64; 2]) -> (f64, f64) {
    let n = std::f64::consts::PI * (1. - 2. * y);
    (n.sinh().atan().to_degrees(), x * 360. - 180.)
}

pub struct Ring {
    pub points: Vec<[f32; 2]>,
    pub min: [f32; 2],
    pub max: [f32; 2],
}

/// The country outlines, projected once.
pub fn rings() -> &'static [Ring] {
    static RINGS: OnceLock<Vec<Ring>> = OnceLock::new();
    RINGS.get_or_init(|| parse(DATA))
}
fn parse(data: &[u8]) -> Vec<Ring> {
    let mut rings = Vec::new();
    if data.get(..4) != Some(b"PVW1") {
        return rings;
    }
    let u32_at = |at: usize| data.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let i16_at = |at: usize| data.get(at..at + 2).map(|b| i16::from_le_bytes([b[0], b[1]]));
    let scale = 180. / 32767.;
    let Some(count) = u32_at(4) else {
        return rings;
    };
    let mut at = 8;
    for _ in 0..count {
        let Some(n) = u32_at(at) else { break };
        at += 4;
        let mut points = Vec::with_capacity(n as usize);
        let (mut min, mut max) = ([f32::MAX; 2], [f32::MIN; 2]);
        for _ in 0..n {
            let (Some(lon), Some(lat)) = (i16_at(at), i16_at(at + 2)) else { break };
            at += 4;
            let [x, y] = project(f64::from(lat) * scale, f64::from(lon) * scale);
            let p = [x as f32, y as f32];
            for i in 0..2 {
                min[i] = min[i].min(p[i]);
                max[i] = max[i].max(p[i]);
            }
            points.push(p);
        }
        if points.len() >= 3 {
            rings.push(Ring { points, min, max });
        }
    }
    rings
}

/// Where the map looks: the world position at the centre of the view and
/// how many screen points the whole world spans.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapView {
    pub center: [f64; 2],
    pub scale: f64,
}
impl Default for MapView {
    fn default() -> Self {
        Self { center: [0.5, 0.45], scale: 1024. }
    }
}
impl MapView {
    pub fn to_screen(&self, p: [f64; 2], rect: Rect) -> Pos2 {
        rect.center()
            + Vec2::new(((p[0] - self.center[0]) * self.scale) as f32, ((p[1] - self.center[1]) * self.scale) as f32)
    }
    pub fn to_world(&self, pos: Pos2, rect: Rect) -> [f64; 2] {
        let d = pos - rect.center();
        [self.center[0] + f64::from(d.x) / self.scale, self.center[1] + f64::from(d.y) / self.scale]
    }
    /// The zoom level street maps use: 0 shows the world in one 256-point tile.
    pub fn level(&self) -> f64 {
        (self.scale / TILE_SIZE).log2()
    }
    /// Keep the world in view: never smaller than the view's shorter side,
    /// never past street level.
    pub fn clamp(&mut self, rect: Rect) {
        let min = f64::from(rect.width().min(rect.height())).max(64.);
        self.scale = self.scale.clamp(min, TILE_SIZE * 2f64.powf(MAX_LEVEL));
        let half = [f64::from(rect.width()) / 2. / self.scale, f64::from(rect.height()) / 2. / self.scale];
        for i in 0..2 {
            self.center[i] = if half[i] >= 0.5 { 0.5 } else { self.center[i].clamp(half[i], 1. - half[i]) };
        }
    }
    pub fn zoom_at(&mut self, factor: f64, anchor: Pos2, rect: Rect) {
        let before = self.to_world(anchor, rect);
        self.scale *= factor;
        self.clamp(rect);
        let after = self.to_world(anchor, rect);
        self.center[0] += before[0] - after[0];
        self.center[1] += before[1] - after[1];
        self.clamp(rect);
    }
    pub fn pan(&mut self, delta: Vec2, rect: Rect) {
        self.center[0] -= f64::from(delta.x) / self.scale;
        self.center[1] -= f64::from(delta.y) / self.scale;
        self.clamp(rect);
    }
    /// Show `min`..`max` (world positions) with a margin, no closer than
    /// `max_level`.
    pub fn fit(&mut self, min: [f64; 2], max: [f64; 2], rect: Rect, max_level: f64) {
        let size = [(max[0] - min[0]).max(1e-9), (max[1] - min[1]).max(1e-9)];
        let room = [f64::from(rect.width()) * 0.8, f64::from(rect.height()) * 0.8];
        self.scale = (room[0] / size[0]).min(room[1] / size[1]).min(TILE_SIZE * 2f64.powf(max_level));
        self.center = [(min[0] + max[0]) / 2., (min[1] + max[1]) / 2.];
        self.clamp(rect);
    }
    /// The visible part of the world.
    pub fn bounds(&self, rect: Rect) -> ([f64; 2], [f64; 2]) {
        (self.to_world(rect.min, rect), self.to_world(rect.max, rect))
    }
}

/// The land, filled even-odd from the outlines, as an image `size` pixels
/// large for `view` at `pixels_per_point`. Four sub-rows per pixel row and
/// fractional span ends give smooth coasts.
pub fn rasterize_land(view: &MapView, rect: Rect, pixels_per_point: f32, land: Color32) -> ColorImage {
    let width = (rect.width() * pixels_per_point).ceil().max(1.) as usize;
    let height = (rect.height() * pixels_per_point).ceil().max(1.) as usize;
    let (world_min, world_max) = view.bounds(rect);
    let ppp = f64::from(pixels_per_point);
    let to_pixel = |p: [f32; 2]| -> (f64, f64) {
        let s = view.to_screen([f64::from(p[0]), f64::from(p[1])], rect) - rect.min.to_vec2();
        (f64::from(s.x) * ppp, f64::from(s.y) * ppp)
    };
    // Edges as (top y, bottom y, x at top, dx per y), sorted by top.
    let mut edges: Vec<(f64, f64, f64, f64)> = Vec::new();
    for ring in rings() {
        if f64::from(ring.max[0]) < world_min[0]
            || f64::from(ring.min[0]) > world_max[0]
            || f64::from(ring.max[1]) < world_min[1]
            || f64::from(ring.min[1]) > world_max[1]
        {
            continue;
        }
        let mut previous = to_pixel(*ring.points.last().unwrap());
        for p in &ring.points {
            let current = to_pixel(*p);
            let (a, b) = if previous.1 <= current.1 { (previous, current) } else { (current, previous) };
            if b.1 > a.1 {
                edges.push((a.1, b.1, a.0, (b.0 - a.0) / (b.1 - a.1)));
            }
            previous = current;
        }
    }
    edges.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut coverage = vec![0f32; width * height];
    let mut active: Vec<usize> = Vec::new();
    let mut next = 0;
    let mut crossings: Vec<f64> = Vec::new();
    const SUB: usize = 4;
    for row in 0..height {
        for sub in 0..SUB {
            let y = row as f64 + (sub as f64 + 0.5) / SUB as f64;
            while next < edges.len() && edges[next].0 <= y {
                active.push(next);
                next += 1;
            }
            active.retain(|&e| edges[e].1 > y);
            crossings.clear();
            crossings.extend(active.iter().filter(|&&e| edges[e].0 <= y).map(|&e| edges[e].2 + (y - edges[e].0) * edges[e].3));
            crossings.sort_by(f64::total_cmp);
            let line = &mut coverage[row * width..(row + 1) * width];
            for pair in crossings.chunks_exact(2) {
                let (from, to) = (pair[0].max(0.), pair[1].min(width as f64));
                if to <= from {
                    continue;
                }
                let weight = 1. / SUB as f32;
                let (first, last) = (from.floor() as usize, (to.ceil() as usize).min(width));
                for (x, cell) in line.iter_mut().enumerate().take(last).skip(first) {
                    let covered = (to.min(x as f64 + 1.) - from.max(x as f64)).clamp(0., 1.) as f32;
                    *cell += covered * weight;
                }
            }
        }
    }
    let pixels = coverage
        .iter()
        .map(|&c| {
            let a = c.clamp(0., 1.);
            Color32::from_rgba_premultiplied(
                (f32::from(land.r()) * a) as u8,
                (f32::from(land.g()) * a) as u8,
                (f32::from(land.b()) * a) as u8,
                (255. * a) as u8,
            )
        })
        .collect();
    ColorImage { size: [width, height], pixels }
}

/// The outlines in view as screen polylines, thinned to points at least
/// `step` points apart. Rings smaller than a few points are left out.
pub fn outlines(view: &MapView, rect: Rect, step: f32) -> Vec<Vec<Pos2>> {
    let (world_min, world_max) = view.bounds(rect);
    let mut lines = Vec::new();
    for ring in rings() {
        if f64::from(ring.max[0]) < world_min[0]
            || f64::from(ring.min[0]) > world_max[0]
            || f64::from(ring.max[1]) < world_min[1]
            || f64::from(ring.min[1]) > world_max[1]
        {
            continue;
        }
        let extent = f64::from((ring.max[0] - ring.min[0]).max(ring.max[1] - ring.min[1])) * view.scale;
        if extent < 3. {
            continue;
        }
        let mut line: Vec<Pos2> = Vec::new();
        for p in &ring.points {
            let s = view.to_screen([f64::from(p[0]), f64::from(p[1])], rect);
            if line.last().is_none_or(|last| last.distance(s) >= step) {
                line.push(s);
            }
        }
        if line.len() >= 3 {
            lines.push(line);
        }
    }
    lines
}

/// Photos close together on screen, as one marker: where to draw it and
/// which photos (indices into the given positions) it stands for.
#[derive(Clone, Debug, PartialEq)]
pub struct Cluster {
    pub at: Pos2,
    pub members: Vec<usize>,
}
/// Group positions that fall into the same `cell`-point square of the
/// screen. Each group is drawn at the average of its members.
pub fn cluster(positions: &[Pos2], cell: f32) -> Vec<Cluster> {
    let mut groups: std::collections::HashMap<(i32, i32), Vec<usize>> = std::collections::HashMap::new();
    for (index, p) in positions.iter().enumerate() {
        groups.entry(((p.x / cell).floor() as i32, (p.y / cell).floor() as i32)).or_default().push(index);
    }
    let mut clusters: Vec<Cluster> = groups
        .into_values()
        .map(|members| {
            let sum = members.iter().fold(Vec2::ZERO, |sum, &i| sum + positions[i].to_vec2());
            Cluster { at: (sum / members.len() as f32).to_pos2(), members }
        })
        .collect();
    // Larger groups on top; a stable order keeps markers from flickering.
    clusters.sort_by(|a, b| a.members.len().cmp(&b.members.len()).then(a.members[0].cmp(&b.members[0])));
    clusters
}

/// The street tiles covering the view at whole `level`: (x, y) tile numbers.
pub fn tiles_in_view(view: &MapView, rect: Rect, level: u8) -> Vec<(u32, u32)> {
    let n = 1u32 << level;
    let (min, max) = view.bounds(rect);
    let span = |a: f64, b: f64| {
        let from = (a.max(0.) * f64::from(n)).floor() as u32;
        let to = ((b.min(1.) * f64::from(n)).ceil() as u32).min(n);
        from..to
    };
    let mut tiles = Vec::new();
    for y in span(min[1], max[1]) {
        for x in span(min[0], max[0]) {
            tiles.push((x, y));
        }
    }
    // Centre tiles first, so the middle of the view fills in first.
    let middle = [view.center[0] * f64::from(n), view.center[1] * f64::from(n)];
    tiles.sort_by(|a, b| {
        let d = |t: &(u32, u32)| (f64::from(t.0) + 0.5 - middle[0]).powi(2) + (f64::from(t.1) + 0.5 - middle[1]).powi(2);
        d(a).total_cmp(&d(b))
    });
    tiles
}

/// The screen rectangle of a tile.
pub fn tile_rect(view: &MapView, rect: Rect, level: u8, x: u32, y: u32) -> Rect {
    let n = f64::from(1u32 << level);
    let min = view.to_screen([f64::from(x) / n, f64::from(y) / n], rect);
    let max = view.to_screen([f64::from(x + 1) / n, f64::from(y + 1) / n], rect);
    Rect::from_min_max(min, max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projection_round_trips() {
        for (lat, lon) in [(0., 0.), (48.8584, 2.2945), (-33.8568, 151.2153), (64.1466, -21.9426)] {
            let (back_lat, back_lon) = unproject(project(lat, lon));
            assert!((back_lat - lat).abs() < 1e-9 && (back_lon - lon).abs() < 1e-9);
        }
        assert_eq!(project(0., 0.), [0.5, 0.5]);
    }

    #[test]
    fn the_built_in_world_has_its_countries() {
        let rings = rings();
        assert!(rings.len() > 1000, "{}", rings.len());
        // Iceland's outline is among them.
        let reykjavik = project(64.1466, -21.9426);
        assert!(rings.iter().any(|r| {
            f64::from(r.min[0]) <= reykjavik[0]
                && reykjavik[0] <= f64::from(r.max[0])
                && f64::from(r.min[1]) <= reykjavik[1]
                && reykjavik[1] <= f64::from(r.max[1])
        }));
    }

    #[test]
    fn land_is_filled_and_sea_left_empty() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(400., 300.));
        let mut view = MapView::default();
        // Central Europe: Germany is land, the North Sea is not.
        view.fit(project(55., 0.), project(46., 16.), rect, 10.);
        let image = rasterize_land(&view, rect, 1., Color32::WHITE);
        let at = |lat: f64, lon: f64| {
            let p = view.to_screen(project(lat, lon), rect);
            image.pixels[p.y as usize * image.size[0] + p.x as usize].a()
        };
        assert_eq!(at(50.5, 10.), 255, "Germany");
        assert_eq!(at(55., 3.), 0, "North Sea");
    }

    #[test]
    fn nearby_photos_share_a_marker() {
        let positions = [Pos2::new(10., 10.), Pos2::new(14., 12.), Pos2::new(200., 200.)];
        let clusters = cluster(&positions, 40.);
        assert_eq!(clusters.len(), 2);
        let big = clusters.iter().find(|c| c.members.len() == 2).unwrap();
        assert_eq!(big.at, Pos2::new(12., 11.));
    }

    #[test]
    fn zooming_keeps_the_point_under_the_pointer() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(800., 600.));
        let mut view = MapView { center: [0.5, 0.5], scale: 4096. };
        let anchor = Pos2::new(600., 200.);
        let before = view.to_world(anchor, rect);
        view.zoom_at(2., anchor, rect);
        let after = view.to_world(anchor, rect);
        assert!((before[0] - after[0]).abs() < 1e-9 && (before[1] - after[1]).abs() < 1e-9);
    }

    #[test]
    fn tiles_cover_the_view() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(512., 512.));
        let view = MapView { center: [0.5, 0.5], scale: 1024. };
        // Level 2: four by four tiles of 256 points span 1024 points; the
        // view shows the middle two by two.
        let tiles = tiles_in_view(&view, rect, 2);
        assert_eq!(tiles.len(), 4);
        assert!(tiles.contains(&(1, 1)) && tiles.contains(&(2, 2)));
    }
}
