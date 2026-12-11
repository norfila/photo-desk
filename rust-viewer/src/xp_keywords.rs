//! Windows' own keyword field in a JPEG's EXIF block: `XPKeywords`, which
//! Explorer's "Tags" and Windows' photo import write. It is tag 0x9C9E of the
//! block's first directory, the names joined by `;` as UTF-16.
//!
//! Like the IPTC block, it is kept in step where a photo has it and is never
//! added. Nothing else in the EXIF block moves or changes: a value that no
//! longer fits its place goes to the end of the block and the entry is
//! pointed there, so every other offset in the block (the maker's notes, the
//! thumbnail) stays valid.

use crate::review_xmp::{refused, Refusal};
use std::io;

pub const SEGMENT_HEADER: &[u8] = b"Exif\0\0";
const TAG: u16 = 0x9C9E;

/// Where the field lies in an EXIF block: its 12-byte directory entry, and
/// its value of `count` bytes.
struct Entry {
    little_endian: bool,
    at: usize,
    count: usize,
    value_at: usize,
}

impl Entry {
    /// Values of up to four bytes are kept in the entry itself.
    fn inline(&self) -> bool {
        self.count <= 4
    }
    /// Whether the value is the last thing in a block of `length` bytes.
    fn at_the_end(&self, length: usize) -> bool {
        !self.inline() && self.value_at + self.count == length
    }
    fn put_u32(&self, block: &mut [u8], at: usize, value: u32) {
        let bytes = if self.little_endian { value.to_le_bytes() } else { value.to_be_bytes() };
        block[at..at + 4].copy_from_slice(&bytes);
    }
}

/// The field's entry, or `None` for a block without one. A block whose
/// directory cannot be followed has none that any program could find; an
/// entry that is found but does not make sense is refused.
fn entry(block: &[u8]) -> io::Result<Option<Entry>> {
    let little_endian = match block.get(..2) {
        Some(b"II") => true,
        Some(b"MM") => false,
        _ => return Ok(None),
    };
    let u16_at = |at: usize| {
        let bytes: [u8; 2] = block.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if little_endian { u16::from_le_bytes(bytes) } else { u16::from_be_bytes(bytes) })
    };
    let u32_at = |at: usize| {
        let bytes: [u8; 4] = block.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if little_endian { u32::from_le_bytes(bytes) } else { u32::from_be_bytes(bytes) } as usize)
    };
    let (Some(42), Some(directory)) = (u16_at(2), u32_at(4)) else {
        return Ok(None);
    };
    let Some(entries) = u16_at(directory) else {
        return Ok(None);
    };
    for index in 0..entries as usize {
        let at = directory + 2 + index * 12;
        match u16_at(at) {
            None => return Ok(None),
            Some(TAG) => {}
            Some(_) => continue,
        }
        // Bytes, or "undefined" bytes as some programs mark them.
        let (Some(1 | 7), Some(count)) = (u16_at(at + 2), u32_at(at + 4)) else {
            return Err(refused(Refusal::ExifKeywords));
        };
        let value_at = if count <= 4 { Some(at + 8) } else { u32_at(at + 8) };
        let value_at = value_at
            .filter(|start| start.checked_add(count).is_some_and(|end| end <= block.len()))
            .ok_or_else(|| refused(Refusal::ExifKeywords))?;
        return Ok(Some(Entry { little_endian, at, count, value_at }));
    }
    Ok(None)
}

/// The names in the block's field; `None` for a block without the field.
pub fn keywords(block: &[u8]) -> io::Result<Option<Vec<String>>> {
    let Some(entry) = entry(block)? else {
        return Ok(None);
    };
    let units: Vec<u16> = block[entry.value_at..entry.value_at + entry.count]
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .take_while(|&unit| unit != 0)
        .collect();
    let text = String::from_utf16(&units).map_err(|_| refused(Refusal::ExifKeywords))?;
    Ok(Some(text.split(';').map(str::trim).filter(|name| !name.is_empty()).map(str::to_owned).collect()))
}

