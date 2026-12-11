//! The older IPTC keyword block that some photos carry beside their XMP: a
//! JPEG's "Photoshop 3.0" segment holds numbered resources, one of which
//! (0x0404) is a list of IPTC datasets, one keyword per 2:25 dataset.
//!
//! This module only takes such a segment apart and puts it back together.
//! Everything it is not asked to change is written back byte for byte, and
//! anything it does not fully understand is refused, not guessed at.

use crate::review_xmp::{refused, Refusal};
use std::io;

pub const SEGMENT_HEADER: &[u8] = b"Photoshop 3.0\0";
const RESOURCE_SIGNATURE: &[u8] = b"8BIM";
const IPTC_RESOURCE: u16 = 0x0404;
const DIGEST_RESOURCE: u16 = 0x0425;
const DATASET_MARKER: u8 = 0x1C;
/// Record 2, dataset 25: one keyword.
const KEYWORD: (u8, u8) = (2, 25);
/// Record 1, dataset 90: the character set of the text in record 2.
const CHARACTER_SET: (u8, u8) = (1, 90);
const UTF8_ESCAPE: &[u8] = b"\x1b%G";
/// The largest value a dataset's two-byte length can state.
const MAX_DATASET: usize = 0x7FFF;

/// One numbered resource of a Photoshop segment.
struct Resource<'a> {
    id: u16,
    /// The name with its length byte and padding, exactly as stored.
    name: &'a [u8],
    data: std::borrow::Cow<'a, [u8]>,
}

/// One IPTC dataset: record, number and value.
struct Dataset<'a> {
    record: u8,
    number: u8,
    data: std::borrow::Cow<'a, [u8]>,
}

fn resources(payload: &[u8]) -> io::Result<Vec<Resource<'_>>> {
    let unreadable = || refused(Refusal::IptcUnreadable);
    let mut found = Vec::new();
    let mut at = 0;
    while at < payload.len() {
        // A single padding byte may close the segment.
        if payload.len() - at == 1 && payload[at] == 0 {
            break;
        }
        if payload.get(at..at + 4) != Some(RESOURCE_SIGNATURE) {
            return Err(unreadable());
        }
        let id = u16::from_be_bytes(payload.get(at + 4..at + 6).ok_or_else(unreadable)?.try_into().unwrap());
        let name_length = *payload.get(at + 6).ok_or_else(unreadable)? as usize;
        // The length byte and the name together are padded to an even size.
        let name_size = (1 + name_length).div_ceil(2) * 2;
        let name_end = at + 6 + name_size;
        let name = payload.get(at + 6..name_end).ok_or_else(unreadable)?;
        let size = u32::from_be_bytes(payload.get(name_end..name_end + 4).ok_or_else(unreadable)?.try_into().unwrap())
            as usize;
        let data_start = name_end + 4;
        let data = payload.get(data_start..data_start + size).ok_or_else(unreadable)?;
        found.push(Resource { id, name, data: data.into() });
        at = data_start + size + size % 2;
    }
    Ok(found)
}

