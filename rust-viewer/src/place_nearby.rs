//! Positions proposed from nearby photos, put to the user in the location
//! editor. `nearby.rs` works them out; here each one becomes a position that
//! waits for Apply (see `place.rs`), with a note of the photo it comes from.
//!
//! A pair of numbers tells nobody whether a proposal is right, so the editor
//! shows the photo the position comes from beside the photo it is for, says
//! how much earlier or later it was taken, and draws both on the map. Each
//! proposal can be left out, and taken again, before Apply.

use super::*;
use crate::dialogs::button;
use crate::gps::Position;
use crate::lang::tnf;
use crate::nearby::{self, Shot, Source};

/// The photo a position comes from, beside the map: the box its picture is
/// fitted into.
const SOURCE_PICTURE: Vec2 = egui::vec2(118., 79.);
/// On the map, how far apart the markers of a pair are drawn when their
/// places are one spot, or too close to tell apart: the room between two.
const PAIR_ROOM: f32 = 30.;

/// A photo a proposed position comes from.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Origin {
    pub photo: PathBuf,
    pub at: Position,
    /// How long after the photo the position is for it was taken; before
    /// it, when negative.
    pub seconds: i64,
}
/// A position proposed for a photo.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Proposed {
    pub position: Position,
    /// One photo, or the one before and the one after.
    pub from: Vec<Origin>,
    /// Left out: nothing waits for the photo.
    pub left: bool,
}
/// What was proposed in the open folder, until Apply or Discard.
#[derive(Default)]
pub(super) struct Nearby {
    proposals: HashMap<PathBuf, Proposed>,
    /// Photos the last run found no photo with a position near, and the
    /// time limit (minutes) it ran with.
    nothing: HashSet<PathBuf>,
    minutes: u32,
    /// Asked for while the folder's details were still being read: the
    /// photos to propose for once they are.
    wanted: Option<Vec<PathBuf>>,
    /// For the thumbnails' symbol: the photos of the folder that could get
    /// a proposal, each with the photos it would come from, and what they
    /// were worked out for.
    could: HashMap<PathBuf, Vec<Origin>>,
    could_for: Option<CouldFor>,
}
impl Nearby {
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}
/// What the photos that could get a proposal depend on: the folder's scan,
/// the positions, how many details are read, the photos, the time limit.
type CouldFor = (u64, u64, usize, usize, u32);

/// "3 min later", "20 s earlier": when a photo was taken, seen from another.
fn when_text(seconds: i64) -> String {
    let apart = seconds.unsigned_abs();
    let key = match (seconds, apart < 60) {
        (0, _) => return t("nearby.same_time").to_owned(),
        (1.., true) => "nearby.later_s",
        (1.., false) => "nearby.later_min",
        (_, true) => "nearby.earlier_s",
        (_, false) => "nearby.earlier_min",
    };
    let count = if apart < 60 { apart } else { (apart + 30) / 60 };
    tf(key, &[("count", &lang::count(count as usize))])
}
/// A photo's name without its ending, for the list's narrow column.
fn short_name(path: &Path) -> String {
    path.file_stem().map_or_else(|| file_name(path), |stem| stem.to_string_lossy().into_owned())
}

/// What the matching needs of one photo, from its details as the folder's
/// index has them. Its position is the one in the file.
fn shot_of(data: Option<&Metadata>) -> Shot<'_> {
    let text = |key: &str| data.and_then(|data| data.get(key)).map_or("", String::as_str);
    Shot { camera: text("camera"), serial: text("camera_serial"), taken: nearby::seconds(text("captured_at")), position: data.and_then(place::position_in) }
}

/// The photos a proposal comes from: one, or the earlier and the later.
fn origins(proposal: &nearby::Proposal, shots: &[Shot], folder: &[PathBuf]) -> Vec<Origin> {
    let origin = |photo: usize, seconds: i64| shots[photo].position.map(|at| Origin { photo: folder[photo].clone(), at, seconds });
    match proposal.source {
        Source::One { photo, seconds } => origin(photo, seconds).into_iter().collect(),
        Source::Between { before, earlier, after, later } => origin(before, earlier).into_iter().chain(origin(after, later)).collect(),
    }
}