/// The block with `names` in its field; `None` for a block without the
/// field, which does not get one.
pub fn with_keywords(block: &[u8], names: &[String]) -> io::Result<Option<Vec<u8>>> {
    let Some(entry) = entry(block)? else {
        return Ok(None);
    };
    // The field has no way to write a name that contains its separator.
    if names.iter().any(|name| name.contains(';')) {
        return Err(refused(Refusal::ExifKeywords));
    }
    let mut value: Vec<u8> = names.join(";").encode_utf16().flat_map(u16::to_le_bytes).collect();
    value.extend_from_slice(&[0, 0]);
    let count = u32::try_from(value.len()).map_err(|_| refused(Refusal::TooLarge))?;
    let mut output = block.to_vec();
    let fits = !entry.inline() && value.len() <= entry.count;
    // An old value at the end of the block makes room; elsewhere its bytes
    // stay where they are, unused, because nothing may move.
    if entry.at_the_end(block.len()) {
        output.truncate(entry.value_at);
    }
    if value.len() <= 4 {
        let mut field = [0u8; 4];
        field[..value.len()].copy_from_slice(&value);
        output[entry.at + 8..entry.at + 12].copy_from_slice(&field);
    } else if fits {
        output.resize(output.len().max(entry.value_at + value.len()), 0);
        output[entry.value_at..entry.value_at + value.len()].copy_from_slice(&value);
        let rest = (entry.value_at + value.len()).min(output.len())..(entry.value_at + entry.count).min(output.len());
        output[rest].fill(0);
    } else {
        if output.len() % 2 == 1 {
            output.push(0);
        }
        let offset = u32::try_from(output.len()).map_err(|_| refused(Refusal::TooLarge))?;
        output.extend_from_slice(&value);
        entry.put_u32(&mut output, entry.at + 8, offset);
    }
    entry.put_u32(&mut output, entry.at + 4, count);
    Ok(Some(output))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::review_xmp::refusal;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| name.to_string()).collect()
    }

    fn value(list: &[&str]) -> Vec<u8> {
        let mut bytes: Vec<u8> = list.join(";").encode_utf16().flat_map(u16::to_le_bytes).collect();
        bytes.extend_from_slice(&[0, 0]);
        bytes
    }

    /// An EXIF block as Windows leaves it: a directory with a camera name,
    /// the keyword field and a pointer to a second directory, then the
    /// values. `last` puts the keyword value at the end of the block;
    /// otherwise the camera name follows it.
    pub(crate) fn block(little_endian: bool, list: &[&str], last: bool) -> Vec<u8> {
        let u16_bytes = |v: u16| if little_endian { v.to_le_bytes() } else { v.to_be_bytes() };
        let u32_bytes = |v: u32| if little_endian { v.to_le_bytes() } else { v.to_be_bytes() };
        let (maker, keywords) = (b"Kamera AG\0".to_vec(), value(list));
        let values_at = 8 + 2 + 2 * 12 + 4;
        let (maker_at, keywords_at) =
            if last { (values_at, values_at + maker.len()) } else { (values_at + keywords.len(), values_at) };
        let mut bytes = if little_endian { b"II".to_vec() } else { b"MM".to_vec() };
        bytes.extend_from_slice(&u16_bytes(42));
        bytes.extend_from_slice(&u32_bytes(8));
        bytes.extend_from_slice(&u16_bytes(2));
        for (tag, kind, count, at) in [(0x010Fu16, 2u16, maker.len(), maker_at), (TAG, 1, keywords.len(), keywords_at)] {
            bytes.extend_from_slice(&u16_bytes(tag));
            bytes.extend_from_slice(&u16_bytes(kind));
            bytes.extend_from_slice(&u32_bytes(count as u32));
            bytes.extend_from_slice(&u32_bytes(at as u32));
        }
        bytes.extend_from_slice(&u32_bytes(0));
        if last {
            bytes.extend_from_slice(&maker);
            bytes.extend_from_slice(&keywords);
        } else {
            bytes.extend_from_slice(&keywords);
            bytes.extend_from_slice(&maker);
        }
        bytes
    }

    /// Whether `new` is `old` in everything but the field: its entry's count
    /// and offset, its value, and what was added at the end.
    pub(crate) fn rest_is_untouched(old: &[u8], new: &[u8]) -> bool {
        let Ok(Some(entry)) = entry(old) else {
            return old == new;
        };
        let value = if entry.inline() { 0..0 } else { entry.value_at..entry.value_at + entry.count };
        let kept = if entry.at_the_end(old.len()) { entry.value_at } else { old.len() };
        new.len() >= kept
            && (0..kept).all(|at| (entry.at + 4..entry.at + 12).contains(&at) || value.contains(&at) || old[at] == new[at])
    }

    /// The camera name, read through its entry: proof that the rest of the
    /// block still says what it said.
    pub(crate) fn maker(block: &[u8]) -> &[u8] {
        let little_endian = &block[..2] == b"II";
        let at = 8 + 2 + 8;
        let bytes: [u8; 4] = block[at..at + 4].try_into().unwrap();
        let offset = if little_endian { u32::from_le_bytes(bytes) } else { u32::from_be_bytes(bytes) } as usize;
        &block[offset..offset + 10]
    }

    #[test]
    fn the_field_is_read_in_either_byte_order() {
        for little_endian in [true, false] {
            let block = block(little_endian, &["Bauwerk", "Mühle", "Алтай"], true);
            assert_eq!(keywords(&block).unwrap().unwrap(), names(&["Bauwerk", "Mühle", "Алтай"]));
        }
        let emptied = with_keywords(&block(true, &["Bauwerk"], true), &[]).unwrap().unwrap();
        assert_eq!(keywords(&emptied).unwrap().unwrap(), names(&[]));
    }

    #[test]
    fn a_block_without_the_field_does_not_get_one() {
        let mut bytes = block(true, &["Bauwerk"], true);
        // Another tag in the field's place.
        bytes[8 + 2 + 12..8 + 2 + 14].copy_from_slice(&0x9C9Bu16.to_le_bytes());
        assert_eq!(keywords(&bytes).unwrap(), None);
        assert_eq!(with_keywords(&bytes, &names(&["Turm"])).unwrap(), None);
        for not_exif in [&b""[..], b"II", b"XX*\0\x08\0\0\0", b"II*\0\xff\xff\0\0"] {
            assert_eq!(keywords(not_exif).unwrap(), None);
            assert_eq!(with_keywords(not_exif, &names(&["Turm"])).unwrap(), None);
        }
    }

    #[test]
    fn a_changed_value_leaves_everything_else_in_its_place() {
        for little_endian in [true, false] {
            for last in [true, false] {
                let original = block(little_endian, &["Bauwerk", "Mühle"], last);
                // Longer, shorter, none at all, and long again.
                let mut current = original.clone();
                for list in [&["Bauwerk", "Mühle", "Leuchtturm"][..], &["Mühle"], &[], &["Bauwerk", "Mühle", "Scheune"]] {
                    current = with_keywords(&current, &names(list)).unwrap().unwrap();
                    assert_eq!(keywords(&current).unwrap().unwrap(), names(list), "{little_endian} {last}");
                    assert_eq!(maker(&current), b"Kamera AG\0");
                    // The directory keeps its place and its other entry.
                    assert_eq!(current[..8 + 2 + 12], original[..8 + 2 + 12]);
                    assert_eq!(current[8 + 2 + 24..8 + 2 + 28], [0, 0, 0, 0]);
                }
                // Back to the first names: a value at the end of the block
                // leaves the block exactly as it was.
                let back = with_keywords(&current, &names(&["Bauwerk", "Mühle"])).unwrap().unwrap();
                assert_eq!(keywords(&back).unwrap().unwrap(), names(&["Bauwerk", "Mühle"]));
                if last {
                    assert_eq!(back, original);
                }
            }
        }
    }

    #[test]
    fn a_value_at_the_end_does_not_pile_up() {
        let mut current = block(true, &["Bauwerk"], true);
        let before = current.len();
        for round in 0..20 {
            let list = if round % 2 == 0 { names(&["Bauwerk", "Leuchtturm"]) } else { names(&["Bauwerk"]) };
            current = with_keywords(&current, &list).unwrap().unwrap();
        }
        assert_eq!(current.len(), before);
    }

    #[test]
    fn a_field_that_makes_no_sense_or_a_name_it_cannot_hold_is_refused() {
        let good = block(true, &["Bauwerk"], true);
        let at = 8 + 2 + 12;
        let mut wrong_type = good.clone();
        wrong_type[at + 2..at + 4].copy_from_slice(&3u16.to_le_bytes());
        let mut beyond = good.clone();
        beyond[at + 8..at + 12].copy_from_slice(&60_000u32.to_le_bytes());
        let mut half_letter = good.clone();
        let value_at = good.len() - value(&["Bauwerk"]).len();
        half_letter[value_at..value_at + 2].copy_from_slice(&0xD800u16.to_le_bytes());
        for bytes in [&wrong_type, &beyond, &half_letter] {
            assert_eq!(refusal(&keywords(bytes).unwrap_err()), Some(Refusal::ExifKeywords));
        }
        for bytes in [&wrong_type, &beyond] {
            assert_eq!(refusal(&with_keywords(bytes, &names(&["Turm"])).unwrap_err()), Some(Refusal::ExifKeywords));
        }
        let error = with_keywords(&good, &names(&["Turm; Tor"])).unwrap_err();
        assert_eq!(refusal(&error), Some(Refusal::ExifKeywords));
    }
}
