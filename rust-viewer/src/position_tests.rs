//! A position on its way into photo files: the EXIF data of a JPEG or TIFF,
//! the XMP of a PNG, a sidecar beside a RAW file.

use super::tests::*;
use super::*;
use crate::exif_gps::tests::{ALL, Gps, OLD, block, other_fields, rest_is_untouched, seen_by_the_other_reader};
use crate::gps::{Change, Position};
use crate::keywords::tests::add;

fn at(latitude: f64, longitude: f64) -> Position {
    Position::new(latitude, longitude).unwrap()
}
fn place(position: Position) -> Edit {
    Edit { position: Some(Change::Set(position)), ..Edit::default() }
}
fn unplace() -> Edit {
    Edit { position: Some(Change::Remove), ..Edit::default() }
}
fn exif_segment(block: &[u8]) -> Vec<u8> {
    jpeg_segment(0xE1, xp_keywords::SEGMENT_HEADER, block).unwrap()
}
/// The position as the viewer shows it: the Location rows of the photo's information.
fn shown(file: &Path) -> Vec<(String, String)> {
    let metadata = crate::decode::read_metadata_full(file).unwrap();
    ["latitude", "longitude", "altitude"]
        .iter()
        .filter_map(|key| metadata.get(*key).map(|value| ((*key).to_owned(), value.clone())))
        .collect()
}
fn rows(position: Position) -> Vec<(String, String)> {
    position.summary().into_iter().map(|(key, value)| (key.to_owned(), value)).collect()
}
fn positioned_packet(latitude: &str, longitude: &str, more: &str) -> String {
    format!(
        "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description rdf:about=\"\" xmlns:exif=\"http://ns.adobe.com/exif/1.0/\" xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\" xmp:Rating=\"3\" exif:GPSLatitude=\"{latitude}\" exif:GPSLongitude=\"{longitude}\"{more}/></rdf:RDF></x:xmpmeta>"
    )
}

#[test]
fn a_jpeg_takes_its_position_in_the_exif_data_and_nothing_else_changes() {
    let places = [at(52.5165, 13.3777), at(-33.8568, 151.2153).with_altitude(Some(12.5))];
    for little in [true, false] {
        for gps in ALL {
            for target in places {
                let file = temporary("placed.jpg");
                let original = jpeg_with(&[exif_segment(&block(little, gps, false)), other_segment()]);
                fs::write(&file, &original).unwrap();
                write_metadata(&file, &place(target)).unwrap();
                let placed = fs::read(&file).unwrap();
                assert_eq!(shown(&file), rows(target));
                let (before, scan_before) = segments(&original);
                let (after, scan_after) = segments(&placed);
                assert_eq!(scan_after, scan_before, "the image data changed");
                assert_eq!(after.len(), before.len());
                for (old, new) in before.iter().zip(&after) {
                    assert!(is_exif(old) || old == new, "a segment without a position changed");
                }
                assert!(rest_is_untouched(&exif_of(&original), &exif_of(&placed)));
                assert_eq!(other_fields(&exif_of(&placed)), other_fields(&exif_of(&original)));
                // The same place again writes nothing.
                assert_eq!(jpeg_with_edit(&placed, &place(target)).unwrap().0, placed);
                // Taking it away: no position, and the rest as it was.
                write_metadata(&file, &unplace()).unwrap();
                assert_eq!(shown(&file), Vec::new());
                let cleared = fs::read(&file).unwrap();
                assert_eq!(other_fields(&exif_of(&cleared)), other_fields(&exif_of(&original)));
                assert_eq!(jpeg_with_edit(&cleared, &unplace()).unwrap().0, cleared);
            }
        }
    }
}

