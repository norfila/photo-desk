//! The position in a photo's EXIF data (its GPS directory).
//!
//! EXIF data is a small TIFF file: directories of twelve-byte entries that
//! point at their values by position. Nothing that exists is moved here, so
//! every such pointer, maker notes included, stays right:
//! - a position that is there is overwritten where it stands;
//! - one that is taken away leaves a shorter directory in the same place,
//!   and its numbers are wiped;
//! - one that is new, or needs more entries than the directory has, gets a
//!   new GPS directory at the end of the data, and the pointer to it changes.
//!   Where the main directory has no such pointer, a copy of it with one goes
//!   to the end as well. Zero bytes at the end that nothing points at (some
//!   cameras pad their data with thousands of them) are used first.
//!
//! The same code serves a TIFF file, which is the same structure as a whole.

use crate::gps::{Change, Fraction, Position};
use crate::review_xmp::{Refusal, refused};
use std::io;

const GPS_POINTER: u16 = 0x8825;
const VERSION: u16 = 0;
const LATITUDE_REF: u16 = 1;
const LATITUDE: u16 = 2;
const LONGITUDE_REF: u16 = 3;
const LONGITUDE: u16 = 4;
const ALTITUDE_REF: u16 = 5;
const ALTITUDE: u16 = 6;
/// The entries a position consists of.
const POSITION_TAGS: [u16; 6] = [LATITUDE_REF, LATITUDE, LONGITUDE_REF, LONGITUDE, ALTITUDE_REF, ALTITUDE];

const BYTE: u16 = 1;
const ASCII: u16 = 2;
const LONG: u16 = 4;
const RATIONAL: u16 = 5;
/// TIFF's own type for a pointer to a directory; a few writers use it.
const IFD: u16 = 13;

type Entry = [u8; 12];

#[derive(Clone, Copy)]
struct Order {
    little: bool,
}
impl Order {
    fn u16(self, bytes: &[u8], at: usize) -> Option<u16> {
        let b: [u8; 2] = bytes.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if self.little { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) })
    }
    fn u32(self, bytes: &[u8], at: usize) -> Option<u32> {
        let b: [u8; 4] = bytes.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if self.little { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) })
    }
    fn put16(self, value: u16) -> [u8; 2] {
        if self.little { value.to_le_bytes() } else { value.to_be_bytes() }
    }
    fn put32(self, value: u32) -> [u8; 4] {
        if self.little { value.to_le_bytes() } else { value.to_be_bytes() }
    }
    fn tag(self, entry: &Entry) -> u16 {
        self.u16(entry, 0).unwrap_or(0)
    }
    fn kind(self, entry: &Entry) -> u16 {
        self.u16(entry, 2).unwrap_or(0)
    }
    fn count(self, entry: &Entry) -> u32 {
        self.u32(entry, 4).unwrap_or(0)
    }
    fn value(self, entry: &Entry) -> u32 {
        self.u32(entry, 8).unwrap_or(0)
    }
    /// Where the entry's value lies when it does not fit into the entry.
    fn region(self, entry: &Entry) -> Option<(usize, usize)> {
        let unit = match self.kind(entry) {
            3 | 8 => 2,
            4 | 9 | 11 | 13 => 4,
            5 | 10 | 12 => 8,
            _ => 1,
        };
        let length = (self.count(entry) as usize).checked_mul(unit)?;
        (length > 4).then_some((self.value(entry) as usize, length))
    }
    fn entry(self, tag: u16, kind: u16, count: u32, value: [u8; 4]) -> Entry {
        let mut entry = [0u8; 12];
        entry[0..2].copy_from_slice(&self.put16(tag));
        entry[2..4].copy_from_slice(&self.put16(kind));
        entry[4..8].copy_from_slice(&self.put32(count));
        entry[8..12].copy_from_slice(&value);
        entry
    }
    fn fractions(self, parts: &[Fraction]) -> Vec<u8> {
        parts.iter().flat_map(|(n, d)| [self.put32(*n), self.put32(*d)]).flatten().collect()
    }
}

struct Directory {
    at: usize,
    entries: Vec<Entry>,
    /// The link to the next directory, as stored.
    next: [u8; 4],
}
impl Directory {
    fn end(&self) -> usize {
        self.at + 2 + self.entries.len() * 12 + 4
    }
    fn bytes(order: Order, entries: &[Entry], next: [u8; 4]) -> Vec<u8> {
        let mut bytes = order.put16(entries.len() as u16).to_vec();
        entries.iter().for_each(|entry| bytes.extend_from_slice(entry));
        bytes.extend_from_slice(&next);
        bytes
    }
}

fn directory(order: Order, block: &[u8], at: usize) -> Option<Directory> {
    let count = order.u16(block, at)? as usize;
    let end = at.checked_add(2 + count * 12 + 4)?;
    let body = block.get(at + 2..end)?;
    Some(Directory {
        at,
        entries: body[..count * 12].chunks_exact(12).map(|entry| entry.try_into().unwrap()).collect(),
        next: body[count * 12..].try_into().unwrap(),
    })
}

struct Layout {
    order: Order,
    main: Directory,
    /// Which entry of the main directory points to the GPS directory.
    pointer: Option<usize>,
    gps: Option<Directory>,
}