/// Where a pair is drawn on the map: the photo the position is for stays on
/// its spot; the photos it comes from are on theirs when the two of them
/// are far enough apart to be told from each other, else beside it, the
/// earlier one on its left and the later one on its right. `origins` are
/// their spots and how many seconds after the photo each was taken. Returns
/// their places and whether they were moved beside the photo.
fn pair_places(target: Pos2, origins: &[(Pos2, i64)], marker: f32) -> (Vec<Pos2>, bool) {
    let step = marker + PAIR_ROOM;
    let apart = origins.len() == 2 && origins[0].0.distance(origins[1].0) >= 2. * step;
    if apart {
        return (origins.iter().map(|(at, _)| *at).collect(), false);
    }
    let beside = origins.iter().map(|(_, seconds)| target + egui::vec2(if *seconds < 0 { -step } else { step }, 0.)).collect();
    (beside, true)
}

impl PhotoApp {
    /// The proposal for a photo, while it stands: its position still waits
    /// as proposed, or it was left out and the photo has none.
    pub(super) fn proposal_of(&self, path: &Path) -> Option<&Proposed> {
        let proposed = self.place.nearby.proposals.get(path)?;
        let waits = self.place.pending.get(path);
        let stands = if proposed.left { waits.is_none() && self.stored_position(path).is_none() } else { waits == Some(&Some(proposed.position)) };
        stands.then_some(proposed)
    }
    fn details_being_read(&self) -> bool {
        self.record_pass || self.meta_done < self.meta_total
    }