#[test]
fn a_jpeg_without_exif_data_gets_a_small_block_at_its_start() {
    let file = temporary("bare.jpg");
    let original = encoded(image::ImageFormat::Jpeg);
    fs::write(&file, &original).unwrap();
    // Nothing to take away: nothing is written.
    write_metadata(&file, &unplace()).unwrap();
    assert_eq!(fs::read(&file).unwrap(), original);
    let target = at(40.6892, -74.0445).with_altitude(Some(93.));
    write_metadata(&file, &place(target)).unwrap();
    let placed = fs::read(&file).unwrap();
    assert_eq!(shown(&file), rows(target));
    let (before, scan_before) = segments(&original);
    let (after, scan_after) = segments(&placed);
    assert_eq!(scan_after, scan_before);
    assert_eq!(after.len(), before.len() + 1);
    // Behind the JFIF segment, before everything else.
    assert_eq!(after[0], before[0]);
    assert!(is_exif(&after[1]));
    assert_eq!(after[2..], before[1..]);
    assert_eq!(image::load_from_memory(&placed).unwrap().to_rgb8(), image::load_from_memory(&original).unwrap().to_rgb8());
    // With a rating in the same rewrite, the XMP segment follows the EXIF one.
    fs::write(&file, &original).unwrap();
    write_metadata(&file, &Edit { review: Some((4, "none".into())), position: Some(Change::Set(target)), keywords: None }).unwrap();
    let both = fs::read(&file).unwrap();
    let (after, _) = segments(&both);
    assert!(is_exif(&after[1]) && is_xmp(&after[2]));
    assert_eq!(shown(&file), rows(target));
    assert_eq!(read_review(&file).unwrap().rating, Some(4));
}

#[test]
fn xmp_that_names_a_position_follows_and_other_xmp_is_left_alone() {
    let old = at(OLD.0, OLD.1);
    let file = temporary("both.jpg");
    let packet = positioned_packet(&old.xmp_latitude(), &old.xmp_longitude(), " exif:GPSAltitude=\"35/1\" exif:GPSAltitudeRef=\"0\"");
    let original = jpeg_with(&[exif_segment(&block(true, Gps::WithAltitude, false)), xmp_segment(&packet)]);
    fs::write(&file, &original).unwrap();
    // The same place, written the way this program writes it: nothing changes.
    write_metadata(&file, &place(old.with_altitude(Some(35.)))).unwrap();
    assert_eq!(fs::read(&file).unwrap(), original);
    // A new place without an altitude: both say so.
    let target = at(52.5165, 13.3777);
    write_metadata(&file, &place(target)).unwrap();
    let placed = fs::read(&file).unwrap();
    assert_eq!(seen_by_the_other_reader(&exif_of(&placed)), Some(target));
    let packet = packet_of(&placed);
    assert_eq!(position_from_packet(&packet), Some(target));
    assert!(!packet.contains("GPSAltitude"), "{packet}");
    assert!(packet.contains("xmp:Rating=\"3\""));
    // With an altitude again, the packet gets its two fields back.
    let high = at(46.5586, 8.5614).with_altitude(Some(2106.));
    write_metadata(&file, &place(high)).unwrap();
    assert_eq!(position_from_packet(&packet_of(&fs::read(&file).unwrap())), Some(high));
    assert_eq!(shown(&file), rows(high));
    // Taken away in both.
    write_metadata(&file, &unplace()).unwrap();
    let cleared = fs::read(&file).unwrap();
    assert_eq!(position_from_packet(&packet_of(&cleared)), None);
    assert!(!packet_of(&cleared).contains("GPS"));
    assert_eq!(shown(&file), Vec::new());

    // XMP that names no position is not given one: the EXIF data is its home.
    let plain = "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description rdf:about=\"\" xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\" xmp:Rating=\"3\"/></rdf:RDF></x:xmpmeta>";
    let mut stray = xmp_segment(plain);
    // Bytes that are not UTF-8 in XMP that is not touched do not matter.
    let end = stray.len();
    stray.extend_from_slice(&[0xFF, 0xFE]);
    stray[2..4].copy_from_slice(&((end + 2 - 2) as u16).to_be_bytes());
    let original = jpeg_with(&[exif_segment(&block(false, Gps::Absent, false)), stray]);
    fs::write(&file, &original).unwrap();
    write_metadata(&file, &place(target)).unwrap();
    let (before, _) = segments(&original);
    let (after, _) = segments(&fs::read(&file).unwrap());
    assert!(before.iter().zip(&after).all(|(old, new)| is_exif(old) || old == new));
    assert_eq!(shown(&file), rows(target));
}

