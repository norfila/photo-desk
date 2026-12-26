//! The map view: where the photos the filter shows were taken. Photos close
//! together share a marker; clicking one opens its photos in the panel
//! beside the map (`map_panel.rs`). Holding Shift and dragging a box, or
//! "Filter to this area", adds a GPS rule to the filter.
//!
//! Photos are placed in the location editor (see `place.rs`), where their
//! markers can also be dragged to another place. What is placed waits, in
//! another colour, for Apply.
//!
//! The built-in map (Natural Earth country outlines) works offline. Street
//! tiles from OpenStreetMap or satellite images from EOX are an opt-in preference.

use super::*;
use crate::filters::{Area, Rule};
use crate::gps::Position;
use crate::tiles::{TileKey, TileLoader, TileSource};
use crate::lang::tnf;
use crate::world::{self, MapView};
use std::rc::Rc;

/// How close (in points, at a group's own level) photos come together in
/// one marker: a little more than a marker is wide.
const GROUP_REACH: f64 = 40.;
/// A marker that shows its photo: the side of its square. Markers become
/// dots when more than `DOTS_ABOVE` are in view, and pictures again below
/// `PICTURES_BELOW`; the gap keeps them from flipping to and fro.
pub(super) const PHOTO_MARKER: f32 = 36.;
/// Left free around two photos a proposed position lies between, so the
/// map's buttons and its status line do not cover them.
const PAIR_MARGIN: egui::Vec2 = egui::vec2(180., 180.);
const DOTS_ABOVE: usize = 70;
const PICTURES_BELOW: usize = 50;
/// How long the markers slide when the groups change with the zoom level.
const SLIDE: f64 = 0.22;
/// The arrowheads that show which way the route runs, one where each leg
/// reaches its place: how long and wide they are, how far the tip reaches
/// under the edge of that place's marker, how far into one its line runs,
/// and how much of the line at least shows between the ends (a shorter
/// stretch has no arrowheads).
const ARROW_LENGTH: f32 = 11.;
const ARROW_WIDTH: f32 = 12.;
const ARROW_INTO: f32 = 1.;
const ARROW_LINE_INTO: f32 = 3.;
const ARROW_TAIL: f32 = 6.;
/// While a folder's files are read, the photos are grouped again at most
/// this often (seconds), and never more than a fifth of the time.
const REGROUP_WHILE_READING: f64 = 0.3;
/// Online map tiles kept on the graphics card (256 KB each); those painted
/// longest ago leave first.
const TILE_TEXTURES: usize = 384;
/// How long a tile that came takes to fade in over what stood in for it.
const TILE_FADE: Duration = Duration::from_millis(180);
/// A tile that could not be fetched is asked for again after this long.
const TILE_TRIED_AGAIN: Duration = Duration::from_secs(30);
/// Tiles this many levels coarser are fetched first: a few of them cover
/// the whole view, so a tile still to come always has something to stand
/// in for it.
const BACKDROP_UP: u8 = 3;
/// How many levels up a coarser tile, and down finer ones (from before the
/// map zoomed out), are looked for to stand in for a tile still to come.
const STAND_IN_UP: u8 = 6;
const STAND_IN_DOWN: u8 = 2;
/// The whole world's land rendered once, this many pixels on a side.
const LAND_OVERVIEW: f32 = 1024.;

pub(super) struct MapUi {
    pub view: MapView,
    /// The folder (scan) the view was fitted to, and how many located photos
    /// it showed then; it refits as metadata arrives until the user moves.
    pub fitted: Option<(u64, usize)>,
    user_moved: bool,
    /// The rendered land and the view and canvas it was rendered for.
    land: Option<(MapView, Rect, TextureHandle)>,
    /// The whole world's land, rendered once and small: it fills what the
    /// view's own rendering does not reach while the map moves.
    land_overview: Option<TextureHandle>,
    last_view: Option<MapView>,
    changed_at: Instant,
    box_start: Option<Pos2>,
    pub route: bool,
    /// Where to look once the map opens (from a GPS rule's editor).
    pending_area: Option<Area>,
    tiles: Option<TileLoader>,
    tile_textures: HashMap<TileKey, MapTile>,
    /// Counts the frames tiles were painted in.
    tile_frame: u64,
    tile_failed: HashMap<TileKey, Instant>,
    /// The photos of the marker being dragged to another place.
    dragging: Option<Vec<PathBuf>>,
    /// Where the map was right-clicked, and the photos of the marker there.
    menu: Option<(Pos2, Vec<PathBuf>)>,
    /// The shown photo the map last made sure is in view.
    pub followed: Option<PathBuf>,
    /// The located photos and their groups, what they were worked out
    /// from, and when (egui's clock).
    placed: Option<(LocatedKey, Rc<Placed>, f64)>,
    /// How long grouping them took (seconds).
    grouping_took: f64,
    /// The groups drawn in the last frame: when they were worked out anew,
    /// the markers do not slide.
    drawn: Option<Rc<Placed>>,
    /// The zoom level whose groups are shown, and the last change of it.
    pub shown_level: Option<usize>,
    level_change: Option<LevelChange>,
    /// The view jumped to another level (fitted, or a double-click): the
    /// groups of the level reached show at once, without the margin kept
    /// while zooming in small steps.
    level_jump: bool,
    /// The markers show their photos (else they are dots).
    pictures: bool,
    /// The route through the groups of a level, in the order of the photos.
    route_line: Option<(usize, Vec<u32>)>,
    /// The place opened on the map, shown in the panel beside it.
    pub open: Option<Rc<map_panel::OpenPlace>>,
    /// The groups holding the open place's photos, for the place, the
    /// groups and the level they were worked out for.
    pub opened: Option<(Rc<map_panel::OpenPlace>, Rc<Placed>, usize, Rc<HashSet<u32>>)>,
    /// Photo only was opened from the map: Esc and Back come back to it.
    pub back_to_map: bool,
    /// The groups of the level shown with their photos in the order taken,
    /// and what the panel says of them.
    pub places: Option<Rc<map_panel::LevelPlaces>>,
    pub summaries: HashMap<u32, Rc<map_panel::Summary>>,
    /// The groups in view, in the order taken, and where the map was drawn:
    /// for the panel, which is drawn before the map.
    pub in_view: Vec<u32>,
    pub area: Rect,
    /// The photo the panel's thumbnails were last scrolled to.
    pub scrolled_to: Option<PathBuf>,
    /// In the location editor, where the other photos were taken: what
    /// they were worked out from, when, and the points.
    context: Option<(ContextKey, f64, Rc<Vec<[f64; 2]>>)>,
    /// What the pointer is on in the panel, this frame: marked on the map.
    pub pointed: Option<Pointed>,
    /// The group the pointer was on in the map, last frame: marked in the
    /// panel.
    pub hovered_group: Option<u32>,
}
/// An online tile on the graphics card: when it came (it fades in), and the
/// last frame it was painted in, itself or standing in for another.
struct MapTile {
    texture: TextureHandle,
    arrived: Instant,
    painted: u64,
}
/// A photo or a group of the level shown, pointed at in the panel.
#[derive(Clone)]
pub(super) enum Pointed {
    Photo(PathBuf),
    Group(u32),
}
/// The groups shown changed from those of one level to another's: for a
/// moment the markers slide out of, or into, the groups they belong to.
#[derive(Clone, Copy)]
struct LevelChange {
    from: usize,
    to: usize,
    started: f64,
}
/// What the located photos depend on: the folder, a count of the changes to
/// positions and to what is shown, and how many photos, read files and
/// waiting changes there are.
type LocatedKey = (u64, u64, usize, usize, usize, bool);
type ContextKey = (u64, u64, usize, usize, usize);
impl Default for MapUi {
    fn default() -> Self {
        Self {
            view: MapView::default(),
            fitted: None,
            user_moved: false,
            land: None,
            land_overview: None,
            last_view: None,
            changed_at: Instant::now(),
            box_start: None,
            route: false,
            pending_area: None,
            tiles: None,
            tile_textures: HashMap::new(),
            tile_frame: 0,
            tile_failed: HashMap::new(),
            dragging: None,
            menu: None,
            followed: None,
            placed: None,
            grouping_took: 0.,
            drawn: None,
            shown_level: None,
            level_change: None,
            level_jump: false,
            pictures: true,
            route_line: None,
            open: None,
            opened: None,
            back_to_map: false,
            places: None,
            summaries: HashMap::new(),
            in_view: Vec::new(),
            area: Rect::NOTHING,
            scrolled_to: None,
            context: None,
            pointed: None,
            hovered_group: None,
        }
    }
}