/// `None` where the data cannot be followed.
fn layout(block: &[u8]) -> Option<Layout> {
    let order = match block.get(..4)? {
        b"II*\0" => Order { little: true },
        b"MM\0*" => Order { little: false },
        _ => return None,
    };
    let main = directory(order, block, order.u32(block, 4)? as usize)?;
    let pointer = main.entries.iter().position(|entry| order.tag(entry) == GPS_POINTER);
    let gps = match pointer.map(|index| &main.entries[index]) {
        Some(entry) => {
            if !matches!(order.kind(entry), LONG | IFD) || order.count(entry) != 1 {
                return None;
            }
            Some(directory(order, block, order.value(entry) as usize)?)
        }
        None => None,
    };
    Some(Layout { order, main, pointer, gps })
}

fn read(layout: &Layout, block: &[u8]) -> Option<Position> {
    let gps = layout.gps.as_ref()?;
    let order = layout.order;
    let find = |tag: u16| gps.entries.iter().find(|entry| order.tag(entry) == tag);
    let letter = |tag: u16| -> u8 {
        find(tag)
            .and_then(|entry| match order.region(entry) {
                Some((at, _)) => block.get(at).copied(),
                None => Some(entry[8]),
            })
            .unwrap_or(0)
    };
    // Degrees alone, or degrees and minutes, are read as well.
    let fractions = |tag: u16| -> Option<[Fraction; 3]> {
        let entry = find(tag)?;
        let count = order.count(entry) as usize;
        if order.kind(entry) != RATIONAL || !(1..=3).contains(&count) {
            return None;
        }
        let at = order.value(entry) as usize;
        let mut parts = [(0, 1); 3];
        for (index, part) in parts.iter_mut().enumerate().take(count) {
            *part = (order.u32(block, at + index * 8)?, order.u32(block, at + index * 8 + 4)?);
        }
        Some(parts)
    };
    let altitude = find(ALTITUDE)
        .filter(|entry| order.kind(entry) == RATIONAL && order.count(entry) == 1)
        .and_then(|entry| {
            let at = order.value(entry) as usize;
            Some((letter(ALTITUDE_REF), (order.u32(block, at)?, order.u32(block, at + 4)?)))
        });
    Position::from_exif((letter(LATITUDE_REF), fractions(LATITUDE)?), (letter(LONGITUDE_REF), fractions(LONGITUDE)?), altitude)
}

/// The position the EXIF data holds, if it holds a usable one.
#[cfg(test)]
pub fn position(block: &[u8]) -> Option<Position> {
    read(&layout(block)?, block)
}

/// The EXIF data with the change applied; the same bytes when the change
/// changes nothing. Data that cannot be followed is refused.
pub fn with_position(block: &[u8], change: Change) -> io::Result<Vec<u8>> {
    change_position(block, change, true)
}

/// The same for a TIFF file as a whole. What is new is always added at the
/// end: zero bytes at the end of a file are not taken for padding.
pub fn in_tiff_file(bytes: &[u8], change: Change) -> io::Result<Vec<u8>> {
    change_position(bytes, change, false)
}

fn change_position(block: &[u8], change: Change, use_padding: bool) -> io::Result<Vec<u8>> {
    let layout = layout(block).ok_or_else(|| refused(Refusal::ExifGps))?;
    let updated = match change {
        Change::Remove => removed(block, &layout),
        Change::Set(position) if read(&layout, block) == Some(position) => block.to_vec(),
        Change::Set(position) => set(block, &layout, position, use_padding),
    };
    if updated.len() > u32::MAX as usize {
        return Err(refused(Refusal::TooLarge));
    }
    Ok(updated)
}

/// EXIF data for a photo that has none: the position and nothing else.
pub fn new_block(position: Position) -> Vec<u8> {
    let order = Order { little: true };
    let mut block = b"II*\0".to_vec();
    block.extend_from_slice(&order.put32(8));
    let gps_at = 8 + 2 + 12 + 4;
    let pointer = order.entry(GPS_POINTER, LONG, 1, order.put32(gps_at));
    block.extend_from_slice(&Directory::bytes(order, &[pointer], [0; 4]));
    append_gps(&mut block, order, Vec::new(), &wanted(order, position));
    block
}

/// An entry a position needs, with its value in the data's byte order.
struct Wanted {
    tag: u16,
    kind: u16,
    count: u32,
    value: Vec<u8>,
}

fn wanted(order: Order, position: Position) -> Vec<Wanted> {
    let (north_south, latitude) = position.exif_latitude();
    let (east_west, longitude) = position.exif_longitude();
    let mut entries = vec![
        Wanted { tag: LATITUDE_REF, kind: ASCII, count: 2, value: vec![north_south, 0, 0, 0] },
        Wanted { tag: LATITUDE, kind: RATIONAL, count: 3, value: order.fractions(&latitude) },
        Wanted { tag: LONGITUDE_REF, kind: ASCII, count: 2, value: vec![east_west, 0, 0, 0] },
        Wanted { tag: LONGITUDE, kind: RATIONAL, count: 3, value: order.fractions(&longitude) },
    ];
    if let Some((below, metres)) = position.exif_altitude() {
        entries.push(Wanted { tag: ALTITUDE_REF, kind: BYTE, count: 1, value: vec![below, 0, 0, 0] });
        entries.push(Wanted { tag: ALTITUDE, kind: RATIONAL, count: 1, value: order.fractions(&[metres]) });
    }
    entries
}

fn overlap(a: (usize, usize), b: (usize, usize)) -> bool {
    a.0 < b.0 + b.1 && b.0 < a.0 + a.1
}