#[test]
fn a_rating_a_keyword_and_a_position_are_one_rewrite() {
    let file = temporary("all.jpg");
    let original = jpeg_with(&[exif_segment(&block(true, Gps::TimeOnly, true)), other_segment()]);
    fs::write(&file, &original).unwrap();
    let target = at(52.5165, 13.3777).with_altitude(Some(63.));
    let mut edit = Edit { review: Some((5, "pick".into())), ..Edit::default() };
    edit.merge(keyword_edit(add(&["Ort/Hafen"])));
    edit.merge(place(at(1., 2.)));
    edit.merge(place(target));
    assert_eq!(edit.position, Some(Change::Set(target)), "the later position replaces the earlier");
    write_metadata(&file, &edit).unwrap();
    assert_eq!(shown(&file), rows(target));
    assert_eq!(read_review(&file).unwrap(), FileReview { rating: Some(5), flag: Some("pick") });
    assert_eq!(read_keywords(&file).unwrap().names(), vec!["Ort".to_owned(), "Hafen".to_owned()]);
    let (before, scan_before) = segments(&original);
    let (after, scan_after) = segments(&fs::read(&file).unwrap());
    assert_eq!(scan_after, scan_before);
    assert_eq!(after.len(), before.len() + 1, "one XMP segment was added");
}

#[test]
fn a_photo_whose_keywords_cannot_be_changed_still_takes_a_position() {
    let file = temporary("two-blocks.jpg");
    let exif = exif_segment(&block(true, Gps::Absent, false));
    let original = jpeg_with(&[exif, photoshop_segment(&["Wald"]), photoshop_segment(&["Herbst"])]);
    fs::write(&file, &original).unwrap();
    let keywords = keyword_edit(add(&["Ort"]));
    assert_eq!(refusal(&write_metadata(&file, &keywords).unwrap_err()), Some(Refusal::IptcUnreadable));
    let target = at(52.5165, 13.3777);
    write_metadata(&file, &place(target)).unwrap();
    assert_eq!(shown(&file), rows(target));
    // Asked for together, the whole edit is refused and the photo is as it was;
    // the caller writes the parts that can be written.
    let placed = fs::read(&file).unwrap();
    let mut both = keywords.clone();
    both.merge(place(at(1., 2.)));
    assert!(write_metadata(&file, &both).is_err());
    assert_eq!(fs::read(&file).unwrap(), placed);
    // Which is what `write_parts` does: the rating and the position go in,
    // the keywords are reported.
    both.merge(Edit { review: Some((4, "pick".into())), ..Default::default() });
    let (storage, failed) = write_parts(&file, &both);
    assert_eq!(storage, Some(Storage::Embedded));
    assert_eq!(failed.len(), 1);
    assert_eq!((failed[0].0, refusal(&failed[0].1)), (Part::Keywords, Some(Refusal::IptcUnreadable)));
    assert_eq!(shown(&file), rows(at(1., 2.)));
    assert_eq!(read_review(&file).unwrap(), FileReview { rating: Some(4), flag: Some("pick") });
    // A single part that fails is reported as that part, and one rewrite
    // that works is one rewrite.
    let (storage, failed) = write_parts(&file, &keywords);
    assert_eq!((storage, failed.len(), failed[0].0), (None, 1, Part::Keywords));
    assert_eq!(write_parts(&file, &place(at(3., 4.))).1.len(), 0);
}