/// A located photo: its place in the shown list, its world position, and
/// whether that position waits to be written.
pub(super) struct Located {
    pub path: PathBuf,
    pub at: [f64; 2],
    waits: bool,
}
/// The located photos and their groups for every zoom level, and the
/// photos read that have no position yet (none in a format that cannot
/// hold one).
pub(super) struct Placed {
    pub located: Vec<Located>,
    pub groups: world::Groups,
    unplaced: Vec<PathBuf>,
    /// Where each located photo is in `located`.
    pub index: HashMap<PathBuf, usize>,
    /// The located photos in the order they were taken (those without a
    /// date last).
    pub by_time: Vec<usize>,
}
impl Placed {
    /// The photos of a group, as paths.
    fn paths(&self, level: usize, group: u32) -> Vec<PathBuf> {
        self.groups.members(level, group).into_iter().map(|i| self.located[i].path.clone()).collect()
    }
}
/// A marker in view: a group of the level shown, where it is on screen.
#[derive(Clone, Copy)]
struct Marker {
    group: u32,
    at: Pos2,
    count: usize,
    cover: usize,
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
fn marker_holds(marker: &Marker, pictures: bool, pointer: Pos2) -> bool {
    let reach = marker_radius(marker.count, pictures) + 3.;
    if pictures {
        Rect::from_center_size(marker.at, Vec2::splat(reach * 2.)).contains(pointer)
    } else {
        marker.at.distance(pointer) <= reach
    }
}
/// The marker under the pointer: the one drawn on top.
fn marker_at(markers: &[Marker], pictures: bool, pointer: Pos2) -> Option<Marker> {
    markers.iter().rev().find(|marker| marker_holds(marker, pictures, pointer)).copied()
}
/// How far a marker reaches from its middle towards `direction` (of length
/// 1), its outline included, or its ring's when it has one: a dot is
/// round, a photo's frame a square with rounded corners (see
/// `paint_photo_marker` and `paint_dot_marker`).
fn marker_reach(photos: usize, pictures: bool, ringed: bool, direction: Vec2) -> f32 {
    if pictures {
        let (half, corner) = if ringed { (PHOTO_MARKER / 2. + 7., 9.) } else { (PHOTO_MARKER / 2. + 3., 5.) };
        rounded_square_reach(half, corner, direction)
    } else {
        marker_radius(photos, false) + if ringed { 5.5 } else { 1.5 }
    }
}
/// How far a square reaches from its middle towards `direction` (of length
/// 1): `half` its side's half, `corner` the radius its corners are rounded
/// by.
fn rounded_square_reach(half: f32, corner: f32, direction: Vec2) -> f32 {
    let (major, minor) = (direction.x.abs().max(direction.y.abs()), direction.x.abs().min(direction.y.abs()));
    let flat = half / major;
    // Through the straight part of a side, or else through a corner's arc.
    if flat * minor <= half - corner {
        return flat;
    }
    let middle = (half - corner) * (major + minor);
    middle + (middle * middle - 2. * (half - corner).powi(2) + corner * corner).max(0.).sqrt()
}
/// The route as drawn, for the groups of `line` at `points` on screen:
/// each stretch between two places once, and an arrowhead where a leg
/// reaches its place, the tip just under the edge of that place's marker
/// (`reach` says how far a group's marker reaches towards a direction).
/// A stretch taken both ways has one at each end; a line ends inside its
/// arrowheads; a stretch too short for them has none. The arrowheads are
/// given as the tip and the two corners behind it.
fn route_shapes(line: &[u32], points: &[Pos2], reach: impl Fn(u32, Vec2) -> f32) -> (Vec<[Pos2; 2]>, Vec<[Pos2; 3]>) {
    // Each stretch where it was first taken, and whether it was taken the
    // other way too.
    let mut stretches: Vec<(usize, bool)> = Vec::new();
    let mut known: HashMap<(u32, u32), usize> = HashMap::new();
    for (leg, pair) in line.windows(2).enumerate() {
        let key = (pair[0].min(pair[1]), pair[0].max(pair[1]));
        if let Some(&stretch) = known.get(&key) {
            if line[stretches[stretch].0] != pair[0] {
                stretches[stretch].1 = true;
            }
        } else {
            known.insert(key, stretches.len());
            stretches.push((leg, false));
        }
    }
    let mut lines = Vec::with_capacity(stretches.len());
    let mut arrows = Vec::new();
    for (leg, back) in stretches {
        let (from, to) = (points[leg], points[leg + 1]);
        let (mut start, mut end) = (from, to);
        let length = from.distance(to);
        if length >= 1. {
            let direction = (to - from) / length;
            let (reach_from, reach_to) = (reach(line[leg], -direction), reach(line[leg + 1], direction));
            let heads = if back { 2. } else { 1. };
            if length - reach_from - reach_to - heads * (ARROW_LENGTH - ARROW_INTO) >= ARROW_TAIL {
                let tip = to - direction * (reach_to - ARROW_INTO);
                arrows.push(arrowhead(tip, direction));
                end = tip - direction * (ARROW_LENGTH - ARROW_LINE_INTO);
                if back {
                    let tip = from + direction * (reach_from - ARROW_INTO);
                    arrows.push(arrowhead(tip, -direction));
                    start = tip + direction * (ARROW_LENGTH - ARROW_LINE_INTO);
                }
            }
        }
        lines.push([start, end]);
    }
    (lines, arrows)
}
/// An arrowhead with its tip at `tip`, pointing towards `direction` (of
/// length 1): the tip and the two corners behind it.
pub(super) fn arrowhead(tip: Pos2, direction: Vec2) -> [Pos2; 3] {
    let back = tip - direction * ARROW_LENGTH;
    let side = egui::vec2(-direction.y, direction.x) * (ARROW_WIDTH / 2.);
    [tip, back + side, back - side]
}
/// The corners of the smallest box around world positions.
fn bounds(points: impl Iterator<Item = [f64; 2]>) -> ([f64; 2], [f64; 2]) {
    points.fold(([f64::MAX; 2], [f64::MIN; 2]), |(min, max), at| {
        ([min[0].min(at[0]), min[1].min(at[1])], [max[0].max(at[0]), max[1].max(at[1])])
    })
}
/// The middle of a picture of `size`, as wide as it is high, as the part of
/// it to draw.
pub(super) fn square_uv(size: Vec2) -> Rect {
    let (width, height) = (size.x.max(1.), size.y.max(1.));
    let cut = egui::vec2((1. - height / width).max(0.) / 2., (1. - width / height).max(0.) / 2.);
    Rect::from_min_max(Pos2::ZERO + cut, egui::pos2(1., 1.) - cut)
}
/// Slows to a stop: quick at first, gentle at the end.
fn ease_out(t: f64) -> f64 {
    1. - (1. - t.clamp(0., 1.)).powi(3)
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
    /// The photos that have a position, of those the filter shows or of
    /// the location editor's list, with their groups. Worked out again only
    /// when something they depend on changed, since a folder with its
    /// subfolders can hold many thousands and the map is drawn many times a
    /// second; while files are still being read, at most every
    /// `REGROUP_WHILE_READING` seconds.
    pub(super) fn placed(&mut self) -> Rc<Placed> {
        let editing = self.location_editing();
        let list = match &self.place.editor {
            Some(editor) if editing => &editor.photos,
            _ => &self.visible,
        };
        let key = (self.scan_token, self.positions_rev, list.len(), self.metadata.len(), self.place.pending.len(), editing);
        let now = self.ctx.input(|i| i.time);
        if let Some((known, placed, made)) = &self.map.placed {
            // While files are read the list and their positions grow with
            // every batch; the groups follow now and then.
            let only_more_read = (known.0, known.1, known.4, known.5) == (key.0, key.1, key.4, key.5);
            let reading = self.meta_done < self.meta_total;
            let wait = REGROUP_WHILE_READING.max(self.map.grouping_took * 4.);
            if *known == key || (only_more_read && reading && now - made < wait) {
                if *known != key {
                    self.ctx.request_repaint_after(Duration::from_secs_f64(wait - (now - made)));
                }
                return placed.clone();
            }
        }
        let started = Instant::now();
        let mut located = Vec::new();
        let mut unplaced = Vec::new();
        for path in list {
            if let Some(position) = self.position_of(path) {
                located.push(Located {
                    path: path.clone(),
                    at: world::project(position.latitude(), position.longitude()),
                    waits: self.place.pending.contains_key(path),
                });
            } else if matches!(self.row_state(path), place_list::RowState::None | place_list::RowState::Removed) {
                unplaced.push(path.clone());
            }
        }
        // The photo a group shows: its pick, else its best rated photo,
        // else the earliest; a reject only when it has nothing else.
        let mut order: Vec<usize> = (0..located.len()).collect();
        let rank = |i: usize| {
            let path = &located[i].path;
            let flag = match self.reviews.flag(path) {
                "pick" => 0,
                "reject" => 2,
                _ => 1,
            };
            let taken = self.metadata.get(path).and_then(|m| m.get("captured_at")).map_or("~", String::as_str);
            (flag, std::cmp::Reverse(self.reviews.rating(path)), taken)
        };
        order.sort_by(|&a, &b| rank(a).cmp(&rank(b)));
        let mut preference = vec![0u32; located.len()];
        for (place, &photo) in order.iter().enumerate() {
            preference[photo] = place as u32;
        }
        let mut by_time: Vec<usize> = (0..located.len()).collect();
        by_time.sort_by_key(|&i| self.metadata.get(&located[i].path).and_then(|m| m.get("captured_at")).map_or("~", String::as_str));
        let index = located.iter().enumerate().map(|(i, photo)| (photo.path.clone(), i)).collect();
        let positions: Vec<[f64; 2]> = located.iter().map(|photo| photo.at).collect();
        let groups = world::Groups::build(&positions, &preference, GROUP_REACH);
        let placed = Rc::new(Placed { located, groups, unplaced, index, by_time });
        self.map.grouping_took = started.elapsed().as_secs_f64();
        self.map.placed = Some((key, placed.clone(), now));
        self.map.route_line = None;
        placed
    }
    /// The zoom level whose groups are shown: the view's whole level, kept
    /// a little past each whole level, so that a zoom resting near one
    /// does not make the markers flicker between two levels' groups.
    fn update_shown_level(&mut self, placed: &Rc<Placed>, now: f64) -> usize {
        let level = self.map.view.level();
        let before = self.map.shown_level;
        let jumped = std::mem::take(&mut self.map.level_jump);
        let shown = match before {
            Some(shown) if !jumped && level >= shown as f64 - 0.1 && level < shown as f64 + 1.1 => shown,
            _ => level.floor().clamp(0., world::FINEST_GROUPS as f64) as usize,
        };
        // Groups worked out anew (another folder, positions changed) are
        // shown at once; only a change of level slides.
        let same_groups = self.map.drawn.as_ref().is_some_and(|drawn| Rc::ptr_eq(drawn, placed));
        if !same_groups {
            self.map.level_change = None;
        } else if let Some(from) = before.filter(|&from| from != shown) {
            self.map.level_change = Some(LevelChange { from, to: shown, started: now });
        }
        if self.map.level_change.is_some_and(|change| now - change.started >= SLIDE) {
            self.map.level_change = None;
        }
        self.map.shown_level = Some(shown);
        self.map.drawn = Some(placed.clone());
        shown
    }
    /// The markers in view for the groups of `level`, the largest drawn
    /// last (on top).
    fn markers(&self, placed: &Placed, level: usize, area: Rect) -> Vec<Marker> {
        let room = area.expand(PHOTO_MARKER);
        let mut markers: Vec<Marker> = placed
            .groups
            .level(level)
            .iter()
            .enumerate()
            .filter_map(|(index, group)| {
                let at = self.map.view.to_screen(group.at, area);
                room.contains(at).then_some(Marker { group: index as u32, at, count: group.count as usize, cover: group.cover as usize })
            })
            .collect();
        markers.sort_by_key(|marker| (marker.count, marker.group));
        markers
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
        self.paint_photo_marker(&painter, pointer, first, photos.len(), theme::MARKER_PENDING, None, 1.);
    }
    /// A marker that shows its photo: the photo cut square in a frame, and
    /// for a group its count in the corner. `ring`: the group of the shown
    /// photo, or of the open place. `opacity` below 1 while it fades in or
    /// out with a change of zoom level.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn paint_photo_marker(&mut self, painter: &egui::Painter, at: Pos2, photo: &Path, count: usize, frame: Color32, ring: Option<Color32>, opacity: f32) {
        let fade = |color: Color32| color.gamma_multiply(opacity);
        let rect = Rect::from_center_size(at, Vec2::splat(PHOTO_MARKER));
        if let Some(ring) = ring {
            // With a dark edge: seen on dark and on light land alike.
            painter.rect_stroke(rect.expand(6.), 8., Stroke::new(1.0_f32, fade(theme::MARKER_OUTLINE)), egui::StrokeKind::Outside);
            painter.rect_stroke(rect.expand(4.), 6., Stroke::new(2.0_f32, fade(ring)), egui::StrokeKind::Outside);
        }
        painter.rect(rect.expand(2.), 4., fade(frame), Stroke::new(1.0_f32, fade(theme::MARKER_OUTLINE)), egui::StrokeKind::Outside);
        painter.rect_filled(rect, 2., fade(theme::MARKER_OUTLINE));
        if let Some((texture, size)) = self.ensure_thumb(photo) {
            // The middle of the photo, as wide as it is high.
            painter.image(texture, rect, square_uv(size), fade(theme::NO_TINT));
        }
        if count > 1 {
            let text = lang::count(count);
            let galley = painter.layout_no_wrap(text, FontId::proportional(theme::TINY), fade(theme::MARKER_OUTLINE));
            let size = egui::vec2((galley.size().x + 8.).max(16.), 16.);
            let badge = Rect::from_center_size(rect.right_top() + egui::vec2(-2., 2.), size);
            painter.rect(badge, 8., fade(frame), Stroke::new(1.0_f32, fade(theme::MARKER_OUTLINE)), egui::StrokeKind::Outside);
            painter.galley(badge.center() - galley.size() / 2., galley, fade(theme::MARKER_OUTLINE));
        }
    }
    /// A marker drawn as a dot, with its count for a group.
    fn paint_dot_marker(painter: &egui::Painter, at: Pos2, count: usize, fill: Color32, ring: Option<Color32>, opacity: f32) {
        let fade = |color: Color32| color.gamma_multiply(opacity);
        let r = marker_radius(count, false);
        if let Some(ring) = ring {
            painter.circle_stroke(at, r + 4.5, Stroke::new(1.0_f32, fade(theme::MARKER_OUTLINE)));
            painter.circle_stroke(at, r + 3.5, Stroke::new(2.0_f32, fade(ring)));
        }
        painter.circle(at, r, fade(fill), Stroke::new(1.5_f32, fade(theme::MARKER_OUTLINE)));
        if count > 1 {
            painter.text(at, egui::Align2::CENTER_CENTER, lang::count(count), FontId::proportional(theme::TINY), fade(theme::MARKER_OUTLINE));
        }
    }
    /// The groups of `level` that the route joins, in the order the photos
    /// were taken: a line through the places, back to one when the trip
    /// came back to it.
    fn route_groups(&mut self, placed: &Placed, level: usize) -> Vec<u32> {
        if let Some((known, line)) = &self.map.route_line {
            if *known == level {
                return line.clone();
            }
        }
        let mut line: Vec<u32> = Vec::new();
        for &photo in &placed.by_time {
            let group = placed.groups.group_of(level, photo);
            if line.last() != Some(&group) {
                line.push(group);
            }
        }
        self.map.route_line = Some((level, line.clone()));
        line
    }

