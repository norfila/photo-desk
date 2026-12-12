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
    ColorImage::new([width, height], pixels)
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

/// The finest level photos are grouped for. Beyond it the map shows the
/// groups of this level; photos taken on the same spot stay together.
pub const FINEST_GROUPS: usize = MAX_LEVEL as usize;

/// Photos near one another, grouped once for every whole zoom level, in
/// world positions rather than on the screen: the groups stay as they are
/// while the map moves, and change only when it passes a whole level. (A
/// grid on the screen, as before, regrouped photos at every step of a zoom
/// or pan, and the markers hopped.)
pub struct Groups {
    /// The groups of each level, from 0 to `FINEST_GROUPS`.
    levels: Vec<Vec<Group>>,
    /// For each level, the group each photo belongs to.
    photo_group: Vec<Vec<u32>>,
}
/// One group of one level.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Group {
    /// The middle of its photos.
    pub at: [f64; 2],
    pub count: u32,
    /// The photo its marker shows: the first of its photos in the order of
    /// preference the groups were made with.
    pub cover: u32,
    /// The group one level coarser that takes this one in.
    pub parent: u32,
}
impl Groups {
    /// Groups `positions` (world positions) for every level: photos within
    /// `reach` points of one another at a level share a group there.
    /// `preference` ranks the photos (lower first) to choose each group's
    /// cover. Worked out once for the photos shown, about linear in their
    /// number.
    pub fn build(positions: &[[f64; 2]], preference: &[u32], reach: f64) -> Self {
        let photos = positions.len();
        let mut levels: Vec<Vec<Group>> = vec![Vec::new(); FINEST_GROUPS + 1];
        let mut photo_group: Vec<Vec<u32>> = vec![Vec::new(); FINEST_GROUPS + 1];
        // The finest level starts from the photos themselves, the others
        // from the groups of the level below them.
        let mut items: Vec<Group> = (0..photos)
            .map(|i| Group { at: positions[i], count: 1, cover: i as u32, parent: 0 })
            .collect();
        for level in (0..=FINEST_GROUPS).rev() {
            let cell = reach / (TILE_SIZE * 2f64.powi(level as i32));
            let (groups, parents) = merge(&items, cell, preference);
            photo_group[level] = if level == FINEST_GROUPS {
                parents
            } else {
                let below = &mut levels[level + 1];
                for (group, parent) in below.iter_mut().zip(&parents) {
                    group.parent = *parent;
                }
                photo_group[level + 1].iter().map(|&g| parents[g as usize]).collect()
            };
            items.clone_from(&groups);
            levels[level] = groups;
        }
        Self { levels, photo_group }
    }
    /// The groups shown at whole `level` (finer levels show the finest).
    pub fn level(&self, level: usize) -> &[Group] {
        &self.levels[level.min(FINEST_GROUPS)]
    }
    /// The group `photo` belongs to at `level`.
    pub fn group_of(&self, level: usize, photo: usize) -> u32 {
        self.photo_group[level.min(FINEST_GROUPS)][photo]
    }
    /// The photos of group `group` of `level`, in the order they were given.
    pub fn members(&self, level: usize, group: u32) -> Vec<usize> {
        let groups = &self.photo_group[level.min(FINEST_GROUPS)];
        (0..groups.len()).filter(|&photo| groups[photo] == group).collect()
    }
    /// The photos of every group of `level`, each list in the order of
    /// `order` (all photos, in the order wanted): one pass over them.
    pub fn members_in_order(&self, level: usize, order: &[usize]) -> Vec<Vec<usize>> {
        let level = level.min(FINEST_GROUPS);
        let mut members = vec![Vec::new(); self.levels[level].len()];
        for &photo in order {
            members[self.photo_group[level][photo] as usize].push(photo);
        }
        members
    }
    /// The group of the coarser level `to` that holds group `group` of `from`.
    pub fn ancestor(&self, from: usize, group: u32, to: usize) -> u32 {
        let (mut level, mut group) = (from.min(FINEST_GROUPS), group);
        while level > to {
            group = self.levels[level][group as usize].parent;
            level -= 1;
        }
        group
    }
}
/// One level's grouping: each item in turn (larger first) takes in the
/// items not yet taken within `cell` of it, found through a grid of
/// `cell`-sized squares. Returns the groups and, for each item, its group.
fn merge(items: &[Group], cell: f64, preference: &[u32]) -> (Vec<Group>, Vec<u32>) {
    let square = |at: [f64; 2]| ((at[0] / cell).floor() as i64, (at[1] / cell).floor() as i64);
    let mut grid: std::collections::HashMap<(i64, i64), Vec<u32>> = std::collections::HashMap::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        grid.entry(square(item.at)).or_default().push(index as u32);
    }
    // Larger groups first; among equals the order given. The result
    // depends only on the items, never on hash order.
    let mut order: Vec<u32> = (0..items.len() as u32).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(items[i as usize].count));
    let mut parent = vec![u32::MAX; items.len()];
    let mut groups = Vec::new();
    for &seed in &order {
        if parent[seed as usize] != u32::MAX {
            continue;
        }
        let made = groups.len() as u32;
        let first = items[seed as usize];
        parent[seed as usize] = made;
        let (mut sum, mut count, mut cover) = ([first.at[0] * f64::from(first.count), first.at[1] * f64::from(first.count)], first.count, first.cover);
        let (sx, sy) = square(first.at);
        for dx in -1..=1 {
            for dy in -1..=1 {
                let Some(near) = grid.get(&(sx + dx, sy + dy)) else { continue };
                for &other in near {
                    let item = items[other as usize];
                    let close = (item.at[0] - first.at[0]).hypot(item.at[1] - first.at[1]) <= cell;
                    if parent[other as usize] != u32::MAX || !close {
                        continue;
                    }
                    parent[other as usize] = made;
                    sum[0] += item.at[0] * f64::from(item.count);
                    sum[1] += item.at[1] * f64::from(item.count);
                    count += item.count;
                    if preference[item.cover as usize] < preference[cover as usize] {
                        cover = item.cover;
                    }
                }
            }
        }
        let weight = f64::from(count);
        groups.push(Group { at: [sum[0] / weight, sum[1] / weight], count, cover, parent: 0 });
    }
    (groups, parent)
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

    /// Three spots: two a few hundred metres apart, one 40 km away.
    fn three_spots() -> Vec<[f64; 2]> {
        let mut photos = Vec::new();
        for (lat, lon, count) in [(64.0480, -16.1810, 3), (64.0510, -16.1750, 2), (64.2500, -15.2000, 4)] {
            for i in 0..count {
                photos.push(project(lat + f64::from(i) * 1e-6, lon));
            }
        }
        photos
    }

    #[test]
    fn nearby_photos_share_a_group_until_the_map_comes_close() {
        let photos = three_spots();
        let groups = Groups::build(&photos, &(0..photos.len() as u32).collect::<Vec<_>>(), 40.);
        let counts = |level: usize| {
            let mut counts: Vec<u32> = groups.level(level).iter().map(|g| g.count).collect();
            counts.sort_unstable();
            counts
        };
        assert_eq!(counts(4), [9], "the whole trip, seen from afar");
        assert_eq!(counts(9), [4, 5], "the two near spots together");
        assert_eq!(counts(16), [2, 3, 4], "close up, each spot apart");
        // Photos taken on the same spot are never pulled apart.
        assert_eq!(counts(19), [2, 3, 4]);
        assert_eq!(groups.level(25).len(), 3, "past the finest level, the finest");
    }

    #[test]
    fn every_level_holds_every_photo_once_and_its_groups_nest() {
        let photos = three_spots();
        let preference: Vec<u32> = (0..photos.len() as u32).rev().collect();
        let groups = Groups::build(&photos, &preference, 40.);
        for level in 0..=FINEST_GROUPS {
            let all: usize = groups.level(level).iter().map(|g| g.count as usize).sum();
            assert_eq!(all, photos.len(), "level {level}");
            for (index, group) in groups.level(level).iter().enumerate() {
                let members = groups.members(level, index as u32);
                assert_eq!(members.len(), group.count as usize);
                assert_eq!(groups.members_in_order(level, &(0..photos.len()).collect::<Vec<_>>())[index], members);
                // The cover is the most preferred photo of the group.
                let best = members.iter().copied().min_by_key(|&m| preference[m]).unwrap();
                assert_eq!(group.cover as usize, best);
                if level > 0 {
                    // Its parent holds all its photos.
                    let parent = group.parent;
                    assert!(members.iter().all(|&m| groups.group_of(level - 1, m) == parent));
                    assert_eq!(groups.ancestor(level, index as u32, level - 1), parent);
                }
            }
        }
    }

    /// How the map grouped photos before: by a grid fixed to the screen,
    /// worked out again for every frame.
    fn screen_grid(positions: &[Pos2], cell: f32) -> Vec<Vec<usize>> {
        let mut cells: std::collections::BTreeMap<(i32, i32), Vec<usize>> = std::collections::BTreeMap::new();
        for (index, p) in positions.iter().enumerate() {
            cells.entry(((p.x / cell).floor() as i32, (p.y / cell).floor() as i32)).or_default().push(index);
        }
        let mut groups: Vec<Vec<usize>> = cells.into_values().collect();
        groups.sort();
        groups
    }

    /// The cause of the markers hopping while zooming or panning: with the
    /// grid on the screen, the groups change in almost every frame; groups
    /// made in world positions change only when a whole level is passed.
    #[test]
    fn groups_hold_still_while_the_map_moves() {
        // A trip: spots strung along a coast, a few photos at each.
        let mut photos = Vec::new();
        for spot in 0..40 {
            let (lat, lon) = (63.4 + f64::from(spot % 7) * 0.11, -21.0 + f64::from(spot) * 0.17);
            for shot in 0..6 {
                photos.push(project(lat + f64::from(shot) * 2e-4, lon + f64::from(shot % 3) * 3e-4));
            }
        }
        let groups = Groups::build(&photos, &(0..photos.len() as u32).collect::<Vec<_>>(), 40.);
        let rect = Rect::from_min_size(Pos2::new(0., 125.), Vec2::new(1410., 925.));
        let mut view = MapView::default();
        view.fit(project(64.2, -21.2), project(63.3, -14.2), rect, 15.);
        // Steady groups: the level shown, held a little past each whole
        // level so that a zoom resting there does not flicker.
        let mut shown = view.level().floor() as usize;
        let mut steady = |view: &MapView| {
            let level = view.level();
            if level < shown as f64 - 0.1 || level >= shown as f64 + 1.1 {
                shown = level.floor() as usize;
            }
            (shown, groups.level(shown).len())
        };
        let grid = |view: &MapView| screen_grid(&photos.iter().map(|&p| view.to_screen(p, rect)).collect::<Vec<_>>(), 44.);
        let (mut grid_changes, mut steady_changes) = (0, 0);
        let (mut last_grid, mut last_steady) = (grid(&view), steady(&view));
        // Zoom in by three levels, in the small steps of a mouse wheel.
        let anchor = view.to_screen(project(63.9, -17.0), rect);
        for _ in 0..240 {
            view.zoom_at(2f64.powf(3. / 240.), anchor, rect);
            let (now_grid, now_steady) = (grid(&view), steady(&view));
            grid_changes += usize::from(now_grid != last_grid);
            steady_changes += usize::from(now_steady != last_steady);
            (last_grid, last_steady) = (now_grid, now_steady);
        }
        println!("zooming in: the screen grid regrouped in {grid_changes} of 240 steps, the steady groups {steady_changes} times");
        assert!(grid_changes > 100, "the screen grid regrouped in {grid_changes} of 240 steps");
        assert!(steady_changes <= 3, "the steady groups changed {steady_changes} times");
        // Pan slowly, three points a step.
        let (mut grid_changes, mut steady_changes) = (0, 0);
        for _ in 0..150 {
            view.pan(Vec2::new(-3., 0.), rect);
            let (now_grid, now_steady) = (grid(&view), steady(&view));
            grid_changes += usize::from(now_grid != last_grid);
            steady_changes += usize::from(now_steady != last_steady);
            (last_grid, last_steady) = (now_grid, now_steady);
        }
        println!("panning: the screen grid regrouped in {grid_changes} of 150 steps, the steady groups {steady_changes} times");
        assert!(grid_changes > 50, "the screen grid regrouped in {grid_changes} of 150 steps");
        assert_eq!(steady_changes, 0);
    }

    /// A folder with a whole library's photos is grouped in a moment.
    #[test]
    fn grouping_fifty_thousand_photos_is_quick() {
        let mut seed = 12345u64;
        let mut random = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % 1_000_000) as f64 / 1_000_000.
        };
        // Clustered like real trips: a few hundred places, photos around each.
        let places: Vec<[f64; 2]> = (0..300).map(|_| project(35. + random() * 30., -10. + random() * 40.)).collect();
        let photos: Vec<[f64; 2]> = (0..50_000)
            .map(|i| {
                let place = places[i % places.len()];
                [place[0] + (random() - 0.5) * 1e-4, place[1] + (random() - 0.5) * 1e-4]
            })
            .collect();
        let started = std::time::Instant::now();
        let groups = Groups::build(&photos, &(0..photos.len() as u32).collect::<Vec<_>>(), 40.);
        let took = started.elapsed();
        println!("50,000 photos grouped in {took:?}");
        assert_eq!(groups.level(0).iter().map(|g| g.count).sum::<u32>(), 50_000);
        assert!(took < std::time::Duration::from_millis(1500), "{took:?}");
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