fn set(block: &[u8], layout: &Layout, position: Position, use_padding: bool) -> Vec<u8> {
    let order = layout.order;
    let wanted = wanted(order, position);
    if let Some(gps) = &layout.gps {
        // Where each value goes if the directory already has an entry of
        // its tag and shape.
        let places: Option<Vec<usize>> = wanted
            .iter()
            .map(|want| {
                let index = gps.entries.iter().position(|entry| order.tag(entry) == want.tag)?;
                let entry = &gps.entries[index];
                if order.kind(entry) != want.kind || order.count(entry) != want.count {
                    return None;
                }
                match order.region(entry) {
                    Some((at, length)) => (at.checked_add(length)? <= block.len()).then_some(at),
                    None => Some(gps.at + 2 + index * 12 + 8),
                }
            })
            .collect();
        let apart = |places: &Vec<usize>| {
            let regions: Vec<(usize, usize)> = places.iter().zip(&wanted).map(|(at, want)| (*at, want.value.len())).collect();
            (0..regions.len()).all(|a| (a + 1..regions.len()).all(|b| !overlap(regions[a], regions[b])))
        };
        if let Some(places) = places.filter(apart) {
            let mut out = block.to_vec();
            for (at, want) in places.iter().zip(&wanted) {
                out[*at..*at + want.value.len()].copy_from_slice(&want.value);
            }
            // An altitude the new position does not have goes.
            let keeps = |tag: u16| !POSITION_TAGS.contains(&tag) || wanted.iter().any(|want| want.tag == tag);
            if gps.entries.iter().any(|entry| !keeps(order.tag(entry))) {
                if let Some(now) = directory(order, &out, gps.at) {
                    drop_entries(&mut out, order, &now, keeps);
                }
            }
            return out;
        }
    }
    rebuild(block, layout, &wanted, use_padding)
}

fn removed(block: &[u8], layout: &Layout) -> Vec<u8> {
    let mut out = block.to_vec();
    if let Some(gps) = &layout.gps {
        if gps.entries.iter().any(|entry| POSITION_TAGS.contains(&layout.order.tag(entry))) {
            drop_entries(&mut out, layout.order, gps, |tag| !POSITION_TAGS.contains(&tag));
        }
    }
    out
}

/// Shorten the directory in its place to the entries `keeps` names, and wipe
/// what the others pointed at, so no position stays readable in the file.
fn drop_entries(out: &mut [u8], order: Order, gps: &Directory, keeps: impl Fn(u16) -> bool) {
    let (kept, dropped): (Vec<Entry>, Vec<Entry>) = gps.entries.iter().partition(|entry| keeps(order.tag(entry)));
    let mut protected: Vec<(usize, usize)> = kept.iter().filter_map(|entry| order.region(entry)).collect();
    protected.push((gps.at, gps.end() - gps.at));
    for entry in &dropped {
        if let Some((at, length)) = order.region(entry) {
            let inside = at.checked_add(length).is_some_and(|end| end <= out.len());
            if inside && !protected.iter().any(|other| overlap((at, length), *other)) {
                out[at..at + length].fill(0);
            }
        }
    }
    let bytes = Directory::bytes(order, &kept, gps.next);
    out[gps.at..gps.at + bytes.len()].copy_from_slice(&bytes);
    out[gps.at + bytes.len()..gps.end()].fill(0);
}

/// A new GPS directory at the end of the data: the old one's other entries
/// and the position. The old directory is wiped; nothing points at it any more.
fn rebuild(block: &[u8], layout: &Layout, wanted: &[Wanted], use_padding: bool) -> Vec<u8> {
    let order = layout.order;
    let mut out = block.to_vec();
    let mut kept = Vec::new();
    if let Some(gps) = &layout.gps {
        let other = |tag: u16| !POSITION_TAGS.contains(&tag);
        kept = gps.entries.iter().filter(|entry| other(order.tag(entry))).copied().collect();
        drop_entries(&mut out, order, gps, other);
        let whole = (gps.at, gps.end() - gps.at);
        if !kept.iter().filter_map(|entry| order.region(entry)).any(|region| overlap(region, whole)) {
            out[gps.at..gps.end()].fill(0);
        }
    }
    // Zero bytes at the end that nothing points at are room to write into;
    // the data keeps its length when the new directory fits into them.
    if use_padding {
        let free = used_until(order, &out, layout, &kept).filter(|end| out[*end..].iter().all(|byte| *byte == 0));
        out.truncate(free.unwrap_or(out.len()));
    }
    if out.len() % 2 == 1 {
        out.push(0);
    }
    match layout.pointer {
        Some(index) => {
            let at = layout.main.at + 2 + index * 12 + 8;
            let gps_at = out.len() as u32;
            out[at..at + 4].copy_from_slice(&order.put32(gps_at));
        }
        None => {
            let main_at = out.len();
            let mut entries = layout.main.entries.clone();
            let gps_at = main_at + 2 + (entries.len() + 1) * 12 + 4;
            let place = entries.iter().position(|entry| order.tag(entry) > GPS_POINTER).unwrap_or(entries.len());
            entries.insert(place, order.entry(GPS_POINTER, LONG, 1, order.put32(gps_at as u32)));
            out.extend_from_slice(&Directory::bytes(order, &entries, layout.main.next));
            out[4..8].copy_from_slice(&order.put32(main_at as u32));
        }
    }
    append_gps(&mut out, order, kept, wanted);
    if out.len() < block.len() {
        out.resize(block.len(), 0);
    }
    out
}