    fn fit_located(&mut self, located: &[Located], rect: Rect) {
        self.fit_points(located.iter().map(|photo| photo.at), rect);
    }
    /// The map shows all these points, or the whole world for none.
    fn fit_points(&mut self, points: impl Iterator<Item = [f64; 2]>, rect: Rect) {
        let (min, max) = bounds(points);
        if min[0] > max[0] {
            self.map.view = MapView::default();
            self.map.view.clamp(rect);
            return;
        }
        self.map.view.fit(min, max, rect, 15.);
        self.map.view.clamp(rect);
        self.map.level_jump = true;
    }
    /// In the location editor: where the other photos the filter shows
    /// were taken, drawn as dim dots to find one's way by. They cannot be
    /// moved. Worked out again when they change; while files are read, at
    /// most every half second.
    fn context_points(&mut self) -> Rc<Vec<[f64; 2]>> {
        let Some(editor) = self.place.editor.as_ref() else {
            return Rc::default();
        };
        let key = (self.scan_token, self.positions_rev, self.visible.len(), self.metadata.len(), editor.photos.len());
        let now = self.ctx.input(|i| i.time);
        if let Some((known, made, points)) = &self.map.context {
            let reading = self.meta_done < self.meta_total;
            if *known == key || (reading && (known.0, known.4) == (key.0, key.4) && now - made < 0.5) {
                return points.clone();
            }
        }
        let listed: HashSet<&PathBuf> = editor.photos.iter().collect();
        let points: Vec<[f64; 2]> = self
            .visible
            .iter()
            .filter(|path| !listed.contains(path))
            .filter_map(|path| self.position_of(path))
            .map(|position| world::project(position.latitude(), position.longitude()))
            .collect();
        let points = Rc::new(points);
        self.map.context = Some((key, now, points.clone()));
        points
    }