    /// The menu entry and Propose beside the coordinates: proposals for the
    /// chosen photos only, shown in the location editor, which opens for it
    /// (as Edit location does). The button under the editor's list is the
    /// one for all its photos.
    pub(super) fn ask_nearby(&mut self, targets: Vec<PathBuf>) {
        let chosen = if targets.is_empty() { self.keyword_targets() } else { targets };
        // The editor opens for them, or they join the list of the open one.
        let listed = self.place.editor.as_ref().is_some_and(|editor| chosen.iter().all(|photo| editor.photos.contains(photo)));
        if !listed {
            self.open_location_editor(chosen.clone());
        }
        if self.place.editor.is_some() {
            // Asked for by name, a proposal that was left out is taken again.
            self.place.nearby.proposals.retain(|path, proposed| !(proposed.left && chosen.contains(path)));
            self.propose_nearby(chosen);
        }
    }
    /// Propose positions for those of `photos` that have none, from the
    /// folder's photos. Nothing is written: what is proposed waits for Apply.
    pub(super) fn propose_nearby(&mut self, photos: Vec<PathBuf>) {
        if !self.settings.preferences.write_xmp {
            self.notice(t("position.read_only"));
            return;
        }
        // Every photo of the folder can be the one a position comes from.
        self.ensure_index();
        if self.details_being_read() {
            self.place.nearby.wanted = Some(photos);
            self.notice(t("nearby.reading"));
            return;
        }
        self.run_nearby(&photos);
    }
    /// Each frame: proposals asked for while the folder was being read.
    pub(super) fn nearby_frame(&mut self) {
        if self.place.nearby.wanted.is_some() && !self.details_being_read() {
            if let Some(photos) = self.place.nearby.wanted.take() {
                self.run_nearby(&photos);
            }
        }
        // What can be proposed changed under a filter that asks for it.
        if self.could_up_to_date() && self.filter.asks_proposable() {
            self.apply_filter(None);
        }
    }
    /// The photos that could get a proposal, for the hollow pin on their
    /// thumbnails and the filter's "can be proposed": worked out when one
    /// of the two is in use and something they depend on changed. Nothing
    /// is proposed by this. `true`: other photos than before.
    pub(super) fn could_up_to_date(&mut self) -> bool {
        let preferences = &self.settings.preferences;
        if !(preferences.gps_markers || self.filter.asks_proposable()) || !preferences.write_xmp {
            let had = !self.place.nearby.could.is_empty();
            self.place.nearby.could.clear();
            self.place.nearby.could_for = None;
            return had;
        }
        // While details are still coming in, what is known stays.
        if self.details_being_read() {
            return false;
        }
        let minutes = preferences.nearby_minutes.clamp(1, crate::persistence::NEARBY_MINUTES_MOST);
        let key: CouldFor = (self.scan_token, self.positions_rev, self.metadata.len(), self.paths.len(), minutes);
        if self.place.nearby.could_for == Some(key) {
            return false;
        }
        let could: HashMap<PathBuf, Vec<Origin>> = {
            let folder = &self.paths;
            let shots: Vec<Shot> = folder.iter().map(|path| shot_of(self.metadata.get(path))).collect();
            nearby::propose(&shots, i64::from(minutes) * 60)
                .into_iter()
                // A photo whose position waits shows the filled pin; the
                // thumbnail decides that, so nothing here depends on it.
                .filter(|proposal| review_xmp::storage(&folder[proposal.photo]) != Storage::LibraryOnly)
                .map(|proposal| (folder[proposal.photo].clone(), origins(&proposal, &shots, folder)))
                .filter(|(_, from)| !from.is_empty())
                .collect()
        };
        let changed = could.len() != self.place.nearby.could.len() || could.keys().any(|photo| !self.place.nearby.could.contains_key(photo));
        self.place.nearby.could = could;
        self.place.nearby.could_for = Some(key);
        changed
    }
    /// The photos a proposal for `path` would come from, if it has no
    /// position and could get one (while the thumbnails' symbols are on).
    pub(super) fn could_propose(&self, path: &Path) -> Option<&[Origin]> {
        self.place.nearby.could.get(path).map(Vec::as_slice)
    }
    /// The hover text of the hollow pin.
    pub(super) fn could_propose_hint(from: &[Origin]) -> String {
        match from {
            [one] => tf("nearby.could_from", &[("file", &short_name(&one.photo)), ("when", &when_text(one.seconds))]),
            [first, second, ..] => tf("nearby.could_between", &[("first", &short_name(&first.photo)), ("second", &short_name(&second.photo))]),
            [] => String::new(),
        }
    }
    fn run_nearby(&mut self, photos: &[PathBuf]) {
        let minutes = self.settings.preferences.nearby_minutes.clamp(1, crate::persistence::NEARBY_MINUTES_MOST);
        let folder = self.paths.clone();
        let asked: HashSet<&PathBuf> = photos.iter().collect();
        // The photos a proposal can go to: no position in the file, and none
        // waiting other than an earlier proposal, which is worked out anew.
        let mut open: HashSet<usize> = HashSet::new();
        let mut left: HashSet<usize> = HashSet::new();
        for (index, path) in folder.iter().enumerate() {
            if !asked.contains(path) || !self.metadata.contains_key(path) || self.stored_position(path).is_some() {
                continue;
            }
            let earlier = self.proposal_of(path).map(|proposed| proposed.left);
            let moving = self.transferring.as_ref().is_some_and(|moving| moving.contains(path));
            let holds = review_xmp::storage(path) != Storage::LibraryOnly;
            if holds && !moving && (earlier.is_some() || !self.place.pending.contains_key(path)) {
                open.insert(index);
                if earlier == Some(true) {
                    left.insert(index);
                }
            }
        }
        for &index in &open {
            let path = &folder[index];
            if self.place.nearby.proposals.remove(path).is_some_and(|earlier| !earlier.left) {
                self.place.pending.remove(path);
            }
            self.place.nearby.nothing.remove(path);
        }

        // Only positions that are in the files count: one that waits, typed
        // or proposed, is not passed on to another photo.
        let found: Vec<(usize, Proposed)> = {
            let shots: Vec<Shot> = folder.iter().map(|path| shot_of(self.metadata.get(path))).collect();
            nearby::propose(&shots, i64::from(minutes) * 60)
                .into_iter()
                .filter(|proposal| open.contains(&proposal.photo))
                .filter_map(|proposal| {
                    let from = origins(&proposal, &shots, &folder);
                    (!from.is_empty()).then(|| (proposal.photo, Proposed { position: proposal.position, from, left: left.contains(&proposal.photo) }))
                })
                .collect()
        };
        let (wanted, proposed) = (open.len(), found.len());
        for (index, entry) in found {
            open.remove(&index);
            if !entry.left {
                self.place.pending.insert(folder[index].clone(), Some(entry.position));
            }
            self.place.nearby.proposals.insert(folder[index].clone(), entry);
        }
        self.place.nearby.nothing.extend(open.iter().map(|&index| folder[index].clone()));
        self.place.nearby.minutes = minutes;
        self.waiting_changed();

        let within = lang::count(minutes as usize);
        let message = match (wanted, proposed) {
            (0, _) => t("nearby.no_photo").to_owned(),
            (_, 0) => tnf("nearby.unmatched", wanted, &[("minutes", &within)]),
            _ if proposed == wanted => tn("nearby.proposed", proposed),
            _ => format!("{} · {}", tn("nearby.proposed", proposed), tnf("nearby.unmatched", wanted - proposed, &[("minutes", &within)])),
        };
        self.notice(message);
        // The editor goes to the first proposal of its list, unless the
        // picked row has one itself.
        let picked = self.place.editor.as_ref().and_then(|editor| editor.active.as_ref()).is_some_and(|active| self.proposal_of(active).is_some());
        let listed = self.place.editor.as_ref().and_then(|editor| editor.photos.iter().find(|photo| self.proposal_of(photo).is_some()).cloned());
        if let Some(path) = listed.filter(|_| !picked) {
            self.location_pick(path);
        }
        if let Some(editor) = &mut self.place.editor {
            editor.go = Some(false);
        }
    }
    /// Drop a proposal: nothing waits for the photo. It can be taken again.
    pub(super) fn leave_proposal(&mut self, path: &Path) {
        if self.proposal_of(path).is_some_and(|proposed| !proposed.left) {
            self.place.pending.remove(path);
            if let Some(proposed) = self.place.nearby.proposals.get_mut(path) {
                proposed.left = true;
            }
            self.waiting_changed();
        }
    }
    /// Take a proposal that was left out: its position waits again.
    pub(super) fn take_proposal(&mut self, path: &Path) {
        let Some(position) = self.proposal_of(path).filter(|proposed| proposed.left).map(|proposed| proposed.position) else {
            return;
        };
        if self.transferring.as_ref().is_some_and(|moving| moving.contains(path)) {
            self.notice(t("transfer.busy"));
            return;
        }
        self.place.pending.insert(path.to_path_buf(), Some(position));
        if let Some(proposed) = self.place.nearby.proposals.get_mut(path) {
            proposed.left = false;
        }
        self.waiting_changed();
    }