#[test]
fn a_position_that_cannot_be_written_safely_is_refused() {
    let target = at(52.5165, 13.3777);
    // XMP outside the packet that names a position.
    let extension = extension_segment(b"<x:xmpmeta><rdf:Description exif:GPSLatitude=\"48,51.5N\"/></x:xmpmeta>");
    let in_parts = jpeg_with(&[exif_segment(&block(true, Gps::Position, false)), xmp_segment(BARE_PACKET), extension]);
    // EXIF data that fills its segment, with nothing in it that is padding.
    let mut full = block(true, Gps::Absent, false);
    full.resize(JPEG_SEGMENT_LIMIT - 2 - 6 - 40, 0xAB);
    let full = jpeg_with(&[exif_segment(&full)]);
    // EXIF data that cannot be followed.
    let broken = jpeg_with(&[exif_segment(b"II*\0\xff\xff\xff\x7f not a directory")]);
    for (name, bytes, reason) in [
        ("parts.jpg", in_parts, Refusal::XmpInParts),
        ("full.jpg", full, Refusal::ExifFull),
        ("broken.jpg", broken, Refusal::ExifGps),
        ("picture.bmp", encoded(image::ImageFormat::Bmp), Refusal::Format),
    ] {
        let file = temporary(name);
        fs::write(&file, &bytes).unwrap();
        let error = write_metadata(&file, &place(target)).unwrap_err();
        assert_eq!(refusal(&error), Some(reason), "{name}");
        assert_eq!(fs::read(&file).unwrap(), bytes, "{name}");
        // A rating does not depend on any of that.
        if name != "picture.bmp" {
            write_review(&file, 3, "none").unwrap();
            assert_eq!(read_review(&file).unwrap().rating, Some(3), "{name}");
        }
    }
    // A phone's usual extension (a depth map) is no obstacle.
    let file = temporary("phone.jpg");
    let extension = extension_segment(b"<x:xmpmeta><GDepth:Data>AAAA</GDepth:Data></x:xmpmeta>");
    let original = jpeg_with(&[exif_segment(&block(false, Gps::Position, true)), xmp_segment(BARE_PACKET), extension]);
    fs::write(&file, &original).unwrap();
    write_metadata(&file, &place(target)).unwrap();
    assert_eq!(shown(&file), rows(target));
    let (before, _) = segments(&original);
    let (after, _) = segments(&fs::read(&file).unwrap());
    assert!(before.iter().zip(&after).all(|(old, new)| is_exif(old) || old == new));
}

#[test]
fn a_camera_that_pads_its_exif_data_to_the_limit_still_takes_a_position() {
    // As a Nikon D3100 writes it: the data fills the segment, the last
    // third of it zeros.
    let mut padded = block(false, Gps::TimeOnly, false);
    let used = padded.len();
    padded.resize(JPEG_SEGMENT_LIMIT - 2 - 6, 0);
    let file = temporary("padded.jpg");
    let original = jpeg_with(&[exif_segment(&padded)]);
    fs::write(&file, &original).unwrap();
    let target = at(52.5165, 13.3777).with_altitude(Some(63.));
    write_metadata(&file, &place(target)).unwrap();
    let placed = fs::read(&file).unwrap();
    assert_eq!(placed.len(), original.len());
    assert_eq!(shown(&file), rows(target));
    let exif = exif_of(&placed);
    assert_eq!(exif[..8], padded[..8]);
    assert!(rest_is_untouched(&padded, &exif));
    assert!(exif[used + 400..].iter().all(|byte| *byte == 0), "more of the padding was used than needed");
}