    /// Comes closer to a group until its photos part, as far as the map
    /// goes. Returns false, and stays, when they would not part: photos
    /// taken on one spot.
    fn zoom_to_part(&mut self, placed: &Placed, level: usize, group: u32, area: Rect) -> bool {
        let members = placed.groups.members(level, group);
        if members.len() < 2 {
            return false;
        }
        let before = self.map.view;
        let (min, max) = bounds(members.iter().map(|&photo| placed.located[photo].at));
        self.map.view.fit(min, max, area, 18.);
        self.map.view.clamp(area);
        let closer = (self.map.view.level().floor().max(0.) as usize).min(world::FINEST_GROUPS);
        let first = placed.groups.group_of(closer, members[0]);
        if members.iter().all(|&photo| placed.groups.group_of(closer, photo) == first) {
            self.map.view = before;
            return false;
        }
        self.map.level_jump = true;
        self.map.user_moved = true;
        true
    }
    /// The located photos and their groups as last worked out, without
    /// working them out again.
    pub(super) fn known_placed(&self) -> Option<Rc<Placed>> {
        self.map.placed.as_ref().map(|(_, placed, _)| placed.clone())
    }
    /// Zoom the map to world positions.
    pub(super) fn map_fit_to(&mut self, points: impl Iterator<Item = [f64; 2]>) {
        let (min, max) = bounds(points);
        if min[0] > max[0] {
            return;
        }
        let area = self.map.area;
        self.map.view.fit(min, max, area, 17.);
        self.map.view.clamp(area);
        self.map.level_jump = true;
        self.map.user_moved = true;
    }
    /// Narrow the filter to the part of the map in view.
    pub(super) fn filter_to_view(&mut self) {
        let area = self.map.area;
        self.filter_to_area(self.area_between(area.min, area.max, area));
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
        let now = ctx.input(|i| i.time);
        let placed = self.placed();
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
            self.map.level_jump = true;
            self.map.fitted = Some((self.scan_token, placed.located.len()));
            self.map.user_moved = true;
            self.map.followed = self.current.clone();
        } else {
            let key = (self.scan_token, placed.located.len());
            let new_folder = self.map.fitted.is_none_or(|(scan, _)| scan != self.scan_token);
            if new_folder {
                self.map.user_moved = false;
            }
            if self.map.fitted != Some(key) && (new_folder || !self.map.user_moved) {
                if editing && placed.located.is_empty() {
                    // Only photos without a position: where the others are.
                    let context = self.context_points();
                    self.fit_points(context.iter().copied(), area);
                } else {
                    self.fit_located(&placed.located, area);
                }
                self.map.fitted = Some(key);
            }
        }
        self.map.view.clamp(area);
        if editing {
            // A row was picked in the list: the map goes to its place, once
            // its file is read. Asked for close up, it comes nearer.
            let known = current.as_ref().is_some_and(|path| self.row_state(path) != place_list::RowState::Reading);
            let go = self.place.editor.as_mut().filter(|_| known).and_then(|editor| editor.go.take());
            // A proposed position that was left out is not the photo's
            // place, but it is where the map goes for it.
            let proposal = current.as_ref().and_then(|path| self.proposal_points(path));
            let at = placed.located.iter().find(|photo| Some(&photo.path) == current.as_ref()).map(|photo| photo.at);
            let at = at.or(proposal.as_ref().map(|(at, _)| *at));
            if let (Some(close_up), Some(at)) = (go, at) {
                // Streets tell a place from close by; the built-in map
                // of countries only from further away.
                let near = if self.settings.preferences.map_layer == "builtin" { 7. } else { 15. };
                if close_up && self.map.view.level() < near - 2. {
                    self.map.view.fit(at, at, area, near);
                    self.map.level_jump = true;
                }
                self.map.view.center = at;
                self.map.view.clamp(area);
                // A position proposed between two photos: both of them in
                // view, each on a spot of its own where the map can show
                // them apart.
                if let Some((_, ends)) = proposal.filter(|(_, ends)| ends.len() == 2) {
                    let (first, second) = (self.map.view.to_screen(ends[0], area), self.map.view.to_screen(ends[1], area));
                    let room = area.shrink(60.);
                    if !room.contains(first) || !room.contains(second) || first.distance(second) < Self::pair_apart() {
                        // Clear of the map's buttons and its status line.
                        let clear = Rect::from_center_size(area.center(), (area.size() - PAIR_MARGIN).max(egui::vec2(120., 80.)));
                        let (min, max) = bounds(ends.iter().copied());
                        self.map.view.fit(min, max, clear, near + 3.);
                        self.map.view.clamp(area);
                        self.map.level_jump = true;
                    }
                }
                self.map.user_moved = true;
            }
            self.map.followed = None;
        } else if self.map.followed != self.current {
            self.map.followed = self.current.clone();
            let at = self.current.as_ref().and_then(|current| placed.index.get(current)).map(|&i| placed.located[i].at);
            if let Some(at) = at {
                if !area.shrink(24.).contains(self.map.view.to_screen(at, area)) {
                    self.map.view.center = at;
                    self.map.view.clamp(area);
                    self.map.user_moved = true;
                }
            }
        }