fn write_resources(resources: &[Resource<'_>]) -> Vec<u8> {
    let mut output = Vec::new();
    for resource in resources {
        output.extend_from_slice(RESOURCE_SIGNATURE);
        output.extend_from_slice(&resource.id.to_be_bytes());
        output.extend_from_slice(resource.name);
        output.extend_from_slice(&(resource.data.len() as u32).to_be_bytes());
        output.extend_from_slice(&resource.data);
        if resource.data.len() % 2 == 1 {
            output.push(0);
        }
    }
    output
}

/// The datasets of an IPTC block, and the zero bytes some writers pad it with.
fn datasets(block: &[u8]) -> io::Result<(Vec<Dataset<'_>>, &[u8])> {
    let unreadable = || refused(Refusal::IptcUnreadable);
    let mut found = Vec::new();
    let mut at = 0;
    while at < block.len() {
        if block[at] != DATASET_MARKER {
            let rest = &block[at..];
            if rest.iter().all(|&byte| byte == 0) {
                return Ok((found, rest));
            }
            return Err(unreadable());
        }
        let header = block.get(at..at + 5).ok_or_else(unreadable)?;
        let length = u16::from_be_bytes([header[3], header[4]]) as usize;
        // A set top bit announces a longer, differently stored value.
        if length > MAX_DATASET {
            return Err(unreadable());
        }
        let data = block.get(at + 5..at + 5 + length).ok_or_else(unreadable)?;
        found.push(Dataset { record: header[1], number: header[2], data: data.into() });
        at += 5 + length;
    }
    Ok((found, &[]))
}

fn write_datasets(datasets: &[Dataset<'_>], padding: &[u8]) -> Vec<u8> {
    let mut output = Vec::new();
    for dataset in datasets {
        output.extend_from_slice(&[DATASET_MARKER, dataset.record, dataset.number]);
        output.extend_from_slice(&(dataset.data.len() as u16).to_be_bytes());
        output.extend_from_slice(&dataset.data);
    }
    output.extend_from_slice(padding);
    output
}

/// How the text of a block's keywords is stored.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Text {
    /// The block says so (dataset 1:90).
    Utf8,
    /// The block names no character set; only plain ASCII is certain.
    Unstated,
    /// The block names a character set this program does not write.
    Other,
}

fn text_of(datasets: &[Dataset<'_>]) -> Text {
    match datasets.iter().find(|d| (d.record, d.number) == CHARACTER_SET) {
        Some(set) if set.data.as_ref() == UTF8_ESCAPE => Text::Utf8,
        Some(_) => Text::Other,
        None => Text::Unstated,
    }
}

/// The keywords in a Photoshop segment's IPTC block, in their order.
/// `payload` is the segment after its "Photoshop 3.0" header. `None` when
/// the segment has no IPTC keywords at all.
pub fn keywords(payload: &[u8]) -> io::Result<Option<Vec<String>>> {
    let resources = resources(payload)?;
    let Some(block) = resources.iter().find(|r| r.id == IPTC_RESOURCE) else {
        return Ok(None);
    };
    block_keywords(&block.data)
}

/// The keywords of a bare IPTC block, as a TIFF stores it.
pub fn block_keywords(block: &[u8]) -> io::Result<Option<Vec<String>>> {
    let (datasets, _) = datasets(block)?;
    let text = text_of(&datasets);
    let mut found = Vec::new();
    for dataset in datasets.iter().filter(|d| (d.record, d.number) == KEYWORD) {
        let certain = text == Text::Utf8 || (text == Text::Unstated && dataset.data.is_ascii());
        let value = std::str::from_utf8(&dataset.data)
            .ok()
            .filter(|_| certain)
            .ok_or_else(|| refused(Refusal::IptcCharacterSet))?;
        found.push(value.to_owned());
    }
    Ok((!found.is_empty()).then_some(found))
}

/// The segment with its IPTC keywords replaced by `keywords`. `None` when the
/// segment has no IPTC keywords: they are updated where a photo already has
/// them and never added. A digest of the block that was right before stays
/// right.
pub fn with_keywords(payload: &[u8], keywords: &[String]) -> io::Result<Option<Vec<u8>>> {
    let mut resources = resources(payload)?;
    let Some(index) = resources.iter().position(|r| r.id == IPTC_RESOURCE) else {
        return Ok(None);
    };
    let block = resources[index].data.clone().into_owned();
    let (datasets, padding) = datasets(&block)?;
    let Some(first) = datasets.iter().position(|d| (d.record, d.number) == KEYWORD) else {
        return Ok(None);
    };
    let text = text_of(&datasets);
    if text == Text::Other || (text == Text::Unstated && keywords.iter().any(|k| !k.is_ascii())) {
        return Err(refused(Refusal::IptcCharacterSet));
    }
    if keywords.iter().any(|k| k.len() > MAX_DATASET) {
        return Err(refused(Refusal::TooLarge));
    }
    let mut updated: Vec<Dataset<'_>> = Vec::with_capacity(datasets.len() + keywords.len());
    for (position, dataset) in datasets.iter().enumerate() {
        if position == first {
            updated.extend(keywords.iter().map(|k| Dataset {
                record: KEYWORD.0,
                number: KEYWORD.1,
                data: k.as_bytes().into(),
            }));
        }
        if (dataset.record, dataset.number) != KEYWORD {
            updated.push(Dataset { record: dataset.record, number: dataset.number, data: dataset.data.clone() });
        }
    }
    let new_block = write_datasets(&updated, padding);
    // Other programs compare this digest with the block to see who wrote last.
    let digest_was_right = resources
        .iter()
        .find(|r| r.id == DIGEST_RESOURCE)
        .map(|digest| digest.data.as_ref() == md5(&block));
    resources[index].data = new_block.clone().into();
    if digest_was_right == Some(true) {
        if let Some(digest) = resources.iter_mut().find(|r| r.id == DIGEST_RESOURCE) {
            digest.data = md5(&new_block).to_vec().into();
        }
    }
    Ok(Some(write_resources(&resources)))
}

/// MD5 (RFC 1321), only for the IPTC block's digest.
fn md5(message: &[u8]) -> [u8; 16] {
    const SHIFTS: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9,
        14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15,
        21, 6, 10, 15, 21,
    ];
    let constants: [u32; 64] = std::array::from_fn(|i| ((i as f64 + 1.).sin().abs() * 4_294_967_296.) as u32);
    let mut state: [u32; 4] = [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476];
    let mut padded = message.to_vec();
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&((message.len() as u64).wrapping_mul(8)).to_le_bytes());
    for chunk in padded.chunks_exact(64) {
        let words: [u32; 16] = std::array::from_fn(|i| u32::from_le_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap()));
        let [mut a, mut b, mut c, mut d] = state;
        for i in 0..64 {
            let (mixed, word) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let sum = a.wrapping_add(mixed).wrapping_add(constants[i]).wrapping_add(words[word]);
            (a, d, c) = (d, c, b);
            b = b.wrapping_add(sum.rotate_left(SHIFTS[i]));
        }
        for (value, add) in state.iter_mut().zip([a, b, c, d]) {
            *value = value.wrapping_add(add);
        }
    }
    let mut digest = [0u8; 16];
    for (index, value) in state.iter().enumerate() {
        digest[index * 4..index * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    digest
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn dataset(record: u8, number: u8, data: &[u8]) -> Vec<u8> {
        let mut bytes = vec![DATASET_MARKER, record, number];
        bytes.extend_from_slice(&(data.len() as u16).to_be_bytes());
        bytes.extend_from_slice(data);
        bytes
    }

    fn resource(id: u16, name: &[u8], data: &[u8]) -> Vec<u8> {
        let mut bytes = RESOURCE_SIGNATURE.to_vec();
        bytes.extend_from_slice(&id.to_be_bytes());
        bytes.extend_from_slice(name);
        bytes.extend_from_slice(&(data.len() as u32).to_be_bytes());
        bytes.extend_from_slice(data);
        if data.len() % 2 == 1 {
            bytes.push(0);
        }
        bytes
    }

    /// A segment as an editor leaves it: a resource before the IPTC block,
    /// the block with other datasets around its keywords, its digest, and a
    /// resource after.
    pub(crate) fn segment(utf8: bool, keywords: &[&str]) -> (Vec<u8>, Vec<u8>) {
        let mut block = Vec::new();
        if utf8 {
            block.extend(dataset(1, 90, UTF8_ESCAPE));
        }
        block.extend(dataset(2, 0, &[0, 4]));
        block.extend(dataset(2, 5, b"A title"));
        for keyword in keywords {
            block.extend(dataset(2, 25, keyword.as_bytes()));
        }
        block.extend(dataset(2, 116, b"Someone"));
        let mut payload = resource(0x03ED, &[0, 0], &[0, 72, 0, 0, 0, 1, 0, 1, 0, 72, 0, 0, 0, 1, 0, 1]);
        payload.extend(resource(IPTC_RESOURCE, &[0, 0], &block));
        payload.extend(resource(DIGEST_RESOURCE, &[0, 0], &md5(&block)));
        payload.extend(resource(0x040C, &[4, b'n', b'a', b'm', b'e', 0], &[1, 2, 3]));
        (payload, block)
    }

    /// Everything in a segment but its keywords and the digest's value, for
    /// tests that a write left the rest alone.
    pub(crate) fn others(payload: &[u8]) -> Vec<Vec<u8>> {
        let mut found = Vec::new();
        for resource in resources(payload).unwrap() {
            match resource.id {
                DIGEST_RESOURCE => found.push(resource.name.to_vec()),
                IPTC_RESOURCE => {
                    let (sets, padding) = datasets(&resource.data).unwrap();
                    for set in sets.iter().filter(|d| (d.record, d.number) != KEYWORD) {
                        found.push([&[set.record, set.number][..], &set.data].concat());
                    }
                    found.push(padding.to_vec());
                }
                id => found.push([&id.to_be_bytes()[..], resource.name, &resource.data].concat()),
            }
        }
        found
    }

    /// Whether the segment's digest fits its IPTC block; `None` without one.
    pub(crate) fn digest_is_right(payload: &[u8]) -> Option<bool> {
        let resources = resources(payload).unwrap();
        let block = resources.iter().find(|r| r.id == IPTC_RESOURCE)?;
        let digest = resources.iter().find(|r| r.id == DIGEST_RESOURCE)?;
        Some(digest.data.as_ref() == md5(&block.data))
    }

    #[test]
    fn md5_matches_the_published_test_values() {
        for (message, digest) in [
            ("", "d41d8cd98f00b204e9800998ecf8427e"),
            ("a", "0cc175b9c0f1b6a831c399e269772661"),
            ("abc", "900150983cd24fb0d6963f7d28e17f72"),
            ("message digest", "f96b697d7cb7938d525a2f31aaf161d0"),
            ("abcdefghijklmnopqrstuvwxyz", "c3fcd3d76192e4007dfb496cca67e13b"),
            (
                "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789",
                "d174ab98d277d9f5a5611c2c9f419d9f",
            ),
            (
                "12345678901234567890123456789012345678901234567890123456789012345678901234567890",
                "57edf4a22be3c955ac49da2e2107b67a",
            ),
        ] {
            assert_eq!(hex(&md5(message.as_bytes())), digest, "{message:?}");
        }
    }

    #[test]
    fn keywords_are_read_in_their_order() {
        let (payload, _) = segment(true, &["Höfe", "Turm"]);
        assert_eq!(keywords(&payload).unwrap(), Some(vec!["Höfe".to_owned(), "Turm".to_owned()]));
        let (payload, _) = segment(true, &[]);
        assert_eq!(keywords(&payload).unwrap(), None, "a block without keywords");
        assert_eq!(keywords(&resource(0x03ED, &[0, 0], &[1, 2])).unwrap(), None, "no IPTC block");
    }

    #[test]
    fn writing_back_what_was_read_changes_nothing() {
        for utf8 in [true, false] {
            let (payload, _) = segment(utf8, &["Plant", "Fungus"]);
            let read = keywords(&payload).unwrap().unwrap();
            assert_eq!(with_keywords(&payload, &read).unwrap().unwrap(), payload);
        }
    }

    #[test]
    fn only_the_keywords_and_the_digest_change() {
        let (payload, _) = segment(true, &["Bauwerk", "Turm"]);
        let updated = with_keywords(&payload, &["Bauwerk".into(), "Speicher".into(), "Wald".into()]).unwrap().unwrap();
        let (expected, block) = segment(true, &["Bauwerk", "Speicher", "Wald"]);
        assert_eq!(updated, expected, "other resources and datasets stay, in place");
        // The digest follows the block, as it did before.
        let after = resources(&updated).unwrap();
        assert_eq!(after.iter().find(|r| r.id == DIGEST_RESOURCE).unwrap().data.as_ref(), md5(&block));
        // Removing every keyword leaves the rest of the block.
        let emptied = with_keywords(&payload, &[]).unwrap().unwrap();
        assert_eq!(emptied, segment(true, &[]).0);
        assert_eq!(keywords(&emptied).unwrap(), None);
    }

    #[test]
    fn a_digest_that_was_already_stale_is_left_alone() {
        let (mut payload, _) = segment(true, &["Bauwerk"]);
        let stale = [7u8; 16];
        let at = payload.windows(2).position(|w| w == DIGEST_RESOURCE.to_be_bytes()).unwrap() + 8;
        payload[at..at + 16].copy_from_slice(&stale);
        let updated = with_keywords(&payload, &["Turm".into()]).unwrap().unwrap();
        let after = resources(&updated).unwrap();
        assert_eq!(after.iter().find(|r| r.id == DIGEST_RESOURCE).unwrap().data.as_ref(), stale);
    }

    #[test]
    fn keywords_are_never_added_to_a_block_without_them() {
        let (payload, _) = segment(true, &[]);
        assert_eq!(with_keywords(&payload, &["Bauwerk".into()]).unwrap(), None);
        assert_eq!(with_keywords(&resource(0x03ED, &[0, 0], &[1, 2]), &["Bauwerk".into()]).unwrap(), None);
    }

    #[test]
    fn text_in_an_unnamed_character_set_is_refused_not_guessed() {
        // No character set named: plain ASCII is certain, an umlaut is not.
        let (payload, _) = segment(false, &["Bauwerk"]);
        assert!(with_keywords(&payload, &["Turm".into()]).unwrap().is_some());
        assert!(with_keywords(&payload, &["Höfe".into()]).is_err());
        let mut block = dataset(2, 25, &[b'V', 0xF6, b'g', b'e', b'l']);
        block.extend(dataset(2, 25, b"Turm"));
        let latin = resource(IPTC_RESOURCE, &[0, 0], &block);
        assert!(keywords(&latin).is_err());
        // A character set this program does not write.
        let mut block = dataset(1, 90, b"\x1b-A");
        block.extend(dataset(2, 25, b"Bauwerk"));
        assert!(with_keywords(&resource(IPTC_RESOURCE, &[0, 0], &block), &["Turm".into()]).is_err());
    }

    #[test]
    fn damaged_blocks_are_refused() {
        let (payload, _) = segment(true, &["Bauwerk"]);
        assert!(keywords(&payload[..payload.len() - 3]).is_err(), "cut short");
        let mut wrong = payload.clone();
        wrong[0] = b'X';
        assert!(with_keywords(&wrong, &[]).is_err(), "not a resource");
        let mut block = dataset(2, 25, b"Bauwerk");
        block.extend_from_slice(&[9, 9, 9]);
        assert!(keywords(&resource(IPTC_RESOURCE, &[0, 0], &block)).is_err(), "stray bytes");
        // Zero padding after the datasets is kept.
        let mut block = dataset(2, 25, b"Bauwerk");
        block.push(0);
        let padded = resource(IPTC_RESOURCE, &[0, 0], &block);
        assert_eq!(with_keywords(&padded, &["Bauwerk".into()]).unwrap().unwrap(), padded);
    }
}