const EXIF_POINTER: u16 = 0x8769;
const INTEROPERABILITY_POINTER: u16 = 0xA005;
const SUB_DIRECTORIES: u16 = 0x014A;

/// Where everything the directories point at ends: the directories
/// themselves, their values, the thumbnail and picture data. The GPS
/// directory is left out; the values of its `kept` entries count. `None`
/// where that cannot be told.
fn used_until(order: Order, block: &[u8], layout: &Layout, kept: &[Entry]) -> Option<usize> {
    let mut end = 8;
    for entry in kept {
        if let Some((at, length)) = order.region(entry) {
            end = end.max(at.checked_add(length).filter(|end| *end <= block.len())?);
        }
    }
    let mut waiting = vec![layout.main.at];
    let mut seen = Vec::new();
    while let Some(at) = waiting.pop() {
        if seen.contains(&at) {
            continue;
        }
        seen.push(at);
        if seen.len() > 64 {
            return None;
        }
        let directory = directory(order, block, at)?;
        end = end.max(directory.end());
        let numbers = |tag: u16| -> Option<Vec<usize>> {
            let entry = directory.entries.iter().find(|entry| order.tag(entry) == tag)?;
            let count = order.count(entry) as usize;
            let (unit, wide) = match order.kind(entry) {
                3 => (2, false),
                LONG | IFD => (4, true),
                _ => return None,
            };
            if count > 4096 {
                return None;
            }
            let from = if count * unit > 4 { order.value(entry) as usize } else { 0 };
            let bytes: &[u8] = if count * unit > 4 { block } else { &entry[8..] };
            (0..count)
                .map(|i| {
                    if wide { order.u32(bytes, from + i * 4).map(|v| v as usize) } else { order.u16(bytes, from + i * 2).map(usize::from) }
                })
                .collect()
        };
        for entry in &directory.entries {
            if let Some((at, length)) = order.region(entry) {
                end = end.max(at.checked_add(length).filter(|end| *end <= block.len())?);
            }
            match order.tag(entry) {
                EXIF_POINTER | INTEROPERABILITY_POINTER | SUB_DIRECTORIES => waiting.extend(numbers(order.tag(entry))?),
                _ => {}
            }
        }
        // A thumbnail, and picture data in strips or tiles.
        for (places, lengths) in [(0x0201, 0x0202), (0x0111, 0x0117), (0x0144, 0x0145)] {
            let present = |tag: u16| directory.entries.iter().any(|entry| order.tag(entry) == tag);
            if !present(places) {
                continue;
            }
            let (places, lengths) = (numbers(places)?, numbers(lengths)?);
            if places.len() != lengths.len() {
                return None;
            }
            for (at, length) in places.iter().zip(&lengths) {
                end = end.max(at.checked_add(*length).filter(|end| *end <= block.len())?);
            }
        }
        let next = order.u32(&directory.next, 0)? as usize;
        if next != 0 {
            waiting.push(next);
        }
    }
    Some(end)
}