        // Moving the map, zooming, drawing a box, and dragging a marker.
        let level = self.update_shown_level(&placed, now);
        let response = ui.interact(area, Id::unique("map-canvas"), Sense::click_and_drag());
        let pointer = response.hover_pos();
        let shift = ctx.input(|i| i.modifiers.shift);
        if response.drag_started() && shift && !editing {
            self.map.box_start = response.interact_pointer_pos();
        } else if response.drag_started_by(egui::PointerButton::Primary) && editing {
            // Photos are moved in the location editor; elsewhere a drag
            // always moves the map. The marker the button went down on, not
            // where the pointer is by now.
            let markers = self.markers(&placed, level, area);
            let pressed = ctx.input(|i| i.pointer.press_origin());
            let marker = pressed.and_then(|at| marker_at(&markers, self.map.pictures, at));
            self.map.dragging = marker.map(|marker| placed.paths(level, marker.group));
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
        // Photos dragged from the editor's list land where the button is let go.
        // They are dragged in the editor's window: the Map view of the main
        // window has no part in it.
        let dragged = self.place.dragged.clone().filter(|_| self.location_editing());
        let carried = dragged.clone().or(self.map.dragging.clone());
        let over = ctx.input(|i| i.pointer.latest_pos());
        if let (Some(photos), Some(over)) = (&dragged, over) {
            if area.contains(over) && ctx.input(|i| i.pointer.any_released()) {
                let photos = photos.clone();
                self.place.dragged = None;
                self.drop_on_map(&photos, over, area);
            }
        }
        // What changed above shows in this frame.
        let placed = if response.drag_stopped() || ctx.input(|i| i.pointer.any_released()) { self.placed() } else { placed };
        if response.hovered() {
            if let Some(factor) = zoom_factor(&ctx, self.wheel_in_lines, 0.0025) {
                let anchor = pointer.unwrap_or(area.center());
                self.map.view.zoom_at(factor, anchor, area);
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

        // The groups of the level the view is at now, after this frame's
        // moves; with few in view they show their photos, with many dots.
        let level = self.update_shown_level(&placed, now);
        let markers = self.markers(&placed, level, area);
        let in_view = markers.iter().filter(|marker| area.contains(marker.at)).count();
        if in_view > DOTS_ABOVE {
            self.map.pictures = false;
        } else if in_view < PICTURES_BELOW {
            self.map.pictures = true;
        }
        let pictures = self.map.pictures;
        let groups = placed.groups.level(level);
        let view = self.map.view;
        let to_screen = |at: [f64; 2]| view.to_screen(at, area);
        // For the panel: the places in view, in the order taken.
        let places = self.level_places(&placed, level);
        let mut seen: Vec<u32> = markers.iter().filter(|marker| area.contains(marker.at)).map(|marker| marker.group).collect();
        seen.sort_by_key(|&group| places.rank[group as usize]);
        self.map.in_view = seen;
        self.map.area = area;

        // In the editor, the other photos as dim dots: one for each few
        // points of the map, however many there are.
        if editing {
            let context = self.context_points();
            let (fill, edge) = (theme::MARKER.gamma_multiply(0.5), theme::MARKER_OUTLINE.gamma_multiply(0.5));
            let mut drawn = HashSet::new();
            for &at in context.iter() {
                let at = to_screen(at);
                if area.contains(at) && drawn.insert(((at.x / 4.) as i32, (at.y / 4.) as i32)) {
                    painter.circle(at, 3., fill, Stroke::new(1.0_f32, edge));
                }
            }
        }
        // Just after the level shown changed, the markers slide (see below):
        // how far they have come.
        let change = self.map.level_change.filter(|change| change.to == level);
        let progress = change.map(|change| ease_out((now - change.started) / SLIDE) as f32);
        let current_photo = current.as_ref().and_then(|current| placed.index.get(current).copied());
        let current_group = current_photo.map(|photo| placed.groups.group_of(level, photo));
        // The open place's markers are outlined; zoomed in, all its parts.
        let opened = match self.map.open.clone().filter(|_| !editing) {
            Some(open) => self.opened_groups(&open, &placed, level),
            None => Rc::default(),
        };
        // The ring around a marker: the open place's in the accent colour;
        // with none open, the shown photo's in white.
        let ring_of = |group: u32| {
            if opened.contains(&group) {
                Some(pal().accent)
            } else if opened.is_empty() && current_group == Some(group) {
                Some(theme::MARKER_RING)
            } else {
                None
            }
        };
        // The route: the places joined in the order the photos were taken,
        // along a dark edge that keeps it apart from the roads of a map, and
        // an arrowhead where each leg reaches its place, which shows the way
        // it runs.
        if self.map.route && placed.located.len() > 1 {
            let line = self.route_groups(&placed, level);
            if line.len() > 1 {
                let points: Vec<Pos2> = line.iter().map(|&group| to_screen(groups[group as usize].at)).collect();
                let reach = |group: u32, direction: Vec2| {
                    marker_reach(groups[group as usize].count as usize, pictures, ring_of(group).is_some(), direction)
                };
                let (lines, arrows) = route_shapes(&line, &points, reach);
                let lines: Vec<[Pos2; 2]> = lines.into_iter().filter(|&[start, end]| Rect::from_two_pos(start, end).expand(3.).intersects(area)).collect();
                let arrows: Vec<[Pos2; 3]> = arrows.into_iter().filter(|arrow| area.expand(ARROW_LENGTH).contains(arrow[0])).collect();
                // While the markers slide into their places, the arrowheads
                // that point at them fade in.
                let opacity = progress.unwrap_or(1.);
                // The dark edge of it all first, then the colour over it, so
                // that a line runs into its arrowhead without a seam.
                for (width, outline, color) in [(5.0_f32, 2.0_f32, theme::ROUTE_EDGE), (3., 0., theme::ROUTE)] {
                    for &segment in &lines {
                        painter.line_segment(segment, Stroke::new(width, color));
                    }
                    let faded = color.gamma_multiply(opacity);
                    for arrow in &arrows {
                        painter.add(egui::Shape::convex_polygon(arrow.to_vec(), faded, Stroke::new(outline, faded)));
                    }
                }
            }
        }

        // Markers: one per group of the level shown.
        let hovered = pointer.filter(|_| carried.is_none()).and_then(|p| marker_at(&markers, pictures, p));
        self.map.hovered_group = hovered.map(|marker| marker.group);
        // Pointed at in the panel: that photo's group, or that group, is
        // marked as if the pointer were on it, and the photo's own spot.
        let pointed_photo = match &self.map.pointed {
            Some(Pointed::Photo(path)) => placed.index.get(path).copied(),
            _ => None,
        };
        let pointed_group = match &self.map.pointed {
            Some(Pointed::Group(group)) => Some(*group),
            _ => pointed_photo.map(|photo| placed.groups.group_of(level, photo)),
        };
        let waiting: HashSet<u32> =
            placed.located.iter().enumerate().filter(|(_, photo)| photo.waits).map(|(i, _)| placed.groups.group_of(level, i)).collect();
        // Just after the level shown changed, the markers slide. Zooming
        // in, the new groups come out of the one they were in; zooming
        // out, the finer groups slide into the coarser one that takes them
        // in, which fades in where it is. A group that stays as it was
        // neither slides nor fades.
        if let (Some(change), Some(progress)) = (change, progress) {
            if change.to < change.from {
                for (index, group) in placed.groups.level(change.from).iter().enumerate() {
                    let into = groups[placed.groups.ancestor(change.from, index as u32, change.to) as usize];
                    let from = to_screen(group.at);
                    if into.count == group.count || !area.expand(PHOTO_MARKER).contains(from) {
                        continue;
                    }
                    let at = from + (to_screen(into.at) - from) * progress;
                    let cover = placed.located[group.cover as usize].path.clone();
                    if pictures {
                        self.paint_photo_marker(&painter, at, &cover, group.count as usize, theme::MARKER, None, 1. - progress);
                    } else {
                        Self::paint_dot_marker(&painter, at, group.count as usize, theme::MARKER, None, 1. - progress);
                    }
                }
            }
            ctx.request_repaint();
        }
        for marker in &markers {
            let (at, opacity) = match (change, progress) {
                (Some(change), Some(progress)) if change.to > change.from => {
                    let parent = placed.groups.ancestor(level, marker.group, change.from);
                    let from = to_screen(placed.groups.level(change.from)[parent as usize].at);
                    (from + (marker.at - from) * progress, 1.)
                }
                (Some(change), Some(progress)) => {
                    let finer = placed.groups.group_of(change.from, marker.cover);
                    let whole = placed.groups.level(change.from)[finer as usize].count as usize == marker.count;
                    (marker.at, if whole { 1. } else { progress })
                }
                _ => (marker.at, 1.),
            };
            // The marker being dragged is drawn at the pointer instead.
            let lifted = self.map.dragging.as_ref().is_some_and(|dragged| dragged.contains(&placed.located[marker.cover].path));
            if lifted {
                continue;
            }
            let ring = ring_of(marker.group);
            let is_hovered = hovered.is_some_and(|h| h.group == marker.group) || pointed_group == Some(marker.group);
            // A position that waits for Apply has its own colour.
            let fill = if waiting.contains(&marker.group) {
                theme::MARKER_PENDING
            } else if is_hovered {
                theme::MARKER_HOVER
            } else {
                theme::MARKER
            };
            if pictures {
                let cover = placed.located[marker.cover].path.clone();
                self.paint_photo_marker(&painter, at, &cover, marker.count, fill, ring, opacity);
            } else {
                Self::paint_dot_marker(&painter, at, marker.count, fill, ring, opacity);
            }
        }
        // Where exactly the shown photo was taken, inside its group, and
        // the photo pointed at in the panel.
        for (photo, fill) in [(current_photo, theme::MARKER_RING), (pointed_photo, theme::MARKER_HOVER)] {
            let Some(photo) = photo.filter(|_| change.is_none()) else {
                continue;
            };
            // Not where the marker is anyway: photos taken on one spot.
            let group = &groups[placed.groups.group_of(level, photo) as usize];
            let spot = to_screen(placed.located[photo].at);
            if group.count > 1 && spot.distance(to_screen(group.at)) > 3. {
                painter.circle(spot, 4., fill, Stroke::new(1.5_f32, theme::MARKER_OUTLINE));
            }
        }
        // The picked row's proposal: the photo its position comes from
        // beside it, or the two it lies between.
        if editing && carried.is_none() {
            if let Some(path) = current.clone() {
                self.paint_proposal(&painter, area, &path);
            }
        }
        if let (Some(photos), Some(over)) = (&carried, over) {
            self.paint_dragged(&ctx, over, photos);
            ctx.request_repaint();
        }
        if response.secondary_clicked() {
            let photos = hovered.map(|marker| placed.paths(level, marker.group)).unwrap_or_default();
            self.map.menu = response.interact_pointer_pos().or(pointer).map(|at| (at, photos));
        }
        if let Some(marker) = hovered {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
            let cover = placed.located[marker.cover].path.clone();
            let thumb = self.ensure_thumb(&cover);
            egui::Tooltip::always_open(ctx.clone(), ui.layer_id(), Id::unique("map-marker-tip"), egui::PopupAnchor::Pointer).gap(12.).show(|ui| {
                if let Some((texture, size)) = thumb {
                    let scale = (160. / size.x).min(110. / size.y);
                    ui.image((texture, size * scale));
                }
                if marker.count == 1 {
                    ui.label(RichText::new(file_name(&cover)).strong());
                    if let Some(date) = self.metadata.get(&cover).and_then(|m| m.get("captured_at")) {
                        ui.label(RichText::new(crate::filters::value_label("captured_at", date)).color(pal().muted));
                    }
                } else {
                    ui.label(RichText::new(tn("filter.photos", marker.count)).strong());
                    // In the editor a click comes closer; on the map it opens them.
                    ui.label(RichText::new(t(if editing { "map.zoom_in" } else { "map.group_hint" })).color(pal().muted));
                }
            });
        }
        // A click opens a group in the panel; the map stays. (In the editor
        // it comes closer, and picks the photo of a group that cannot part.)
        // A double-click comes closer, or shows a single photo alone.
        if response.clicked() {
            match hovered {
                Some(marker) if editing => {
                    if !self.zoom_to_part(&placed, level, marker.group, area) {
                        self.location_pick(placed.located[marker.cover].path.clone());
                    }
                }
                Some(marker) => self.open_group(&placed, level, marker.group, None, false),
                None => {}
            }
        }
        // egui counts on from a click just before elsewhere (a thumbnail):
        // the second of two quick clicks here may come as a third.
        if response.double_clicked() || response.triple_clicked() {
            match hovered {
                Some(_) if editing => {}
                Some(marker) if marker.count == 1 => self.photo_only_from_map(),
                Some(marker) => {
                    self.zoom_to_part(&placed, level, marker.group, area);
                }
                None => {
                    let anchor = pointer.unwrap_or(area.center());
                    self.map.view.zoom_at(2., anchor, area);
                    self.map.level_jump = true;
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

        if placed.located.is_empty() && carried.is_none() {
            let message = if self.meta_done < self.meta_total {
                t("map.reading").to_owned()
            } else if editing {
                t("map.none_list").to_owned()
            } else {
                // Place… in the corner below, or the location editor's key.
                match self.keymap.label(Command::Location) {
                    Some(key) => tf("map.none", &[("key", &key)]),
                    None => t("map.none_no_key").to_owned(),
                }
            };
            let galley = painter.layout_no_wrap(message, FontId::proportional(14.), theme::label_text());
            let bubble = Rect::from_center_size(area.center(), galley.size() + egui::vec2(28., 18.));
            painter.rect_filled(bubble, 8., theme::label_scrim());
            painter.galley(bubble.center() - galley.size() / 2., galley, theme::label_text_strong());
        }

        // The buttons in the top-right corner; what waits for Apply, or an
        // online map that does not come, in the top-left; how many photos
        // are on the map in the bottom-left; credits in the bottom-right.
        let mut zoom_by: Option<f64> = None;
        let mut fit = false;
        let mut choose_layer: Option<Option<TileSource>> = None;
        egui::Area::new(Id::unique("map-corner"))
            .order(egui::Order::Middle)
            .pivot(egui::Align2::RIGHT_TOP)
            .fixed_pos(area.right_top() + egui::vec2(-12., 12.))
            .show(&ctx, |ui| {
                egui::Frame::popup(ui.style()).corner_radius(18).inner_margin(egui::Margin::same(4)).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.;
                    let closer = self.map.view.level() < world::MAX_LEVEL - 0.01;
                    if island_icon(ui, "map-closer", IslandIcon::Plus, t("map.closer"), closer, false).clicked() {
                        zoom_by = Some(2.);
                    }
                    if island_icon(ui, "map-farther", IslandIcon::Minus, t("map.farther"), true, false).clicked() {
                        zoom_by = Some(0.5);
                    }
                    if island_icon(ui, "map-show-all", IslandIcon::ShowAll, t("map.show_all"), true, false).clicked() {
                        fit = true;
                    }
                    let id = Id::unique("map-layers");
                    let open = egui::Popup::is_id_open(ui.ctx(), id);
                    let layers = island_icon(ui, "map-layers-button", IslandIcon::Layers, t("map.layers"), true, open);
                    if layers.clicked() {
                        egui::Popup::toggle_id(ui.ctx(), id);
                    }
                    if let Some(chosen) = self.layers_popup(id, &layers, online) {
                        choose_layer = Some(chosen);
                    }
                });
            });
        let waits = !editing && self.positions_wait();
        if waits || online_down {
            egui::Area::new(Id::unique("map-controls"))
                .order(egui::Order::Middle)
                .fixed_pos(area.min + egui::vec2(12., 12.))
                .show(&ctx, |ui| {
                    egui::Frame::popup(ui.style()).corner_radius(8).inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
                        if waits {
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
        }
        let place_unplaced = self.map_status(&ctx, area, &placed, editing);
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
        if let Some(factor) = zoom_by {
            self.map.view.zoom_at(factor, area.center(), area);
            self.map.level_jump = true;
            self.map.user_moved = true;
        }
        if fit {
            self.fit_located(&placed.located, area);
            self.map.user_moved = false;
        }
        if place_unplaced {
            self.edit_locations_of(placed.unplaced.clone());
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
                self.map.tile_failed.clear();
            }
            self.save_settings();
        }
        response.context_menu(|ui| {
            ui.set_min_width(220.);
            let (at, photos) = self.map.menu.clone().unwrap_or((area.center(), Vec::new()));
            if let Some(clicked) = photos.first() {
                // A marker: its photos, in the panel or closer on the map,
                // and their coordinates.
                if !editing {
                    if self.menu_line(ui, Mark::Icon(IslandIcon::Photo), &tn("map.open_photos", photos.len()), None, true, None) {
                        self.open_photos(photos.clone());
                        ui.close();
                    }
                    if photos.len() > 1 && self.menu_line(ui, Mark::Icon(IslandIcon::Plus), t("map.zoom_to_them"), None, true, None) {
                        let placed = self.placed();
                        self.map_fit_to(photos.iter().filter_map(|path| placed.index.get(path)).map(|&i| placed.located[i].at));
                        ui.close();
                    }
                    ui.separator();
                }
                if let Some(ask) = self.coordinates_menu(&mut menus::Menu::Drawn(ui), clicked, &photos) {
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
            if self.menu_line(ui, Mark::Icon(IslandIcon::ShowAll), t("map.show_all"), None, true, None) {
                let all = self.placed();
                self.fit_located(&all.located, area);
                ui.close();
            }
            if !editing && self.menu_line(ui, Mark::Icon(IslandIcon::Filter), t("map.filter_area"), None, true, None) {
                self.filter_to_area(self.area_between(area.min, area.max, area));
                ui.close();
            }
        });
    }

    /// The popup of the corner's last button: which map, the route, and
    /// where the online maps come from. Returns the map chosen: an online
    /// source, or none for the built-in map.
    fn layers_popup(&mut self, id: Id, button: &egui::Response, online: Option<TileSource>) -> Option<Option<TileSource>> {
        let mut chosen = None;
        egui::Popup::from_response(button)
            .id(id)
            .open_memory(None)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .align(egui::RectAlign::LEFT_START)
            .gap(10.)
            .show(|ui| {
                ui.set_width(300.);
                ui.spacing_mut().item_spacing.y = 6.;
                ui.label(RichText::new(t("map.layers")).strong());
                let segments = [
                    Segment { key: "map-builtin", icon: None, label: t("map.builtin"), hint: Some(t("map.builtin_hint").to_owned()) },
                    Segment { key: "map-streets", icon: None, label: t("map.streets"), hint: Some(t("map.streets_hint").to_owned()) },
                    Segment { key: "map-satellite", icon: None, label: t("map.satellite"), hint: Some(t("map.satellite_hint").to_owned()) },
                ];
                let lit = match online {
                    None => 0,
                    Some(TileSource::Streets) => 1,
                    Some(TileSource::Satellite) => 2,
                };
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.;
                    if let Some(index) = segmented(ui, &segments, Some(lit), true, pal().well) {
                        chosen = Some([None, Some(TileSource::Streets), Some(TileSource::Satellite)][index]);
                    }
                });
                if switch_line(ui, t("map.route"), self.map.route) {
                    self.map.route = !self.map.route;
                }
                ui.label(RichText::new(t("map.route_hint")).size(theme::SMALL).color(pal().muted));
                ui.separator();
                ui.label(RichText::new(t("map.tiles_note")).size(theme::SMALL).color(pal().muted));
            });
        chosen
    }
    /// The line in the bottom-left corner: how many of the photos shown
    /// are on the map, and how many have no position yet, with the way to
    /// place them. Returns whether that was asked for.
    fn map_status(&mut self, ctx: &Context, area: Rect, placed: &Placed, editing: bool) -> bool {
        let listed = self.place.editor.as_ref().filter(|_| editing).map_or(self.visible.len(), |editor| editor.photos.len());
        let located = placed.located.len();
        // The editor's bar above the map says how many photos it has and
        // how many of them have no position.
        if listed == 0 || editing {
            return false;
        }
        let mut place = false;
        egui::Area::new(Id::unique("map-status"))
            .order(egui::Order::Middle)
            .pivot(egui::Align2::LEFT_BOTTOM)
            .fixed_pos(area.left_bottom() + egui::vec2(12., -12.))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).corner_radius(16).inner_margin(egui::Margin::symmetric(10, 2)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.;
                        let on_map = if located == listed {
                            tn("map.all_on_map", listed)
                        } else {
                            tnf("map.on_map", listed, &[("located", &lang::count(located))])
                        };
                        // A fixed height, the same with the button and without.
                        ui.allocate_exact_size(egui::vec2(0., 28.), Sense::hover());
                        ui.label(RichText::new(on_map).size(theme::SMALL).color(pal().text_soft));
                        // The editor's list says it for its photos.
                        if !editing && !placed.unplaced.is_empty() {
                            ui.label(RichText::new("·").size(theme::SMALL).color(pal().muted));
                            ui.label(RichText::new(tn("position.unplaced", placed.unplaced.len())).size(theme::SMALL).color(pal().text_soft));
                            if island_text(ui, "map-place", t("map.place"), 60., false).on_hover_text(t("map.place_hint")).clicked() {
                                place = true;
                            }
                        }
                    });
                });
            });
        place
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
        // The whole world, rendered once while the map rests.
        if self.map.land_overview.is_none() && !moving && self.map.land.is_some() {
            let rect = Rect::from_min_size(Pos2::ZERO, Vec2::splat(LAND_OVERVIEW));
            let view = MapView { center: [0.5, 0.5], scale: f64::from(LAND_OVERVIEW) };
            let image = world::rasterize_land(&view, rect, 1., theme::NO_TINT);
            self.map.land_overview = Some(ctx.load_texture("map-land-overview", image, TextureOptions::LINEAR));
        }
        let mut covered = Rect::NOTHING;
        if let Some((view, rect, texture)) = &self.map.land {
            let top_left = self.map.view.to_screen(view.to_world(rect.min, *rect), area);
            let bottom_right = self.map.view.to_screen(view.to_world(rect.max, *rect), area);
            covered = Rect::from_min_max(top_left, bottom_right);
            painter.image(texture.id(), covered, Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.)), pal().map_land);
        }
        // Where that rendering does not reach (the map zoomed out or moved
        // since), the whole world's stands in until it is rendered anew.
        if let Some(overview) = &self.map.land_overview {
            for strip in uncovered(area, covered) {
                let (a, b) = (self.map.view.to_world(strip.min, area), self.map.view.to_world(strip.max, area));
                let (a, b) = (a.map(|v| v.clamp(0., 1.)), b.map(|v| v.clamp(0., 1.)));
                if b[0] > a[0] && b[1] > a[1] {
                    let screen = Rect::from_min_max(self.map.view.to_screen(a, area), self.map.view.to_screen(b, area));
                    let uv = Rect::from_min_max(egui::pos2(a[0] as f32, a[1] as f32), egui::pos2(b[0] as f32, b[1] as f32));
                    painter.image(overview.id(), screen, uv, pal().map_land);
                }
            }
        }
    }

    /// Online tiles at the view's level (at most the source's finest, shown
    /// enlarged beyond it). Where one is still to come, the tiles here stand
    /// in for it, and once it comes it fades in over them. Returns whether
    /// every tile in view failed to load (offline, or the server refuses).
    fn paint_tiles(&mut self, painter: &egui::Painter, area: Rect, ctx: &Context, source: TileSource) -> bool {
        let map = &mut self.map;
        if map.tiles.is_none() {
            let repaint = ctx.clone();
            let cache = crate::tiles::cache_dir();
            map.tiles = Some(TileLoader::new(cache, move || repaint.request_repaint()));
        }
        map.tile_frame += 1;
        let frame = map.tile_frame;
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
                        map.tile_textures.insert(fetched.key, MapTile { texture, arrived: Instant::now(), painted: frame });
                    }
                    Err(_) => {
                        map.tile_failed.insert(fetched.key, Instant::now());
                    }
                }
            }
        }
        // Too many on the graphics card: those painted longest ago go.
        if map.tile_textures.len() > TILE_TEXTURES {
            let excess = map.tile_textures.len() - TILE_TEXTURES;
            let mut by_age: Vec<(u64, TileKey)> = map.tile_textures.iter().map(|(key, tile)| (tile.painted, *key)).collect();
            by_age.sort_unstable_by_key(|(painted, _)| *painted);
            for (_, key) in by_age.into_iter().take(excess) {
                map.tile_textures.remove(&key);
            }
        }
        let level = map.view.level().round().clamp(0., world::MAX_LEVEL) as u8;
        let level = level.min(source.max_level());
        let failed_recently = |failed: &HashMap<TileKey, Instant>, key: &TileKey| {
            failed.get(key).is_some_and(|at| at.elapsed() < TILE_TRIED_AGAIN)
        };
        // First the backdrop: the few coarser tiles that cover the view,
        // kept while in view.
        let mut wanted = Vec::new();
        let coarse = level.saturating_sub(BACKDROP_UP);
        if coarse < level {
            for (x, y) in world::tiles_in_view(&map.view, area, coarse) {
                let key = TileKey { source, level: coarse, x, y };
                match map.tile_textures.get_mut(&key) {
                    Some(tile) => tile.painted = frame,
                    None if !failed_recently(&map.tile_failed, &key) => wanted.push(key),
                    None => {}
                }
            }
        }
        let (mut shown, mut failed, mut fading) = (0, 0, false);
        let full = Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.));
        for (x, y) in world::tiles_in_view(&map.view, area, level) {
            let key = TileKey { source, level, x, y };
            shown += 1;
            let rect = world::tile_rect(&map.view, area, level, x, y);
            let opacity = map.tile_textures.get(&key).map(|tile| (tile.arrived.elapsed().as_secs_f32() / TILE_FADE.as_secs_f32()).min(1.));
            if opacity.is_none_or(|opacity| opacity < 1.) {
                paint_stand_in(painter, &mut map.tile_textures, key, rect, frame);
            }
            if let (Some(opacity), Some(tile)) = (opacity, map.tile_textures.get_mut(&key)) {
                tile.painted = frame;
                fading |= opacity < 1.;
                painter.image(tile.texture.id(), rect, full, theme::NO_TINT.gamma_multiply(opacity));
            } else if failed_recently(&map.tile_failed, &key) {
                failed += 1;
            } else {
                wanted.push(key);
            }
        }
        if fading {
            ctx.request_repaint();
        }
        if failed > 0 {
            ctx.request_repaint_after(TILE_TRIED_AGAIN);
        }
        if let Some(loader) = &map.tiles {
            // Not while the map is dragged: tiles scrolled past are never fetched.
            if !ctx.input(|i| i.pointer.any_down()) {
                loader.want(wanted);
            }
        }
        failed > 0 && failed == shown
    }
}