#[test]
fn png_tiff_and_sidecar_hold_a_position() {
    let first = at(52.5165, 13.3777).with_altitude(Some(63.));
    let second = at(-33.8568, 151.2153);
    for (name, format) in [
        ("photo.png", Some(image::ImageFormat::Png)),
        ("photo.tif", Some(image::ImageFormat::Tiff)),
        ("DSC_0002.NEF", None),
    ] {
        let file = temporary(name);
        let original = format.map_or_else(|| block(true, Gps::Absent, false), encoded);
        fs::write(&file, &original).unwrap();
        assert_eq!(shown(&file), Vec::new(), "{name}");
        write_metadata(&file, &Edit { review: Some((4, "none".into())), position: Some(Change::Set(first)), keywords: None }).unwrap();
        assert_eq!(shown(&file), rows(first), "{name}");
        assert_eq!(read_review(&file).unwrap().rating, Some(4), "{name}");
        let placed = fs::read(&file).unwrap();
        write_metadata(&file, &place(first)).unwrap();
        assert_eq!(fs::read(&file).unwrap(), placed, "{name}: the same place again changed the file");
        write_metadata(&file, &place(second)).unwrap();
        assert_eq!(shown(&file), rows(second), "{name}");
        let bytes = fs::read(&file).unwrap();
        match format {
            Some(_) => assert_eq!(
                image::load_from_memory(&bytes).unwrap().to_rgb8(),
                image::load_from_memory(&original).unwrap().to_rgb8(),
                "{name}"
            ),
            None => {
                assert_eq!(bytes, original, "the raw file itself never changes");
                let sidecar = fs::read_to_string(sidecar_path(&file)).unwrap();
                assert_eq!(position_from_packet(&sidecar), Some(second));
            }
        }
        if name == "photo.tif" {
            // In the file's own directories, where other programs look.
            assert_eq!(seen_by_the_other_reader(&bytes), Some(second));
            assert!(!String::from_utf8_lossy(&bytes).contains("GPSLatitude"));
        }
        write_metadata(&file, &unplace()).unwrap();
        assert_eq!(shown(&file), Vec::new(), "{name}");
        assert_eq!(read_review(&file).unwrap().rating, Some(4), "{name}");
    }
}

#[test]
fn a_sidecar_keeps_what_lightroom_wrote_and_its_position_replaces_the_cameras() {
    // A RAW file whose own data has a position (cameras with GPS).
    let file = temporary("DSC_0003.NEF");
    let raw = block(true, Gps::WithAltitude, false);
    fs::write(&file, &raw).unwrap();
    let camera = at(OLD.0, OLD.1).with_altitude(Some(35.));
    assert_eq!(shown(&file), rows(camera));
    let sidecar = sidecar_path(&file);
    fs::write(
        &sidecar,
        "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description rdf:about=\"\" xmlns:crs=\"http://ns.adobe.com/camera-raw-settings/1.0/\" crs:Exposure2012=\"+0.35\"/></rdf:RDF></x:xmpmeta>",
    )
    .unwrap();
    let target = at(52.5165, 13.3777);
    write_metadata(&file, &place(target)).unwrap();
    assert_eq!(fs::read(&file).unwrap(), raw);
    let text = fs::read_to_string(&sidecar).unwrap();
    assert!(text.contains("crs:Exposure2012=\"+0.35\""));
    assert_eq!(position_from_packet(&text), Some(target));
    assert_eq!(shown(&file), rows(target), "the sidecar's position is the photo's");
    // Taken away from the sidecar, the camera's own shows again.
    write_metadata(&file, &unplace()).unwrap();
    assert!(!fs::read_to_string(&sidecar).unwrap().contains("GPS"));
    assert_eq!(shown(&file), rows(camera));
}

/// How the checks on one real photo ended.
enum Checked {
    Placed,
    Unplaced,
    NoExif,
    Refused(Refusal),
}