/// Write a GPS directory with `kept` and `wanted` at the (even) end of `out`.
fn append_gps(out: &mut Vec<u8>, order: Order, mut entries: Vec<Entry>, wanted: &[Wanted]) {
    if !entries.iter().any(|entry| order.tag(entry) == VERSION) {
        entries.push(order.entry(VERSION, BYTE, 4, [2, 3, 0, 0]));
    }
    let gps_at = out.len();
    let mut values_at = gps_at + 2 + (entries.len() + wanted.len()) * 12 + 4;
    let mut values = Vec::new();
    for want in wanted {
        let value = if want.value.len() > 4 {
            let at = order.put32(values_at as u32);
            values_at += want.value.len();
            values.extend_from_slice(&want.value);
            at
        } else {
            want.value[..4].try_into().unwrap()
        };
        entries.push(order.entry(want.tag, want.kind, want.count, value));
    }
    entries.sort_by_key(|entry| order.tag(entry));
    out.extend_from_slice(&Directory::bytes(order, &entries, [0; 4]));
    out.extend_from_slice(&values);
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::review_xmp::refusal;

    fn at(latitude: f64, longitude: f64) -> Position {
        Position::new(latitude, longitude).unwrap()
    }

    /// What the GPS directory of a test photo starts with.
    #[derive(Clone, Copy, PartialEq)]
    pub(crate) enum Gps {
        /// No pointer in the main directory.
        Absent,
        /// A directory with no entries, as some phones write.
        Empty,
        /// The version and a time stamp, but no position.
        TimeOnly,
        /// A position and a time stamp.
        Position,
        /// A position with altitude, and a time stamp.
        WithAltitude,
    }

    pub(crate) const OLD: (f64, f64) = (48.85837, 2.294481);

    /// EXIF data as a camera writes it: a main directory (maker, the
    /// photographic directory with a maker note, optionally GPS), then a
    /// second directory with a thumbnail. `gps_last` puts the GPS directory
    /// behind the thumbnail, as phones do.
    pub(crate) fn block(little: bool, gps: Gps, gps_last: bool) -> Vec<u8> {
        let order = Order { little };
        let mut out = if little { b"II*\0".to_vec() } else { b"MM\0*".to_vec() };
        out.extend_from_slice(&order.put32(8));
        let main_entries = if gps == Gps::Absent { 3 } else { 4 };
        let main_at = 8;
        let main_end = main_at + 2 + main_entries * 12 + 4;
        // Values and further directories follow the main directory.
        let mut tail: Vec<u8> = Vec::new();
        let here = |tail: &Vec<u8>| (main_end + tail.len()) as u32;
        let make_at = here(&tail);
        tail.extend_from_slice(b"Camera maker\0\0");
        // The photographic directory: exposure time and a maker note.
        let exposure_at = here(&tail);
        tail.extend_from_slice(&order.fractions(&[(1, 250)]));
        let note_at = here(&tail);
        tail.extend_from_slice(b"NOTE\0\x01\x02\x03 offsets inside must stay \xff\xfe");
        let photo_at = here(&tail);
        let photo = [
            order.entry(0x829A, RATIONAL, 1, order.put32(exposure_at)),
            order.entry(0x927C, 7, 32, order.put32(note_at)),
        ];
        tail.extend_from_slice(&Directory::bytes(order, &photo, [0; 4]));
        let gps_directory = |tail: &mut Vec<u8>| -> u32 {
            let old = at(OLD.0, OLD.1).with_altitude(Some(35.));
            let mut entries = Vec::new();
            if gps != Gps::Empty {
                entries.push(order.entry(VERSION, BYTE, 4, [2, 2, 0, 0]));
            }
            if matches!(gps, Gps::Position | Gps::WithAltitude) {
                let (letter, parts) = old.exif_latitude();
                let latitude_at = here(tail);
                tail.extend_from_slice(&order.fractions(&parts));
                entries.push(order.entry(LATITUDE_REF, ASCII, 2, [letter, 0, 0, 0]));
                entries.push(order.entry(LATITUDE, RATIONAL, 3, order.put32(latitude_at)));
                let (letter, parts) = old.exif_longitude();
                let longitude_at = here(tail);
                tail.extend_from_slice(&order.fractions(&parts));
                entries.push(order.entry(LONGITUDE_REF, ASCII, 2, [letter, 0, 0, 0]));
                entries.push(order.entry(LONGITUDE, RATIONAL, 3, order.put32(longitude_at)));
            }
            if gps == Gps::WithAltitude {
                let (below, metres) = old.exif_altitude().unwrap();
                let altitude_at = here(tail);
                tail.extend_from_slice(&order.fractions(&[metres]));
                entries.push(order.entry(ALTITUDE_REF, BYTE, 1, [below, 0, 0, 0]));
                entries.push(order.entry(ALTITUDE, RATIONAL, 1, order.put32(altitude_at)));
            }
            if gps != Gps::Empty {
                let time_at = here(tail);
                tail.extend_from_slice(&order.fractions(&[(14, 1), (5, 1), (33, 1)]));
                entries.push(order.entry(7, RATIONAL, 3, order.put32(time_at)));
            }
            let directory_at = here(tail);
            tail.extend_from_slice(&Directory::bytes(order, &entries, [0; 4]));
            directory_at
        };
        let mut gps_at = 0;
        if gps != Gps::Absent && !gps_last {
            gps_at = gps_directory(&mut tail);
        }
        // The second directory: a thumbnail.
        let thumbnail_at = here(&tail);
        tail.extend_from_slice(b"\xff\xd8 a small picture \xff\xd9");
        let second_at = here(&tail);
        let second = [
            order.entry(0x0201, LONG, 1, order.put32(thumbnail_at)),
            order.entry(0x0202, LONG, 1, order.put32(21)),
        ];
        tail.extend_from_slice(&Directory::bytes(order, &second, [0; 4]));
        if gps != Gps::Absent && gps_last {
            gps_at = gps_directory(&mut tail);
        }
        let mut main = vec![
            order.entry(0x010F, ASCII, 14, order.put32(make_at)),
            order.entry(0x0112, 3, 1, { let mut v = [0u8; 4]; v[..2].copy_from_slice(&order.put16(6)); v }),
            order.entry(0x8769, LONG, 1, order.put32(photo_at)),
        ];
        if gps != Gps::Absent {
            main.push(order.entry(GPS_POINTER, LONG, 1, order.put32(gps_at)));
        }
        out.extend_from_slice(&Directory::bytes(order, &main, order.put32(second_at)));
        out.extend_from_slice(&tail);
        out
    }

    /// Whether `new` still has every byte of `old` that is not the GPS
    /// directory, a value of the position, a pointer to the directories, or
    /// zero padding at the end that nothing points at.
    pub(crate) fn rest_is_untouched(old: &[u8], new: &[u8]) -> bool {
        let Some(layout) = layout(old) else {
            return old == new;
        };
        let order = layout.order;
        let mut free = vec![(4, 4)];
        if let Some(index) = layout.pointer {
            free.push((layout.main.at + 2 + index * 12 + 8, 4));
        }
        let mut kept = Vec::new();
        if let Some(gps) = &layout.gps {
            free.push((gps.at, gps.end() - gps.at));
            for entry in &gps.entries {
                if POSITION_TAGS.contains(&order.tag(entry)) {
                    free.extend(order.region(entry));
                } else {
                    kept.push(*entry);
                }
            }
        }
        let is_free = |at: usize| free.iter().any(|(start, length)| (*start..start + length).contains(&at));
        // Padding: from the end of everything in use, the zeros (and GPS
        // data) that reach to the end of the data.
        let used = used_until(order, old, &layout, &kept).unwrap_or(old.len());
        let padding = (used..old.len()).rev().take_while(|at| old[*at] == 0 || is_free(*at)).last().unwrap_or(old.len());
        new.len() >= old.len() && (0..old.len()).all(|at| old[at] == new[at] || is_free(at) || at >= padding)
    }

    /// Every field another reader finds, except the position's own.
    pub(crate) fn other_fields(block: &[u8]) -> Vec<String> {
        let exif = exif::Reader::new().read_raw(block.to_vec()).expect("the EXIF data can be read");
        let mut fields: Vec<String> = exif
            .fields()
            .filter(|field| {
                let number = field.tag.number();
                let gps = field.tag.context() == exif::Context::Gps;
                !(gps && POSITION_TAGS.contains(&number))
                    && !(gps && number == VERSION)
                    && !(field.tag.context() == exif::Context::Tiff && number == GPS_POINTER)
            })
            .map(|field| {
                // Where a value sits is not part of the field. A directory
                // that is copied or moved takes along the values that are
                // small enough to sit in its entries: in the GPS directory,
                // and in the main one when it is copied to get its GPS
                // pointer (seen in 1,566 library photos, tag 41995).
                let value = match &field.value {
                    exif::Value::Undefined(bytes, _) => format!("Undefined({bytes:?})"),
                    other => format!("{other:?}"),
                };
                format!("{:?} {:?}/{} {}", field.ifd_num, field.tag.context(), field.tag.number(), value)
            })
            .collect();
        fields.sort();
        fields
    }

    /// The position as the reader the viewer shows photos with finds it.
    pub(crate) fn seen_by_the_other_reader(block: &[u8]) -> Option<Position> {
        let exif = exif::Reader::new().read_raw(block.to_vec()).ok()?;
        let fractions = |tag| -> Option<[Fraction; 3]> {
            match &exif.get_field(tag, exif::In::PRIMARY)?.value {
                exif::Value::Rational(parts) if parts.len() == 3 => {
                    Some([(parts[0].num, parts[0].denom), (parts[1].num, parts[1].denom), (parts[2].num, parts[2].denom)])
                }
                _ => None,
            }
        };
        let letter = |tag| -> u8 {
            match exif.get_field(tag, exif::In::PRIMARY).map(|field| &field.value) {
                Some(exif::Value::Ascii(text)) => text.first().and_then(|t| t.first().copied()).unwrap_or(0),
                _ => 0,
            }
        };
        let altitude = match exif.get_field(exif::Tag::GPSAltitude, exif::In::PRIMARY).map(|field| &field.value) {
            Some(exif::Value::Rational(parts)) if parts.len() == 1 => {
                let below = exif.get_field(exif::Tag::GPSAltitudeRef, exif::In::PRIMARY).and_then(|f| f.value.get_uint(0));
                Some((below.unwrap_or(0) as u8, (parts[0].num, parts[0].denom)))
            }
            _ => None,
        };
        Position::from_exif(
            (letter(exif::Tag::GPSLatitudeRef), fractions(exif::Tag::GPSLatitude)?),
            (letter(exif::Tag::GPSLongitudeRef), fractions(exif::Tag::GPSLongitude)?),
            altitude,
        )
    }

    /// Whether the GPS directory still has its time stamp.
    fn has_time(fields: &[String]) -> bool {
        fields.iter().any(|field| field.contains("Gps/7 "))
    }

    fn contains(haystack: &[u8], needle: &[u8]) -> bool {
        haystack.windows(needle.len()).any(|window| window == needle)
    }

    pub(crate) const ALL: [Gps; 5] = [Gps::Absent, Gps::Empty, Gps::TimeOnly, Gps::Position, Gps::WithAltitude];

    #[test]
    fn the_position_is_read_in_either_byte_order() {
        for little in [true, false] {
            for last in [true, false] {
                assert_eq!(position(&block(little, Gps::Position, last)), Some(at(OLD.0, OLD.1)));
                assert_eq!(position(&block(little, Gps::WithAltitude, last)), Some(at(OLD.0, OLD.1).with_altitude(Some(35.))));
                for none in [Gps::Absent, Gps::Empty, Gps::TimeOnly] {
                    assert_eq!(position(&block(little, none, last)), None);
                }
            }
        }
        assert_eq!(position(b"not EXIF data"), None);
    }

    #[test]
    fn a_position_goes_into_every_kind_of_photo_and_nothing_else_changes() {
        let places = [
            at(52.5165, 13.3777),
            at(-33.8568, 151.2153).with_altitude(Some(12.5)),
            at(40.6892, -74.0445).with_altitude(Some(-3.)),
        ];
        for little in [true, false] {
            for last in [true, false] {
                for gps in ALL {
                    for place in places {
                        let old = block(little, gps, last);
                        let new = with_position(&old, Change::Set(place)).unwrap();
                        let case = format!("little {little}, last {last}, altitude {:?}, {} entries", place.altitude(), old.len());
                        assert_eq!(position(&new), Some(place), "{case}");
                        assert_eq!(seen_by_the_other_reader(&new), Some(place), "{case}");
                        assert_eq!(other_fields(&new), other_fields(&old), "{case}");
                        // Nothing that was there has moved: apart from the
                        // pointers and the GPS data, the old bytes stand.
                        let moved = old.iter().zip(&new).filter(|(a, b)| a != b).count();
                        assert!(moved <= 2 + 12 * 8 + 4 + 56 + 8, "{case}: {moved} bytes differ");
                        // The time stamp is still the GPS directory's.
                        if !matches!(gps, Gps::Absent | Gps::Empty) {
                            assert!(has_time(&other_fields(&new)), "{case}");
                        }
                        // Giving the same position again changes nothing.
                        assert_eq!(with_position(&new, Change::Set(place)).unwrap(), new, "{case}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_position_that_is_there_is_overwritten_where_it_stands() {
        for little in [true, false] {
            let old = block(little, Gps::Position, false);
            let new = with_position(&old, Change::Set(at(52.5165, 13.3777))).unwrap();
            assert_eq!(new.len(), old.len());
            let differing = old.iter().zip(&new).filter(|(a, b)| a != b).count();
            assert!(differing <= 48, "{differing} bytes differ");
            // To the other side of the equator and of Greenwich: the letters follow.
            let south_west = at(-33.8568, -70.6483);
            let new = with_position(&old, Change::Set(south_west)).unwrap();
            assert_eq!(new.len(), old.len());
            assert_eq!(seen_by_the_other_reader(&new), Some(south_west));
            // With an altitude that is there, the altitude as well.
            let old = block(little, Gps::WithAltitude, false);
            let high = at(46.5586, 8.5614).with_altitude(Some(2106.));
            let new = with_position(&old, Change::Set(high)).unwrap();
            assert_eq!(new.len(), old.len());
            assert_eq!(seen_by_the_other_reader(&new), Some(high));
            // A new place without an altitude: the old altitude goes, in place.
            let flat = at(52.5165, 13.3777);
            let new = with_position(&old, Change::Set(flat)).unwrap();
            assert_eq!(new.len(), old.len());
            assert_eq!(seen_by_the_other_reader(&new), Some(flat));
            assert_eq!(other_fields(&new), other_fields(&old));
        }
    }

    #[test]
    fn a_removed_position_is_gone_from_the_bytes_too() {
        let old_place = at(OLD.0, OLD.1).with_altitude(Some(35.));
        for little in [true, false] {
            let order = Order { little };
            for last in [true, false] {
                for gps in [Gps::Position, Gps::WithAltitude] {
                    let old = block(little, gps, last);
                    let latitude = order.fractions(&old_place.exif_latitude().1);
                    let longitude = order.fractions(&old_place.exif_longitude().1);
                    assert!(contains(&old, &latitude) && contains(&old, &longitude));
                    let new = with_position(&old, Change::Remove).unwrap();
                    assert_eq!(new.len(), old.len());
                    assert_eq!(position(&new), None);
                    assert_eq!(seen_by_the_other_reader(&new), None);
                    assert!(!contains(&new, &latitude) && !contains(&new, &longitude), "the numbers are still in the file");
                    assert_eq!(other_fields(&new), other_fields(&old));
                    assert!(has_time(&other_fields(&new)));
                    assert_eq!(with_position(&new, Change::Remove).unwrap(), new);
                    // Moving a photo wipes the old numbers as well, when the
                    // directory has to be written anew.
                    let moved = with_position(&old, Change::Set(at(52.5165, 13.3777).with_altitude(Some(63.)))).unwrap();
                    assert!(!contains(&moved, &latitude) && !contains(&moved, &longitude));
                }
                for none in [Gps::Absent, Gps::Empty, Gps::TimeOnly] {
                    let old = block(little, none, last);
                    assert_eq!(with_position(&old, Change::Remove).unwrap(), old);
                }
            }
        }
    }

    #[test]
    fn placing_and_removing_again_and_again_does_not_grow_the_photo() {
        for little in [true, false] {
            for gps in ALL {
                let old = block(little, gps, true);
                let mut now = with_position(&old, Change::Set(at(52.5165, 13.3777).with_altitude(Some(63.)))).unwrap();
                // The first new directory may need room; after that the same room serves.
                let mut settled = 0;
                for round in 0..12 {
                    now = with_position(&now, Change::Remove).unwrap();
                    assert_eq!(position(&now), None);
                    let place = at(40. + f64::from(round), 8.).with_altitude((round % 2 == 0).then_some(100.));
                    now = with_position(&now, Change::Set(place)).unwrap();
                    assert_eq!(seen_by_the_other_reader(&now), Some(place));
                    if round == 0 {
                        settled = now.len();
                        assert!(settled <= old.len() + 2 + 12 * 9 + 4 + 56 + 2 + 12 * 5 + 4);
                    }
                    assert!(now.len() <= settled, "round {round}: {} > {settled}", now.len());
                }
                assert_eq!(other_fields(&now), other_fields(&old));
            }
        }
    }

    #[test]
    fn zero_bytes_a_camera_padded_its_data_with_are_used_before_the_data_grows() {
        let place = at(52.5165, 13.3777).with_altitude(Some(63.));
        for little in [true, false] {
            for gps in ALL {
                for last in [true, false] {
                    let bare = block(little, gps, last);
                    let mut old = bare.clone();
                    old.resize(bare.len() + 400, 0);
                    let new = with_position(&old, Change::Set(place)).unwrap();
                    assert_eq!(new.len(), old.len(), "the padding was not used");
                    assert_eq!(seen_by_the_other_reader(&new), Some(place));
                    assert_eq!(other_fields(&new), other_fields(&old));
                    // Padding too short for it: the data grows by the rest only.
                    let mut tight = bare.clone();
                    tight.resize(bare.len() + 10, 0);
                    let new = with_position(&tight, Change::Set(place)).unwrap();
                    assert_eq!(seen_by_the_other_reader(&new), Some(place));
                    assert_eq!(other_fields(&new), other_fields(&tight));
                    let unpadded = with_position(&bare, Change::Set(place)).unwrap();
                    assert!(new.len() <= unpadded.len().max(tight.len()) + 1, "{} > {}", new.len(), unpadded.len());
                }
            }
            // Zeros at the end that belong to something are not padding: the
            // last directory's link to "no further directory" is four of them.
            let old = block(little, Gps::Absent, false);
            assert!(old.ends_with(&[0, 0, 0, 0]));
            let new = with_position(&old, Change::Set(place)).unwrap();
            assert!(new.starts_with(&old[..4]) && new[8..old.len()] == old[8..]);
        }
    }

    #[test]
    fn a_tiff_file_only_ever_grows_at_its_end() {
        let place = at(52.5165, 13.3777).with_altitude(Some(63.));
        for little in [true, false] {
            for gps in ALL {
                let mut old = block(little, gps, false);
                old.resize(old.len() + 400, 0);
                let new = in_tiff_file(&old, Change::Set(place)).unwrap();
                assert_eq!(seen_by_the_other_reader(&new), Some(place));
                assert_eq!(other_fields(&new), other_fields(&old));
                if !matches!(gps, Gps::WithAltitude) {
                    assert!(new.len() > old.len());
                    assert!(new[old.len() - 400..old.len()].iter().all(|byte| *byte == 0), "the zeros were written into");
                }
            }
        }
    }

    #[test]
    fn a_photo_without_exif_data_gets_the_position_and_nothing_made_up() {
        let place = at(-33.8568, 151.2153).with_altitude(Some(12.5));
        let new = new_block(place);
        assert_eq!(position(&new), Some(place));
        assert_eq!(seen_by_the_other_reader(&new), Some(place));
        assert_eq!(other_fields(&new), Vec::<String>::new());
        let moved = with_position(&new, Change::Set(at(52.5165, 13.3777))).unwrap();
        assert_eq!(moved.len(), new.len());
        assert_eq!(seen_by_the_other_reader(&moved), Some(at(52.5165, 13.3777)));
    }

    #[test]
    fn data_that_cannot_be_followed_is_refused() {
        let place = Change::Set(at(52.5165, 13.3777));
        let good = block(true, Gps::Position, false);
        // No TIFF header; cut off inside the main directory; a GPS pointer
        // that leads out of the data or is not a pointer.
        let mut cases = vec![b"garbage, no header".to_vec(), good[..20].to_vec()];
        let order = Order { little: true };
        let pointer_at = (0..4).map(|i| 8 + 2 + i * 12).find(|at| order.u16(&good, *at) == Some(GPS_POINTER)).unwrap();
        let mut outside = good.clone();
        outside[pointer_at + 8..pointer_at + 12].copy_from_slice(&order.put32(good.len() as u32 + 100));
        cases.push(outside);
        let mut no_pointer = good.clone();
        no_pointer[pointer_at + 2..pointer_at + 4].copy_from_slice(&order.put16(ASCII));
        cases.push(no_pointer);
        for case in cases {
            for change in [place, Change::Remove] {
                let error = with_position(&case, change).unwrap_err();
                assert_eq!(refusal(&error), Some(Refusal::ExifGps));
            }
            assert_eq!(position(&case), None);
        }
    }

    #[test]
    fn a_position_of_another_shape_is_replaced_by_a_new_directory() {
        // Degrees only, as one fraction: read, and replaced as a whole.
        for little in [true, false] {
            let order = Order { little };
            let mut old = block(little, Gps::Absent, false);
            let main_end = 8 + 2 + 3 * 12 + 4;
            assert_eq!(layout(&old).unwrap().main.end(), main_end);
            // Turn the block into one with an odd GPS directory at its end.
            let values_at = old.len() as u32;
            old.extend_from_slice(&order.fractions(&[(4_885_837, 100_000), (2_294_481, 1_000_000)]));
            let gps_at = old.len() as u32;
            let entries = [
                order.entry(LATITUDE_REF, ASCII, 2, [b'N', 0, 0, 0]),
                order.entry(LATITUDE, RATIONAL, 1, order.put32(values_at)),
                order.entry(LONGITUDE_REF, ASCII, 2, [b'E', 0, 0, 0]),
                order.entry(LONGITUDE, RATIONAL, 1, order.put32(values_at + 8)),
            ];
            old.extend_from_slice(&Directory::bytes(order, &entries, [0; 4]));
            // The main directory's maker entry becomes the pointer (same size).
            let maker = 8 + 2;
            let pointer = order.entry(GPS_POINTER, LONG, 1, order.put32(gps_at));
            let orientation: Entry = old[maker + 12..maker + 24].try_into().unwrap();
            let photo: Entry = old[maker + 24..maker + 36].try_into().unwrap();
            old[maker..maker + 12].copy_from_slice(&orientation);
            old[maker + 12..maker + 24].copy_from_slice(&photo);
            old[maker + 24..maker + 36].copy_from_slice(&pointer);
            assert_eq!(position(&old), Some(at(OLD.0, OLD.1)));
            let place = at(52.5165, 13.3777);
            let new = with_position(&old, Change::Set(place)).unwrap();
            assert_eq!(seen_by_the_other_reader(&new), Some(place));
            assert_eq!(other_fields(&new), other_fields(&old));
            assert!(new.len() <= old.len() + 12 * 2 + 48, "{} from {}", new.len(), old.len());
        }
    }
}