/// What stands in for a tile still to come: the nearest coarser tile here,
/// cut to its part, and over that the finer tiles here (from before the map
/// zoomed out). Those used count as painted in this frame.
fn paint_stand_in(painter: &egui::Painter, tiles: &mut HashMap<TileKey, MapTile>, key: TileKey, rect: Rect, frame: u64) {
    for up in 1..=STAND_IN_UP.min(key.level) {
        let parent = TileKey { level: key.level - up, x: key.x >> up, y: key.y >> up, ..key };
        if let Some(tile) = tiles.get_mut(&parent) {
            tile.painted = frame;
            let n = f32::from(1u16 << up);
            let (dx, dy) = ((key.x & ((1 << up) - 1)) as f32, (key.y & ((1 << up) - 1)) as f32);
            let uv = Rect::from_min_size(egui::pos2(dx / n, dy / n), egui::vec2(1. / n, 1. / n));
            painter.image(tile.texture.id(), rect, uv, theme::NO_TINT);
            break;
        }
    }
    let full = Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.));
    // The finest first, so the nearer level ends on top.
    for down in (1..=STAND_IN_DOWN).rev() {
        if key.level + down > key.source.max_level() {
            continue;
        }
        let n = 1u32 << down;
        let part = rect.size() / n as f32;
        for dy in 0..n {
            for dx in 0..n {
                let child = TileKey { level: key.level + down, x: key.x * n + dx, y: key.y * n + dy, ..key };
                if let Some(tile) = tiles.get_mut(&child) {
                    tile.painted = frame;
                    let min = rect.min + egui::vec2(part.x * dx as f32, part.y * dy as f32);
                    painter.image(tile.texture.id(), Rect::from_min_size(min, part), full, theme::NO_TINT);
                }
            }
        }
    }
}