/// What must hold for any photo, tried on its bytes in memory: the photo
/// itself is only read. `Err` says what did not hold.
fn check_real_photo(original: &[u8]) -> Result<Checked, String> {
    macro_rules! ensure {
        ($condition:expr, $what:expr) => {
            if !$condition {
                return Err($what.to_string());
            }
        };
    }
    macro_rules! edited {
        ($bytes:expr, $edit:expr) => {
            match jpeg_with_edit($bytes, &$edit) {
                Ok((bytes, _)) => bytes,
                Err(error) => {
                    return match refusal(&error) {
                        Some(reason) => Ok(Checked::Refused(reason)),
                        None => Err(error.to_string()),
                    }
                }
            }
        };
    }
    // What another reader makes of the EXIF data; `None` where it cannot read it.
    let fields = |block: &[u8]| -> Option<Vec<String>> {
        let block = block.to_vec();
        std::panic::catch_unwind(move || other_fields(&block)).ok()
    };
    let (before, scan) = segments(original);
    let first_exif = before.iter().position(is_exif);
    let old_block = first_exif.map(|index| before[index].1[xp_keywords::SEGMENT_HEADER.len()..].to_vec());
    let had = old_block.as_deref().and_then(crate::exif_gps::position);
    let old_fields = old_block.as_deref().and_then(fields);
    let packet = before.iter().find(|s| is_xmp(s)).map(|s| String::from_utf8_lossy(&s.1[JPEG_XMP_HEADER.len()..]).into_owned());
    let in_packet = packet.as_deref().is_some_and(|packet| names_position(packet.as_bytes()));
    let index_was_right = picture_index_is_right(original) == Some(true);

    // Writing back the position that was read changes nothing.
    if let Some(had) = had {
        let same = edited!(original, place(had));
        let agrees = !in_packet || packet.as_deref().and_then(position_from_packet) == Some(had);
        ensure!(!agrees || same == original, "writing the same position changed the file");
    }

    let first = at(52.5165, 13.3777);
    let second = at(-33.8568, 151.2153).with_altitude(Some(12.5));
    let mut current = original.to_vec();
    // XMP that names a position follows it; once the position is taken
    // away the XMP names none, and it is not given one again.
    let mut named = in_packet;
    for (step, change) in [Some(first), Some(second), None, Some(first), had].into_iter().enumerate() {
        // The last step puts the photo's own position back.
        if step == 4 && had.is_none() {
            break;
        }
        current = edited!(&current, change.map_or_else(unplace, place));
        let (mut after, scan_after) = segments(&current);
        ensure!(scan_after == scan, "the image data changed");
        ensure!(!index_was_right || picture_index_is_right(&current) == Some(true), "the index of further pictures no longer fits");
        let exif_at = after.iter().position(is_exif).ok_or("the EXIF segment is gone")?;
        let new_block = after[exif_at].1[xp_keywords::SEGMENT_HEADER.len()..].to_vec();
        ensure!(crate::exif_gps::position(&new_block) == change, format!("step {step}: the position reads differently than meant"));
        ensure!(seen_by_the_other_reader(&new_block) == change, format!("step {step}: another reader sees a different position"));
        match &old_block {
            Some(old) => {
                ensure!(rest_is_untouched(old, &new_block), format!("step {step}: other EXIF data changed"));
                if let Some(old_fields) = &old_fields {
                    let new_fields = fields(&new_block).unwrap_or_default();
                    if &new_fields != old_fields {
                        // Which fields, by number only: their values are the photo's own.
                        let mut tags: Vec<String> = old_fields
                            .iter()
                            .filter(|field| !new_fields.contains(field))
                            .chain(new_fields.iter().filter(|field| !old_fields.contains(field)))
                            .map(|field| field.split(' ').take(2).collect::<Vec<_>>().join(" "))
                            .collect();
                        tags.sort();
                        tags.dedup();
                        return Err(format!("step {step}: another reader finds other EXIF fields ({})", tags.join(", ")));
                    }
                }
            }
            None => {
                after.remove(exif_at);
            }
        }
        ensure!(after.len() == before.len(), "the number of segments changed");
        for (old, new) in before.iter().zip(&after) {
            if is_xmp(old) && in_packet {
                let packet = String::from_utf8_lossy(&new.1[JPEG_XMP_HEADER.len()..]).into_owned();
                ensure!(validate(&packet).is_ok(), "the XMP is no longer well-formed");
                let expected = if named { change } else { None };
                ensure!(position_from_packet(&packet) == expected, format!("step {step}: the XMP names a different position"));
            } else {
                ensure!(is_exif(old) && Some(old) == first_exif.map(|i| &before[i]) || old == new, "a segment without a position changed");
            }
        }
        ensure!(current.len() <= original.len() + 600, "the photo grew by more than a GPS directory");
        named &= change.is_some();
    }
    Ok(match (first_exif, had) {
        (None, _) => Checked::NoExif,
        (_, Some(_)) => Checked::Placed,
        (_, None) => Checked::Unplaced,
    })
}