    /// What the editor's list says of a photo's proposal, in place of
    /// "Changed, not applied" or "No position".
    pub(super) fn proposal_status(&self, path: &Path) -> Option<(String, Color32)> {
        match self.proposal_of(path) {
            Some(proposed) if proposed.left => Some((t("nearby.status_left").to_owned(), pal().muted)),
            Some(proposed) => {
                let text = match proposed.from.as_slice() {
                    [one] => tf("nearby.status_from", &[("file", &short_name(&one.photo)), ("when", &when_text(one.seconds))]),
                    [before, after, ..] => tf("nearby.status_between", &[("first", &short_name(&before.photo)), ("second", &short_name(&after.photo))]),
                    [] => return None,
                };
                Some((text, theme::pending()))
            }
            None if self.place.nearby.nothing.contains(path) && self.position_of(path).is_none() => {
                Some((tf("nearby.status_none", &[("minutes", &lang::count(self.place.nearby.minutes as usize))]), pal().muted))
            }
            None => None,
        }
    }

    /// Beside the map, under the picked photo: the photo its proposed
    /// position comes from (or the two it lies between), how much earlier or
    /// later each was taken, the city when the photo names one, and the
    /// button that leaves the proposal out or takes it again.
    pub(super) fn proposal_details(&mut self, ui: &mut egui::Ui, path: &Path) {
        let Some(proposed) = self.proposal_of(path).cloned() else {
            return;
        };
        let mut pressed = false;
        egui::Frame::new()
            .fill(pal().tint(10))
            .stroke(Stroke::new(1.0_f32, pal().faint))
            .corner_radius(8)
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let (title, color) = if proposed.left { (t("nearby.left_title"), pal().muted) } else { (t("nearby.title"), theme::pending()) };
                ui.label(RichText::new(title).size(theme::SMALL).strong().color(color));
                if proposed.from.len() > 1 {
                    ui.label(RichText::new(t("nearby.between_note")).size(theme::SMALL).color(pal().muted));
                }
                ui.add_space(6.);
                for origin in &proposed.from {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.;
                        let (frame, _) = ui.allocate_exact_size(SOURCE_PICTURE, Sense::hover());
                        ui.painter().rect_filled(frame, 3., pal().well);
                        if let Some((texture, size)) = self.ensure_thumb(&origin.photo) {
                            let scale = (frame.width() / size.x).min(frame.height() / size.y);
                            let picture = Rect::from_center_size(frame.center(), size * scale);
                            ui.painter().image(texture, picture, Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.)), theme::NO_TINT);
                        }
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.;
                            ui.add_space(4.);
                            ui.add(egui::Label::new(RichText::new(file_name(&origin.photo)).size(theme::SMALL).strong().color(pal().text)).truncate());
                            let taken = tf("nearby.taken", &[("when", &when_text(origin.seconds))]);
                            ui.label(RichText::new(taken).size(theme::SMALL).color(pal().text_soft));
                            let city = self.metadata.get(&origin.photo).and_then(|data| data.get("city")).map(|city| city.trim()).filter(|city| !city.is_empty());
                            if let Some(city) = city {
                                ui.add(egui::Label::new(RichText::new(city).size(theme::SMALL).color(pal().muted)).truncate());
                            }
                        });
                    });
                    ui.add_space(6.);
                }
                let (label, hint) = if proposed.left {
                    (t("nearby.take"), t("nearby.take_hint"))
                } else {
                    (t("nearby.leave"), t("nearby.leave_hint"))
                };
                pressed = ui.add(button(label)).on_hover_text(hint).clicked();
            });
        ui.add_space(10.);
        if pressed {
            if proposed.left {
                self.take_proposal(path);
            } else {
                self.leave_proposal(path);
            }
        }
    }

    /// The world positions of a photo's proposal: its own, and those of the
    /// photos it comes from. The map goes to them when the row is picked.
    pub(super) fn proposal_points(&self, path: &Path) -> Option<([f64; 2], Vec<[f64; 2]>)> {
        let proposed = self.proposal_of(path)?;
        let world = |position: Position| crate::world::project(position.latitude(), position.longitude());
        Some((world(proposed.position), proposed.from.iter().map(|origin| world(origin.at)).collect()))
    }
    /// How far apart on screen two photos a position lies between have to
    /// be for the map to show each on its own spot.
    pub(super) fn pair_apart() -> f32 {
        2. * (map::PHOTO_MARKER + PAIR_ROOM)
    }
    /// On the editor's map, the picked row's proposal as a pair: the photo
    /// the position is for in the colour of what waits, ringed as the picked
    /// row; the photo it comes from in the markers' usual colour. A copied
    /// position is on the very spot of its source, so the source is drawn
    /// beside it with an arrow; two photos far enough apart stay on their
    /// spots, joined by a line the photo lies on.
    pub(super) fn paint_proposal(&mut self, painter: &egui::Painter, area: Rect, path: &Path) {
        let Some(proposed) = self.proposal_of(path).cloned() else {
            return;
        };
        let view = self.map.view;
        let screen = |position: Position| view.to_screen(crate::world::project(position.latitude(), position.longitude()), area);
        let target = screen(proposed.position);
        let spots: Vec<(Pos2, i64)> = proposed.from.iter().map(|origin| (screen(origin.at), origin.seconds)).collect();
        let (places, beside) = pair_places(target, &spots, map::PHOTO_MARKER);
        let (edge, colour) = (theme::MARKER_OUTLINE, theme::MARKER_PENDING);
        for &from in &places {
            let length = from.distance(target);
            if length < 1. {
                continue;
            }
            let direction = (target - from) / length;
            if beside {
                // From the edge of the one to the ring of the other.
                let tip = target - direction * (map::PHOTO_MARKER / 2. + 8.);
                let start = from + direction * (map::PHOTO_MARKER / 2. + 3.);
                let head = map::arrowhead(tip, direction);
                let end = tip - direction * 8.;
                painter.line_segment([start, end], Stroke::new(5.0_f32, edge));
                painter.add(egui::Shape::convex_polygon(head.to_vec(), colour, Stroke::new(1.5_f32, edge)));
                painter.line_segment([start, end], Stroke::new(2.5_f32, colour));
            } else {
                painter.line_segment([from, target], Stroke::new(5.0_f32, edge));
                painter.extend(egui::Shape::dashed_line(&[from, target], Stroke::new(2.5_f32, colour), 7., 5.));
            }
        }
        for (origin, at) in proposed.from.iter().zip(&places) {
            self.paint_photo_marker(painter, *at, &origin.photo, 1, theme::MARKER, None, 1.);
        }
        let opacity = if proposed.left { 0.6 } else { 1. };
        self.paint_photo_marker(painter, target, path, 1, colour, Some(theme::MARKER_RING), opacity);
    }

    /// How many photos could get a proposal, as last worked out.
    #[cfg(test)]
    pub(super) fn could_count(&self) -> usize {
        self.place.nearby.could.len()
    }
    #[cfg(test)]
    pub(super) fn proposals_waiting(&self) -> Vec<(String, Vec<String>, bool)> {
        let mut listed: Vec<(String, Vec<String>, bool)> = self
            .place
            .nearby
            .proposals
            .keys()
            .filter_map(|path| self.proposal_of(path).map(|proposed| (file_name(path), proposed.from.iter().map(|origin| file_name(&origin.photo)).collect(), proposed.left)))
            .collect();
        listed.sort();
        listed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A real folder (`PHOTO_DESK_NEARBY_ROOT`, not its subfolders) read
    /// as the program reads it: what its photos say about camera, time and
    /// position, and what would be proposed within ten minutes. The photos
    /// are only read.
    #[test]
    #[ignore = "reads a folder of real photos"]
    fn a_real_folder_gets_its_proposals() {
        let Some(root) = std::env::var_os("PHOTO_DESK_NEARBY_ROOT").map(PathBuf::from) else {
            return;
        };
        let mut photos: Vec<PathBuf> = std::fs::read_dir(&root).unwrap().flatten().map(|entry| entry.path()).filter(|path| crate::library::is_image(path)).collect();
        photos.sort();
        let details: Vec<Option<Metadata>> = photos.iter().map(|path| crate::decode::read_metadata_full(path).ok()).collect();
        let shots: Vec<Shot> = details.iter().map(|data| shot_of(data.as_ref())).collect();
        let count = |test: &dyn Fn(&Shot) -> bool| shots.iter().filter(|shot| test(shot)).count();
        eprintln!(
            "{} photos: {} read, {} with a camera, {} with a serial number, {} with a time, {} with a position",
            shots.len(),
            details.iter().flatten().count(),
            count(&|shot| !shot.camera.trim().is_empty()),
            count(&|shot| !shot.serial.trim().is_empty()),
            count(&|shot| shot.taken.is_some()),
            count(&|shot| shot.position.is_some()),
        );
        let mut cameras: Vec<(&str, bool)> = shots.iter().map(|shot| (shot.camera, shot.serial.trim().is_empty())).collect();
        cameras.sort();
        cameras.dedup();
        eprintln!("cameras (name, without a serial number): {cameras:?}");
        let sample = details.iter().flatten().find_map(|data| data.get("captured_at"));
        eprintln!("a time as the file gives it: {sample:?}");
        // What a named photo's sidecar gave (`PHOTO_DESK_NEARBY_PHOTO`).
        if let Some(wanted) = std::env::var_os("PHOTO_DESK_NEARBY_PHOTO") {
            let found = photos.iter().position(|path| path.file_name() == Some(wanted.as_os_str()));
            if let Some(data) = found.and_then(|index| details[index].as_ref()) {
                for (key, value) in data.iter().filter(|(key, _)| key.contains("GPS") || key.contains("XmpReadStatus") || matches!(key.as_str(), "latitude" | "longitude" | "altitude")) {
                    eprintln!("  {key} = {value}");
                }
                eprintln!("  {} fields from XMP", data.keys().filter(|key| key.starts_with("XMP/")).count());
            }
        }
        let proposals = nearby::propose(&shots, 600);
        let between = proposals.iter().filter(|proposal| matches!(proposal.source, Source::Between { .. })).count();
        eprintln!("{} without a position; within 10 min: {} proposals, {between} of them between two", count(&|shot| shot.position.is_none()), proposals.len());
        for proposal in proposals.iter().take(8) {
            let name = |photo: usize| file_name(&photos[photo]);
            match proposal.source {
                Source::One { photo, seconds } => eprintln!("  {} from {}, {}", name(proposal.photo), name(photo), when_text(seconds)),
                Source::Between { before, earlier, after, later } => eprintln!("  {} between {} ({} s) and {} ({} s)", name(proposal.photo), name(before), earlier, name(after), later),
            }
        }
        // Every photo without a position: how far, in time, the same
        // camera's nearest photo with one is.
        for (index, shot) in shots.iter().enumerate().filter(|(_, shot)| shot.position.is_none()) {
            let nearest = shots
                .iter()
                .enumerate()
                .filter(|(_, other)| other.position.is_some() && other.camera.trim() == shot.camera.trim() && other.serial.trim() == shot.serial.trim())
                .filter_map(|(other, located)| Some((located.taken? - shot.taken?, other)))
                .min_by_key(|(apart, _)| apart.abs());
            let storage = review_xmp::storage(&photos[index]) != Storage::LibraryOnly;
            match nearest {
                Some((apart, other)) => eprintln!("  {}: nearest {} is {} min away (camera {:?}, taken {:?}, can hold a position: {storage})", file_name(&photos[index]), file_name(&photos[other]), apart / 60, shot.camera, shot.taken.is_some()),
                None => eprintln!("  {}: no photo of camera {:?} with a time and a position (taken {:?}, can hold a position: {storage})", file_name(&photos[index]), shot.camera, shot.taken.is_some()),
            }
        }
        // Nothing with a position is touched, and every source has one.
        for proposal in &proposals {
            assert!(shots[proposal.photo].position.is_none());
        }
    }

    #[test]
    fn times_apart_are_said_in_minutes_or_seconds() {
        assert_eq!(when_text(180), "3 min later");
        assert_eq!(when_text(-240), "4 min earlier");
        assert_eq!(when_text(89), "1 min later");
        assert_eq!(when_text(90), "2 min later");
        assert_eq!(when_text(20), "20 s later");
        assert_eq!(when_text(-59), "59 s earlier");
        assert_eq!(when_text(0), "at the same time");
    }

    #[test]
    fn a_pair_on_one_spot_is_drawn_side_by_side() {
        let (target, marker) = (egui::pos2(400., 300.), 36.);
        let step = marker + PAIR_ROOM;
        // A copied position: the source on the very spot. A later photo is
        // drawn to the right, an earlier one to the left.
        assert_eq!(pair_places(target, &[(target, 180)], marker), (vec![target + egui::vec2(step, 0.)], true));
        assert_eq!(pair_places(target, &[(target, -180)], marker), (vec![target - egui::vec2(step, 0.)], true));
        // Between two photos far apart: each on its own spot.
        let (before, after) = (egui::pos2(200., 350.), egui::pos2(700., 220.));
        assert_eq!(pair_places(target, &[(before, -120), (after, 300)], marker), (vec![before, after], false));
        // Between two that the map cannot tell apart: left and right of it.
        let near = [(egui::pos2(395., 300.), -120), (egui::pos2(410., 301.), 300)];
        assert_eq!(pair_places(target, &near, marker), (vec![target - egui::vec2(step, 0.), target + egui::vec2(step, 0.)], true));
        assert!(PhotoApp::pair_apart() > 2. * marker, "the markers do not touch");
    }
}