/// The parts of `area` outside `covered`: up to four strips, none thinner
/// than half a point.
fn uncovered(area: Rect, covered: Rect) -> Vec<Rect> {
    let inside = covered.intersect(area);
    if !inside.is_positive() {
        return vec![area];
    }
    let strips = [
        Rect::from_min_max(area.min, egui::pos2(area.right(), inside.top())),
        Rect::from_min_max(egui::pos2(area.left(), inside.bottom()), area.max),
        Rect::from_min_max(egui::pos2(area.left(), inside.top()), egui::pos2(inside.left(), inside.bottom())),
        Rect::from_min_max(egui::pos2(inside.right(), inside.top()), egui::pos2(area.right(), inside.bottom())),
    ];
    strips.into_iter().filter(|strip| strip.width() >= 0.5 && strip.height() >= 0.5).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the view's own land rendering no longer reaches, after zooming
    /// out or moving, is filled by strips that overlap neither it nor each
    /// other.
    /// The route shows which way it runs: an arrowhead where each leg
    /// reaches its place, its tip just under the marker's edge, and the line
    /// ends inside it. A stretch taken both ways is drawn once with one at
    /// each end; one too short for an arrowhead is drawn whole.
    #[test]
    fn arrowheads_show_which_way_the_route_runs() {
        let places = [egui::pos2(0., 0.), egui::pos2(100., 0.), egui::pos2(100., 30.)];
        // There and back, there again, then a step too short.
        let line = [0, 1, 0, 1, 2];
        let points: Vec<Pos2> = line.iter().map(|&group| places[group as usize]).collect();
        // Dots of one photo each, which reach 7.5 points from their middle.
        let (lines, arrows) = route_shapes(&line, &points, |_, direction| marker_reach(1, false, false, direction));
        assert_eq!(
            arrows,
            [
                [egui::pos2(93.5, 0.), egui::pos2(82.5, 6.), egui::pos2(82.5, -6.)],
                [egui::pos2(6.5, 0.), egui::pos2(17.5, -6.), egui::pos2(17.5, 6.)],
            ]
        );
        assert_eq!(lines, [[egui::pos2(14.5, 0.), egui::pos2(85.5, 0.)], [places[1], places[2]]]);
        // A photo's frame reaches 21 points from its middle sideways, less
        // on the diagonal than a square would, as its corners are rounded,
        // and its ring 25; a dot's ring 4 more than the dot.
        assert_eq!(marker_reach(5, true, false, Vec2::X), 21.);
        assert_eq!(marker_reach(5, true, true, -Vec2::Y), 25.);
        let diagonal = Vec2::splat(std::f32::consts::FRAC_1_SQRT_2);
        assert!((marker_reach(5, true, false, diagonal) - (16. * std::f32::consts::SQRT_2 + 5.)).abs() < 0.01);
        assert_eq!(marker_reach(1, false, true, Vec2::Y), 11.5);
        // Between two photos, a stretch needs room for the frames as well.
        let photos = [egui::pos2(0., 0.), egui::pos2(55., 0.)];
        let (lines, arrows) = route_shapes(&[0, 1], &photos, |_, direction| marker_reach(1, true, false, direction));
        assert!(arrows.is_empty());
        assert_eq!(lines, [photos]);
    }

    #[test]
    fn the_strips_left_uncovered_fill_the_rest_of_the_map() {
        let area = Rect::from_min_size(egui::pos2(10., 20.), egui::vec2(800., 600.));
        let covered = Rect::from_min_max(egui::pos2(200., 150.), egui::pos2(600., 500.));
        let strips = uncovered(area, covered);
        assert_eq!(strips.len(), 4);
        let total: f32 = strips.iter().map(|strip| strip.area()).sum::<f32>() + covered.area();
        assert!((total - area.area()).abs() < 0.5, "{total}");
        for (index, strip) in strips.iter().enumerate() {
            assert!(!strip.intersect(covered).is_positive());
            assert!(strips[index + 1..].iter().all(|other| !strip.intersect(*other).is_positive()));
        }
        // Just rendered: nothing left. Zoomed out so far that it is gone, or
        // not rendered yet: all of it.
        assert!(uncovered(area, area).is_empty());
        assert_eq!(uncovered(area, Rect::NOTHING), vec![area]);
        // Moved sideways: one strip.
        let moved = area.translate(egui::vec2(100., 0.));
        assert_eq!(uncovered(area, moved), vec![Rect::from_min_max(area.min, egui::pos2(110., area.bottom()))]);
    }

    /// A tile still to come: the nearest coarser tile here stands in for
    /// it, cut to its part, and over that the finer ones here (after the
    /// map zoomed out). Only those count as painted.
    #[test]
    fn tiles_here_stand_in_for_one_still_to_come() {
        let key = TileKey { source: TileSource::Streets, level: 10, x: 6, y: 9 };
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(256., 256.));
        let ctx = Context::default();
        let mut tiles = HashMap::new();
        let output = ctx.run_ui(egui::RawInput::default(), |ui| {
            for other in [
                // Three levels up, two up, one of the four one down, and a
                // neighbour.
                TileKey { level: 7, x: 0, y: 1, ..key },
                TileKey { level: 8, x: 1, y: 2, ..key },
                TileKey { level: 11, x: 13, y: 18, ..key },
                TileKey { level: 10, x: 7, y: 9, ..key },
            ] {
                let image = egui::ColorImage::new([1, 1], vec![Color32::WHITE]);
                let texture = ui.ctx().load_texture(format!("{other:?}"), image, TextureOptions::LINEAR);
                tiles.insert(other, MapTile { texture, arrived: Instant::now(), painted: 0 });
            }
            paint_stand_in(ui.painter(), &mut tiles, key, rect, 7);
        });
        let mut painted: Vec<TileKey> = tiles.iter().filter(|(_, tile)| tile.painted == 7).map(|(key, _)| *key).collect();
        painted.sort_by_key(|key| key.level);
        assert_eq!(painted, [TileKey { level: 8, x: 1, y: 2, ..key }, TileKey { level: 11, x: 13, y: 18, ..key }]);
        let images: Vec<(Rect, Rect)> = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Mesh(mesh) if mesh.vertices.len() == 4 => Some((
                    Rect::from_min_max(mesh.vertices[0].pos, mesh.vertices[3].pos),
                    Rect::from_min_max(mesh.vertices[0].uv, mesh.vertices[3].uv),
                )),
                _ => None,
            })
            .collect();
        let full = Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.));
        assert_eq!(
            images,
            [
                (rect, Rect::from_min_max(egui::pos2(0.5, 0.25), egui::pos2(0.75, 0.5))),
                (Rect::from_min_max(egui::pos2(128., 0.), egui::pos2(256., 128.)), full),
            ]
        );
    }
}