/// Real photos, kept out of the repository: the copies in
/// `tests/local-fixtures/keywords`, and every folder named in
/// PHOTO_VIEWER_KEYWORD_FOLDERS (with its subfolders). Without either this
/// test does nothing. The photos are only read; edits happen in memory.
#[test]
fn real_photos_keep_everything_but_their_position() {
    let mut folders = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/local-fixtures/keywords")];
    if let Some(more) = std::env::var_os("PHOTO_VIEWER_KEYWORD_FOLDERS") {
        folders.extend(std::env::split_paths(&more));
    }
    let (mut placed, mut unplaced, mut bare) = (0, 0, 0);
    let (mut refused, mut failed): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
    while let Some(folder) = folders.pop() {
        let Ok(entries) = fs::read_dir(&folder) else {
            continue;
        };
        for source in entries.flatten().map(|entry| entry.path()) {
            if source.is_dir() {
                folders.push(source);
                continue;
            }
            if !matches!(extension(&source).as_str(), "jpg" | "jpeg") {
                continue;
            }
            let outcome = fs::read(&source).map_err(|e| e.to_string()).and_then(|original| {
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| check_real_photo(&original)))
                    .unwrap_or_else(|_| Err("the check itself could not read the file".into()))
            });
            match outcome {
                Ok(Checked::Placed) => placed += 1,
                Ok(Checked::Unplaced) => unplaced += 1,
                Ok(Checked::NoExif) => bare += 1,
                Ok(Checked::Refused(reason)) => refused.push(format!("{}: {reason:?}", source.display())),
                Err(what) => failed.push(format!("{}: {what}", source.display())),
            }
        }
    }
    println!(
        "real photos: {placed} with a position, {unplaced} without, {bare} without EXIF data, {} refused, {} failed",
        refused.len(),
        failed.len()
    );
    for line in &refused {
        println!("refused: {line}");
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// For checking the result with other programs: the JPEG copies in the
/// folder PHOTO_VIEWER_PLACE_COPIES names are given a position, or lose
/// theirs when PHOTO_VIEWER_PLACE_REMOVE is set. Without the first this
/// test does nothing.
#[test]
fn copies_named_for_it_are_placed_for_other_programs_to_check() {
    let Some(folder) = std::env::var_os("PHOTO_VIEWER_PLACE_COPIES") else {
        return;
    };
    let change = match std::env::var_os("PHOTO_VIEWER_PLACE_REMOVE") {
        Some(_) => unplace(),
        None => place(at(52.5165, 13.3777).with_altitude(Some(63.25))),
    };
    let (mut written, mut refused) = (0, 0);
    for file in fs::read_dir(folder).unwrap().flatten().map(|entry| entry.path()) {
        if matches!(extension(&file).as_str(), "jpg" | "jpeg") {
            match write_metadata(&file, &change) {
                Ok(_) => written += 1,
                Err(error) if refusal(&error).is_some() => refused += 1,
                Err(error) => panic!("a copy could not be written: {error}"),
            }
        }
    }
    println!("copies: {written} written, {refused} refused");
}
