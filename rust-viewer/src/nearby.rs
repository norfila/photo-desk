//! Positions for photos that have none, proposed from photos the same
//! camera took shortly before or after. A camera needs a few minutes to find
//! its position after it is switched on, so the first photos of an outing
//! carry none while the next ones do.
//!
//! Nothing here knows about the window or the files: `place_nearby.rs`
//! puts the proposals to the user, and nothing is written before Apply.

use crate::gps::Position;
use std::collections::HashMap;

/// What the matching needs to know of a photo.
#[derive(Clone, Copy, Debug)]
pub struct Shot<'a> {
    pub camera: &'a str,
    pub serial: &'a str,
    /// When it was taken, in seconds on the camera's own clock.
    pub taken: Option<i64>,
    /// The position its file holds.
    pub position: Option<Position>,
}

/// Where a proposed position comes from. The photos are places in the list
/// of shots; the seconds say how long after the photo itself each was taken
/// (before it, when negative).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Copied from the nearest photo with a position.
    One { photo: usize, seconds: i64 },
    /// Worked out, by the time taken, between the photo before and the one
    /// after.
    Between { before: usize, earlier: i64, after: usize, later: i64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Proposal {
    /// The photo the position is for.
    pub photo: usize,
    pub position: Position,
    pub source: Source,
}

/// A position for every shot that has none and has a photo with one near
/// it: from the same camera (name and serial number; two photos without a
/// serial number are the same camera when the name is), taken at most
/// `limit` seconds before or after. With such a photo on both sides, the
/// position between the two by time; with one, its position. A shot without
/// a camera name or without a time gets none, and photos that have a
/// position are sources only: no proposal is worked out from another.
pub fn propose(shots: &[Shot], limit: i64) -> Vec<Proposal> {
    let camera = |shot: &Shot<'_>| (shot.camera.trim().to_owned(), shot.serial.trim().to_owned());
    // Each camera's photos with a position, in the order taken.
    let mut located: HashMap<(String, String), Vec<(i64, usize)>> = HashMap::new();
    for (index, shot) in shots.iter().enumerate() {
        if let (Some(taken), Some(_)) = (shot.taken, shot.position) {
            if !shot.camera.trim().is_empty() {
                located.entry(camera(shot)).or_default().push((taken, index));
            }
        }
    }
    for photos in located.values_mut() {
        photos.sort_unstable();
    }
    let mut proposals = Vec::new();
    for (index, shot) in shots.iter().enumerate() {
        let (None, Some(taken)) = (shot.position, shot.taken) else {
            continue;
        };
        let Some(photos) = located.get(&camera(shot)) else {
            continue;
        };
        // The first one taken after this photo; the one in front of it was
        // taken before, or at the same moment.
        let next = photos.partition_point(|&(at, _)| at <= taken);
        let near = |entry: Option<&(i64, usize)>| entry.copied().filter(|&(at, _)| (at - taken).abs() <= limit);
        let before = near(next.checked_sub(1).and_then(|last| photos.get(last)));
        let after = near(photos.get(next));
        let copied = |(at, photo): (i64, usize)| {
            shots[photo].position.map(|position| Proposal { photo: index, position, source: Source::One { photo, seconds: at - taken } })
        };
        let proposal = match (before, after) {
            // Taken at the same moment: that photo's place.
            (Some(before), Some(after)) if before.0 < taken => {
                let source = Source::Between { before: before.1, earlier: before.0 - taken, after: after.1, later: after.0 - taken };
                let share = (taken - before.0) as f64 / (after.0 - before.0) as f64;
                match (shots[before.1].position, shots[after.1].position) {
                    (Some(from), Some(to)) => between(from, to, share).map(|position| Proposal { photo: index, position, source }),
                    _ => None,
                }
            }
            (Some(one), _) | (None, Some(one)) => copied(one),
            (None, None) => None,
        };
        proposals.extend(proposal);
    }
    proposals
}

/// The place `share` of the way from one position to another (0 to 1), the
/// short way round the globe; the altitude too, when both have one.
fn between(from: Position, to: Position, share: f64) -> Option<Position> {
    let mix = |a: f64, b: f64| a + (b - a) * share;
    let mut east = to.longitude() - from.longitude();
    if east > 180. {
        east -= 360.;
    } else if east < -180. {
        east += 360.;
    }
    let mut longitude = from.longitude() + east * share;
    if longitude > 180. {
        longitude -= 360.;
    } else if longitude < -180. {
        longitude += 360.;
    }
    let altitude = from.altitude().zip(to.altitude()).map(|(a, b)| mix(a, b));
    Some(Position::new(mix(from.latitude(), to.latitude()), longitude)?.with_altitude(altitude))
}

/// A time taken as the photos' details give it ("2026:11:06 13:23:05", also
/// with dashes in the date) in seconds. Only differences between two of them
/// mean something: it is the camera's clock, with no time zone.
pub fn seconds(taken: &str) -> Option<i64> {
    let part = |from: usize| taken.get(from..from + 2)?.parse::<i64>().ok().filter(|value| *value >= 0);
    let year = taken.get(..4)?.parse::<i64>().ok().filter(|year| *year > 0)?;
    let (month, day, hour, minute, second) = (part(5)?, part(8)?, part(11)?, part(14)?, part(17)?);
    let valid = (1..=12).contains(&month) && (1..=31).contains(&day) && hour < 24 && minute < 60 && second < 61;
    valid.then(|| crate::filters::days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: i64 = 60;
    const LIMIT: i64 = 10 * MINUTE;

    fn at(latitude: f64, longitude: f64) -> Position {
        Position::new(latitude, longitude).unwrap()
    }
    /// A photo of the camera "A" (serial 1), taken so many minutes into the day.
    fn shot(minutes: i64, position: Option<Position>) -> Shot<'static> {
        Shot { camera: "A", serial: "1", taken: Some(minutes * MINUTE), position }
    }
    fn one(shots: &[Shot]) -> Option<Proposal> {
        let proposals = propose(shots, LIMIT);
        assert!(proposals.len() <= 1, "{proposals:?}");
        proposals.first().copied()
    }

    #[test]
    fn a_photo_takes_the_position_of_the_nearest_one_later_or_earlier() {
        let (here, there) = (at(64.1466, -21.9426).with_altitude(Some(35.)), at(63.4186, -19.006));
        // The usual case: no position right after switching on, one three minutes later.
        let later = one(&[shot(0, None), shot(3, Some(here))]).unwrap();
        assert_eq!(later, Proposal { photo: 0, position: here, source: Source::One { photo: 1, seconds: 180 } });
        assert_eq!(later.position.altitude(), Some(35.), "the altitude comes along");
        // The other way round: the position is lost, the photo before had one.
        let earlier = one(&[shot(0, Some(here)), shot(4, None)]).unwrap();
        assert_eq!(earlier, Proposal { photo: 1, position: here, source: Source::One { photo: 0, seconds: -240 } });
        // Of several on one side, the nearest; the order of the list does not matter.
        let nearest = one(&[shot(9, Some(there)), shot(0, None), shot(2, Some(here)), shot(5, Some(there))]).unwrap();
        assert_eq!(nearest.source, Source::One { photo: 2, seconds: 120 });
        assert_eq!(nearest.position, here);
        // Taken at the same moment as a photo with a position: its place.
        let same = one(&[shot(5, Some(here)), shot(5, None), shot(7, Some(there))]).unwrap();
        assert_eq!((same.position, same.source), (here, Source::One { photo: 0, seconds: 0 }));
    }

    #[test]
    fn only_photos_within_the_time_limit_count() {
        let here = at(64.1466, -21.9426);
        assert!(one(&[shot(0, None), shot(10, Some(here))]).is_some(), "ten minutes is within ten minutes");
        assert!(one(&[shot(0, None), shot(11, Some(here))]).is_none());
        assert!(one(&[shot(0, Some(here)), shot(11, None)]).is_none());
        // A longer limit reaches further.
        assert_eq!(propose(&[shot(0, None), shot(11, Some(here))], 15 * MINUTE).len(), 1);
        // One side within the limit, the other not: the near one's position, not a place between.
        let there = at(63.4186, -19.006);
        let near = one(&[shot(0, Some(there)), shot(30, None), shot(34, Some(here))]).unwrap();
        assert_eq!((near.position, near.source), (here, Source::One { photo: 2, seconds: 240 }));
    }

    #[test]
    fn only_the_same_camera_counts() {
        let here = at(64.1466, -21.9426);
        let other = |camera: &'static str, serial: &'static str, minutes: i64, position| Shot { camera, serial, ..shot(minutes, position) };
        // Another model, and the same model with another serial number.
        assert!(one(&[shot(0, None), other("B", "1", 1, Some(here))]).is_none());
        assert!(one(&[shot(0, None), other("A", "2", 1, Some(here))]).is_none());
        assert!(one(&[shot(0, None), other("A", "", 1, Some(here))]).is_none(), "a serial number against none");
        // Two photos that both name no serial number: the same camera by its name.
        let unnamed = one(&[other("A", "", 0, None), other(" A ", "", 1, Some(here))]).unwrap();
        assert_eq!(unnamed.source, Source::One { photo: 1, seconds: 60 });
        // No camera name at all, or no time: nothing to go by.
        assert!(one(&[other("", "", 0, None), other("", "", 1, Some(here))]).is_none());
        assert!(one(&[Shot { taken: None, ..shot(0, None) }, shot(1, Some(here))]).is_none());
        assert!(one(&[shot(0, None), Shot { taken: None, ..shot(0, Some(here)) }]).is_none());
        // The other camera's photo in between does not get in the way.
        let across = one(&[shot(0, None), other("B", "1", 1, Some(at(1., 1.))), shot(2, Some(here))]).unwrap();
        assert_eq!(across.position, here);
    }

    #[test]
    fn between_two_photos_the_position_follows_the_time() {
        let (from, to) = (at(64., -22.).with_altitude(Some(100.)), at(65., -20.).with_altitude(Some(300.)));
        let quarter = one(&[shot(0, Some(from)), shot(2, None), shot(8, Some(to))]).unwrap();
        assert_eq!(quarter.source, Source::Between { before: 0, earlier: -120, after: 2, later: 360 });
        assert_eq!(quarter.position, at(64.25, -21.5).with_altitude(Some(150.)));
        // Half way, with an altitude on one side only: none is made up.
        let half = one(&[shot(0, Some(from)), shot(4, None), shot(8, Some(at(65., -20.)))]).unwrap();
        assert_eq!(half.position, at(64.5, -21.));
        assert_eq!(half.position.altitude(), None);
        // Both taken on one spot: that spot.
        let spot = one(&[shot(0, Some(from)), shot(1, None), shot(2, Some(from))]).unwrap();
        assert_eq!(spot.position, from);
        // Across the date line the short way, not round the world.
        let line = one(&[shot(0, Some(at(0., 179.))), shot(3, None), shot(4, Some(at(0., -179.)))]).unwrap();
        assert_eq!(line.position, at(0., -179.5));
        // Each photo between the two gets its own place.
        let run = propose(&[shot(0, Some(from)), shot(2, None), shot(4, None), shot(8, Some(to))], LIMIT);
        assert_eq!(run.iter().map(|proposal| proposal.position.latitude()).collect::<Vec<_>>(), [64.25, 64.5]);
    }

    #[test]
    fn photos_with_a_position_are_left_alone_and_proposals_do_not_chain() {
        let (here, there) = (at(64.1466, -21.9426), at(63.4186, -19.006));
        let shots = [shot(0, None), shot(8, None), shot(16, Some(here)), shot(17, Some(there))];
        let proposals = propose(&shots, LIMIT);
        // The photo at 8 minutes is within reach of the one at 16; the photo
        // at 0 is within reach of the one at 8 only, which has no position
        // of its own.
        assert_eq!(proposals, [Proposal { photo: 1, position: here, source: Source::One { photo: 2, seconds: 480 } }]);
        // Nothing is proposed for a photo that has a position, however near another is.
        assert!(proposals.iter().all(|proposal| shots[proposal.photo].position.is_none()));
        assert!(propose(&[shot(0, Some(here)), shot(1, Some(there))], LIMIT).is_empty());
        assert!(propose(&[], LIMIT).is_empty());
    }

    #[test]
    fn times_taken_are_read_in_seconds() {
        let seconds = |text: &str| seconds(text).unwrap();
        assert_eq!(seconds("2026:11:06 13:23:05") - seconds("2026:11:06 13:20:00"), 185);
        // Over midnight, the end of a month and a leap day.
        assert_eq!(seconds("2026:12:01 00:01:00") - seconds("2026:11:30 23:59:00"), 120);
        assert_eq!(seconds("2028:03:01 00:00:00") - seconds("2028:02:28 00:00:00"), 2 * 86_400);
        // Dashes, a T, and what follows the seconds.
        assert_eq!(seconds("2026-11-06T13:23:05.50+01:00"), seconds("2026:11:06 13:23:05"));
        for text in ["", "2026:11:06", "2026:13:06 13:23:05", "2026:11:06 25:00:00", "0000:00:00 00:00:00", "yesterday at noon!!!"] {
            assert_eq!(super::seconds(text), None, "{text}");
        }
    }
}
