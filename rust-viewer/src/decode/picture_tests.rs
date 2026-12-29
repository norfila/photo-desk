//! Colours, sizes and the right way up, for made-up pictures of six flat
//! patches. The colours to expect come from the definitions of the colour
//! spaces, not from a library.

use super::*;
use image::{DynamicImage, ExtendedColorType, ImageEncoder, Rgb, RgbImage};

const PATCHES: [[u8; 3]; 6] = [[200, 60, 40], [40, 180, 70], [30, 70, 200], [128, 128, 128], [10, 10, 10], [240, 220, 180]];
const SIZE: [u32; 2] = [96, 64];

/// Red, green and blue of a colour space as XYZ under the light of profiles
/// (D50), and its gamma.
type Space = ([[f64; 3]; 3], f64);
const ADOBE_RGB: Space = ([[0.60974, 0.31111, 0.01947], [0.20528, 0.62567, 0.06087], [0.14919, 0.06322, 0.74457]], 2.199_218_75);
/// The primaries of Display P3, with the gamma of 2.2 instead of the curve.
const WIDE: Space = ([[0.51512, 0.24120, -0.00105], [0.29198, 0.69225, 0.04189], [0.15710, 0.06657, 0.78407]], 2.2);

/// What a colour of this space is in sRGB; what sRGB cannot show is cut off.
fn in_srgb(colour: [u8; 3], (primaries, gamma): Space) -> [u8; 3] {
    let linear = colour.map(|value| (f64::from(value) / 255.).powf(gamma));
    let xyz: [f64; 3] = std::array::from_fn(|axis| (0..3).map(|channel| primaries[channel][axis] * linear[channel]).sum());
    let from_xyz = [[3.133_856, -1.616_867, -0.490_615], [-0.978_768, 1.916_142, 0.033_454], [0.071_945, -0.228_991, 1.405_243]];
    from_xyz.map(|row: [f64; 3]| encoded((0..3).map(|axis| row[axis] * xyz[axis]).sum()))
}
fn encoded(linear: f64) -> u8 {
    let linear = linear.clamp(0., 1.);
    let value = if linear <= 0.003_130_8 { linear * 12.92 } else { 1.055 * linear.powf(1. / 2.4) - 0.055 };
    (value * 255.).round() as u8
}

/// A colour profile as programs write it, with only the parts it must have.
fn profile(space: &[u8; 4], curves: &[&[u8; 4]], colours: &[(&[u8; 4], [f64; 3])], gamma: f64) -> Vec<u8> {
    let number = |value: f64| ((value * 65536.).round() as i32).to_be_bytes();
    let mut name = b"desc\0\0\0\0\0\0\0\x05Test\0".to_vec();
    name.resize(12 + 5 + 8 + 3 + 67, 0);
    let mut parts: Vec<(&[u8; 4], Vec<u8>)> = vec![(b"desc", name), (b"cprt", b"text\0\0\0\0None\0".to_vec())];
    for (tag, xyz) in colours.iter().chain([&(b"wtpt", [0.9642, 1., 0.8249])]) {
        parts.push((tag, [b"XYZ \0\0\0\0".to_vec(), xyz.iter().flat_map(|value| number(*value)).collect()].concat()));
    }
    for tag in curves {
        parts.push((tag, [b"curv\0\0\0\0\0\0\0\x01".to_vec(), ((gamma * 256.).round() as u16).to_be_bytes().to_vec()].concat()));
    }
    let (mut table, mut data) = ((parts.len() as u32).to_be_bytes().to_vec(), Vec::new());
    let start = 128 + 4 + parts.len() * 12;
    for (tag, content) in parts {
        table.extend(tag);
        table.extend(((start + data.len()) as u32).to_be_bytes());
        table.extend((content.len() as u32).to_be_bytes());
        data.extend(content);
        data.resize(data.len().next_multiple_of(4), 0);
    }
    let mut head = vec![0; 128];
    head[..4].copy_from_slice(&((start + data.len()) as u32).to_be_bytes());
    head[8..12].copy_from_slice(&[2, 0x40, 0, 0]);
    head[12..16].copy_from_slice(b"mntr");
    head[16..20].copy_from_slice(space);
    head[20..24].copy_from_slice(b"XYZ ");
    head[24..36].copy_from_slice(&[7, 0xE8, 0, 1, 0, 1, 0, 0, 0, 0, 0, 0]);
    head[36..40].copy_from_slice(b"acsp");
    head[68..80].copy_from_slice(&[0.9642, 1., 0.8249].map(number).concat());
    [head, table, data].concat()
}
fn rgb_profile((primaries, gamma): Space) -> Vec<u8> {
    let colours: Vec<_> = [b"rXYZ", b"gXYZ", b"bXYZ"].into_iter().zip(primaries).collect();
    profile(b"RGB ", &[b"rTRC", b"gTRC", b"bTRC"], &colours, gamma)
}

struct Folder(PathBuf);
impl Folder {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("photo-desk-pictures-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn patches() -> DynamicImage {
    RgbImage::from_fn(SIZE[0], SIZE[1], |x, y| Rgb(PATCHES[(x / 32 + y / 32 * 3) as usize])).into()
}
/// Writes a picture in the format its name says, without losses where the
/// format can.
fn write(path: &Path, image: &DynamicImage, profile: Option<Vec<u8>>, exif: Option<Vec<u8>>) {
    fn with(mut encoder: impl ImageEncoder, image: &DynamicImage, profile: Option<Vec<u8>>, exif: Option<Vec<u8>>) {
        if let Some(profile) = profile {
            encoder.set_icc_profile(profile).unwrap();
        }
        if let Some(exif) = exif {
            encoder.set_exif_metadata(exif).unwrap();
        }
        encoder.write_image(image.as_bytes(), image.width(), image.height(), ExtendedColorType::from(image.color())).unwrap();
    }
    let file = File::create(path).unwrap();
    match extension(path).as_str() {
        "jpg" => with(image::codecs::jpeg::JpegEncoder::new_with_quality(file, 100), image, profile, exif),
        "png" => with(image::codecs::png::PngEncoder::new(file), image, profile, exif),
        "webp" => with(image::codecs::webp::WebPEncoder::new_lossless(file), image, profile, exif),
        "tif" => {
            let marked = profile.is_some();
            with(image::codecs::tiff::TiffEncoder::new(file), image, profile, exif);
            if marked {
                mark_profile(path);
            }
        }
        _ => {
            assert!(profile.is_none() && exif.is_none());
            image.save(path).unwrap();
        }
    }
}

/// Notes the profile of a TIFF picture as photo programs do: as data of no
/// kind (7), where the library has plain numbers (1).
fn mark_profile(path: &Path) {
    let mut bytes = std::fs::read(path).unwrap();
    assert_eq!(bytes[..4], *b"II*\0");
    let fields = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
    let count = usize::from(u16::from_le_bytes([bytes[fields], bytes[fields + 1]]));
    let mut fields = bytes[fields + 2..][..count * 12].chunks_exact_mut(12);
    fields.find(|field| field[..4] == [0x73, 0x87, 1, 0]).expect("the profile's field")[2] = 7;
    std::fs::write(path, bytes).unwrap();
}

/// How exact the system's own conversion is near black: this far a channel
/// may be off there where a profile is applied. The reader for Linux needs no
/// such room.
const NEAR_BLACK: u8 = if cfg!(windows) {
    20
} else if cfg!(target_os = "macos") {
    6
} else {
    0
};

struct Shown {
    reader: &'static str,
    near_black: u8,
    pixels: Vec<u8>,
    size: [u32; 2],
    original: [u32; 2],
    metadata: Metadata,
}
impl Shown {
    /// The colour in the middle of a patch.
    fn patch(&self, index: u32) -> [u8; 4] {
        let [width, height] = self.size;
        let (x, y) = ((index % 3 * 32 + 16) * width / 96, (index / 3 * 32 + 16) * height / 64);
        let at = ((y * width + x) * 4) as usize;
        self.pixels[at..at + 4].try_into().unwrap()
    }
    fn detail(&self, key: &str) -> Option<&str> {
        self.metadata.get(key).map(String::as_str)
    }
}

/// Everything that is off in a test's pictures. The test goes on, and fails
/// once at its end with the whole list: the systems differ in details, and
/// one run is to say all about one of them.
#[derive(Default)]
struct Faults(Vec<String>);
impl Faults {
    fn unless(&mut self, right: bool, fault: impl FnOnce() -> String) {
        if !right {
            self.0.push(fault());
        }
    }
    fn same<T: PartialEq + std::fmt::Debug>(&mut self, found: T, expected: T, what: &str) {
        self.unless(found == expected, || format!("{what}: {found:?} instead of {expected:?}"));
    }
    /// A picture as the app shows it on this system and, on a Mac, as it does
    /// on Linux too.
    fn shown(&mut self, path: &Path, edge: Option<u32>) -> Vec<Shown> {
        let mut shown = Vec::new();
        match decode(path, edge, false) {
            Ok(picture) => shown.push(Shown {
                reader: "this system",
                near_black: NEAR_BLACK,
                pixels: picture.pixels.to_vec(),
                size: [picture.width, picture.height],
                original: picture.original_size,
                metadata: picture.metadata,
            }),
            Err(error) => self.0.push(format!("{} at {edge:?}: {error}", path.display())),
        }
        #[cfg(target_os = "macos")]
        if !is_heif(path) {
            let (mut metadata, orientation) = metadata_and_orientation(path, false).unwrap();
            let (pixels, width, height, mut original, _) = portable::decode_file(path, edge, &mut metadata).unwrap();
            let (pixels, width, height) = orient(pixels, width, height, orientation);
            if orientation >= 5 {
                original.reverse();
            }
            shown.push(Shown { reader: "Linux", near_black: 0, pixels, size: [width, height], original, metadata });
        }
        shown
    }
    /// The colours of the patches, as they are in the file.
    fn patches(&mut self, shown: &Shown, expected: impl Fn([u8; 3]) -> [u8; 3], tolerance: u8, what: &str) {
        self.compare(shown, expected, |_| tolerance, what);
    }
    /// The colours of the patches where a profile is applied.
    fn converted(&mut self, shown: &Shown, expected: impl Fn([u8; 3]) -> [u8; 3], tolerance: u8, what: &str) {
        self.compare(shown, expected, |expected| if expected < 30 { tolerance.max(shown.near_black) } else { tolerance }, what);
    }
    fn compare(&mut self, shown: &Shown, expected: impl Fn([u8; 3]) -> [u8; 3], tolerance: impl Fn(u8) -> u8, what: &str) {
        for (index, patch) in PATCHES.into_iter().enumerate() {
            let (found, expected) = (shown.patch(index as u32), expected(patch));
            let near = found.iter().zip(expected).all(|(found, expected)| found.abs_diff(expected) <= tolerance(expected));
            self.unless(near && found[3] == 255, || format!("{what}: patch {index} is {found:?} instead of {expected:?}"));
        }
    }
}
impl Drop for Faults {
    fn drop(&mut self) {
        if self.0.is_empty() {
            return;
        }
        let list = self.0.join("\n");
        if std::thread::panicking() {
            println!("off before that:\n{list}");
        } else {
            panic!("{} off:\n{list}", self.0.len());
        }
    }
}

#[test]
fn a_picture_without_a_profile_keeps_its_colours() {
    let (folder, mut faults) = (Folder::new("plain"), Faults::default());
    for (kind, tolerance) in [("png", 0), ("tif", 0), ("bmp", 0), ("webp", 0), ("gif", 1), ("jpg", 2)] {
        let path = folder.0.join(format!("a.{kind}"));
        write(&path, &patches(), None, None);
        for (edge, size) in [(None, SIZE), (Some(48), [48, 32]), (Some(500), SIZE)] {
            for shown in faults.shown(&path, edge) {
                let what = format!("{kind} at {edge:?}, {}", shown.reader);
                faults.same((shown.size, shown.original), (size, SIZE), &what);
                faults.patches(&shown, |patch| patch, tolerance, &what);
                faults.same(shown.pixels.len() as u32, size[0] * size[1] * 4, &what);
                faults.unless(cfg!(windows) || shown.detail("color_profile").is_none(), || format!("{what} has no profile"));
            }
        }
    }
}

#[test]
fn grey_pictures_keep_their_tones() {
    let (folder, mut faults) = (Folder::new("grey"), Faults::default());
    let grey = |patch: [u8; 3]| [patch[0]; 3];
    let picture = image::GrayImage::from_fn(SIZE[0], SIZE[1], |x, y| image::Luma([PATCHES[(x / 32 + y / 32 * 3) as usize][0]]));
    for (kind, tolerance) in [("png", 0), ("tif", 0), ("jpg", 1)] {
        let path = folder.0.join(format!("a.{kind}"));
        write(&path, &picture.clone().into(), None, None);
        for edge in [None, Some(48)] {
            for shown in faults.shown(&path, edge) {
                faults.patches(&shown, grey, tolerance, &format!("grey {kind} at {edge:?}, {}", shown.reader));
            }
        }
    }
    // Windows' reader is not asked: whether it applies a profile for grey
    // depends on its version.
    if cfg!(not(windows)) {
        let path = folder.0.join("profile.png");
        write(&path, &picture.into(), Some(profile(b"GRAY", &[b"kTRC"], &[], 1.8)), None);
        for shown in faults.shown(&path, None) {
            let what = format!("grey with a profile, {}", shown.reader);
            faults.converted(&shown, |patch| [encoded((f64::from(patch[0]) / 255.).powf(1.8)); 3], 1, &what);
            faults.same(shown.detail("color_space"), Some("sRGB (ICC converted)"), &what);
        }
    }
}

#[test]
fn the_colours_of_a_profile_become_srgb() {
    let (folder, mut faults) = (Folder::new("profile"), Faults::default());
    for (name, space) in [("adobe", ADOBE_RGB), ("wide", WIDE)] {
        for (kind, tolerance) in [("png", 2), ("tif", 2), ("webp", 2), ("jpg", 4)] {
            // The reader for Windows finds no profile in WebP: it shows the
            // colours as they are stored.
            if cfg!(windows) && kind == "webp" {
                continue;
            }
            let path = folder.0.join(format!("{name}.{kind}"));
            write(&path, &patches(), Some(rgb_profile(space)), None);
            for edge in [None, Some(48)] {
                for shown in faults.shown(&path, edge) {
                    let what = format!("{name} {kind} at {edge:?}, {}", shown.reader);
                    faults.converted(&shown, |patch| in_srgb(patch, space), tolerance, &what);
                    faults.same(shown.detail("color_space"), Some("sRGB (ICC converted)"), &what);
                    faults.same(shown.detail("color_profile"), Some("Embedded ICC profile"), &what);
                }
            }
        }
    }
    // The difference this makes is one that can be seen.
    assert!(in_srgb(PATCHES[0], ADOBE_RGB)[0] > PATCHES[0][0] + 20);
}

/// Cameras set to Adobe RGB often only say so in a photo's EXIF data.
#[test]
#[cfg(not(windows))]
fn a_photo_marked_as_adobe_rgb_is_taken_as_that() {
    let (folder, mut faults) = (Folder::new("marked"), Faults::default());
    let path = folder.0.join("a.jpg");
    // One directory leads to the next: the photo's, EXIF, and the one that
    // names the colour space (R03 is Adobe RGB).
    let mut exif = b"II*\0\x08\0\0\0".to_vec();
    exif.extend(b"\x01\0\x69\x87\x04\0\x01\0\0\0\x1A\0\0\0\0\0\0\0");
    exif.extend(b"\x02\0\x01\xA0\x03\0\x01\0\0\0\xFF\xFF\0\0\x05\xA0\x04\0\x01\0\0\0\x38\0\0\0\0\0\0\0");
    exif.extend(b"\x01\0\x01\0\x02\0\x04\0\0\0R03\0\0\0\0\0");
    write(&path, &patches(), None, Some(exif));
    for shown in faults.shown(&path, None) {
        faults.converted(&shown, |patch| in_srgb(patch, ADOBE_RGB), 4, &format!("marked in EXIF, {}", shown.reader));
    }
}

#[test]
fn sixteen_bits_and_transparency_arrive() {
    let (folder, mut faults) = (Folder::new("deep"), Faults::default());
    for kind in ["png", "tif"] {
        let path = folder.0.join(format!("a.{kind}"));
        for profile in [None, Some(rgb_profile(ADOBE_RGB))] {
            // The reader for Windows does not apply a profile to 16 bits: it
            // shows the colours as they are stored.
            if cfg!(windows) && profile.is_some() {
                continue;
            }
            let plain = profile.is_none();
            write(&path, &patches().into_rgb16().into(), profile, None);
            for shown in faults.shown(&path, None) {
                let what = format!("16 bits in {kind} {} a profile, {}", if plain { "without" } else { "with" }, shown.reader);
                if plain {
                    faults.patches(&shown, |patch| patch, 2, &what);
                } else {
                    faults.converted(&shown, |patch| in_srgb(patch, ADOBE_RGB), 2, &what);
                }
                faults.same(shown.detail("bit_depth"), Some("16-bit"), &what);
            }
        }
    }
    let alpha = |index: usize| [255_u8, 128, 64, 0, 32, 200][index];
    let mut picture = patches().into_rgba8();
    for (x, y, pixel) in picture.enumerate_pixels_mut() {
        pixel[3] = alpha((x / 32 + y / 32 * 3) as usize);
    }
    let grey = DynamicImage::from(picture.clone()).into_luma_alpha8();
    for (name, picture) in [("colour", DynamicImage::from(picture)), ("grey", grey.into())] {
        let path = folder.0.join(format!("{name}.png"));
        write(&path, &picture, None, None);
        for shown in faults.shown(&path, None) {
            for index in 0..PATCHES.len() {
                let (found, expected) = (shown.patch(index as u32), picture.to_rgba8().get_pixel(index as u32 % 3 * 32 + 16, index as u32 / 3 * 32 + 16).0);
                // The less there is to see of a colour, the less exact it is.
                let tolerance = if expected[3] == 0 { 255 } else { 1 + 128 / expected[3] };
                let near = found[..3].iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= tolerance);
                faults.unless(near && found[3] == expected[3], || format!("{name} with transparency, {}: patch {index} is {found:?} instead of {expected:?}", shown.reader));
            }
        }
    }
}

#[test]
fn a_photo_is_turned_as_its_details_say() {
    let (folder, mut faults) = (Folder::new("turned"), Faults::default());
    let upright = patches().into_rgb8();
    use image::imageops::{flip_horizontal, flip_vertical, rotate90, rotate180, rotate270};
    // As stored, so that it is upright once turned as the number says.
    let stored = |orientation| match orientation {
        2 => flip_horizontal(&upright),
        3 => rotate180(&upright),
        4 => flip_vertical(&upright),
        5 => flip_horizontal(&rotate90(&upright)),
        6 => rotate270(&upright),
        7 => flip_horizontal(&rotate270(&upright)),
        8 => rotate90(&upright),
        _ => upright.clone(),
    };
    for orientation in 1..=8_u8 {
        for kind in ["jpg", "png", "webp"] {
            let path = folder.0.join(format!("{orientation}.{kind}"));
            let exif = [b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec(), vec![orientation, 0, 0, 0, 0, 0, 0, 0]].concat();
            write(&path, &stored(orientation).into(), None, Some(exif));
            for (edge, size) in [(None, SIZE), (Some(48), [48, 32])] {
                for shown in faults.shown(&path, edge) {
                    let what = format!("{kind} turned as {orientation} at {edge:?}, {}", shown.reader);
                    faults.same((shown.size, shown.original), (size, SIZE), &what);
                    faults.patches(&shown, |patch| patch, 2, &what);
                }
            }
        }
    }
}

/// Photos as phones store them: on their side, with Display P3, and the
/// turn noted in the container. The two pictures were made for this test.
#[test]
fn heic_and_avif_show_their_colours_upright() {
    // Display P3 has the curve of sRGB instead of a gamma.
    let expected = |patch: [u8; 3]| {
        let linear = patch.map(|value| {
            let value = f64::from(value) / 255.;
            if value <= 0.040_45 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
        });
        [[1.224_94, -0.224_94, 0.], [-0.042_06, 1.042_06, 0.], [-0.019_64, -0.078_64, 1.098_27]].map(|row: [f64; 3]| encoded((0..3).map(|channel| row[channel] * linear[channel]).sum()))
    };
    let (pictures, mut faults) = (Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/pictures"), Faults::default());
    // Windows reads AVIF only with an extension from its store. That extension
    // turns the colours of the second HEIC, whose video stream names Display P3
    // too, into sRGB by itself: they must not be converted twice.
    for name in if cfg!(windows) { &["patches.heic", "patches-p3-named.heic"][..] } else { &["patches.heic", "patches.avif"] } {
        let path = pictures.join(name);
        for (edge, size) in [(None, SIZE), (Some(48), [48, 32])] {
            for shown in faults.shown(&path, edge) {
                let what = format!("{name} at {edge:?}");
                faults.same((shown.size, shown.original), (size, SIZE), &what);
                faults.converted(&shown, expected, 6, &what);
                faults.same(shown.detail("color_space"), Some("sRGB (ICC converted)"), &what);
            }
        }
        let indexed = read_metadata(&path).unwrap();
        let size = ["width", "height"].map(|key| indexed.get(key).map(String::as_str));
        // Windows knows it before the picture is decoded only with an
        // extension from its store.
        let unknown = cfg!(windows) && size == [None, None];
        faults.unless(unknown || size == [Some("96"), Some("64")], || format!("{name}, without decoding it: {size:?}"));
    }
}

/// Windows' own reader for HEIC gets these wrong, by up to 13.
#[test]
#[cfg(windows)]
fn a_heic_that_says_it_is_in_srgb_keeps_its_colours() {
    let (path, mut faults) = (Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/pictures/patches-srgb.heic"), Faults::default());
    for edge in [None, Some(48)] {
        for shown in faults.shown(&path, edge) {
            let what = format!("sRGB at {edge:?}");
            faults.patches(&shown, |patch| patch, 3, &what);
            faults.same(shown.detail("color_space"), Some("sRGB (assumed)"), &what);
            faults.same(shown.detail("bit_depth"), Some("8-bit"), &what);
        }
    }
}

/// Neither a picture nor a crash: an error, or what there is of the photo.
#[test]
fn a_damaged_photo_does_no_harm() {
    let folder = Folder::new("damaged");
    let picture = RgbImage::from_fn(600, 400, |x, y| Rgb([(x * 7 + y * 3) as u8, (x ^ y) as u8, (y * 5) as u8]));
    for kind in ["jpg", "png", "tif", "webp", "bmp", "gif"] {
        let whole = folder.0.join(format!("whole.{kind}"));
        write(&whole, &picture.clone().into(), None, None);
        let bytes = std::fs::read(&whole).unwrap();
        for part in [0, 3, 40, bytes.len() / 2] {
            let path = folder.0.join(format!("{part}.{kind}"));
            std::fs::write(&path, &bytes[..part]).unwrap();
            for edge in [None, Some(100)] {
                match decode(&path, edge, false) {
                    Ok(shown) => assert!(part > 40 && shown.original_size == [600, 400], "{part} bytes of a {kind}"),
                    Err(error) => assert!(!error.is_empty()),
                }
            }
        }
        let text = folder.0.join(format!("text.{kind}"));
        std::fs::write(&text, "This is no picture, whatever its name says. ".repeat(50)).unwrap();
        assert!(decode(&text, None, false).is_err(), "text called {kind}");
    }
}

/// A large photo as a thumbnail, beside one made slowly and carefully. Its
/// blue has stripes of three pixels, which have to become an even tone.
#[test]
fn a_large_photo_gets_a_good_thumbnail() {
    let (folder, mut faults) = (Folder::new("large"), Faults::default());
    let picture = RgbImage::from_fn(3000, 2000, |x, y| {
        let wave = |value: f32| (127. + 110. * value.sin()) as u8;
        let (x, y) = (x as f32, y as f32);
        Rgb([wave((x * x + y * y) / 90_000.), wave(x / 31.), wave(x * 2. + y / 5.)])
    });
    let path = folder.0.join("a.jpg");
    write(&path, &picture.clone().into(), None, None);
    let careful = image::imageops::resize(&picture, 384, 256, image::imageops::FilterType::Lanczos3);
    for shown in faults.shown(&path, Some(384)) {
        assert_eq!((shown.size, shown.original), ([384, 256], [3000, 2000]), "{}", shown.reader);
        let difference: f64 = shown.pixels.chunks_exact(4).zip(careful.pixels()).map(|(a, b)| (0..3).map(|channel| f64::from(a[channel].abs_diff(b[channel]))).sum::<f64>()).sum::<f64>() / (384. * 256. * 3.);
        assert!(difference < 4., "{}: differs by {difference}", shown.reader);
        let blue = shown.pixels.chunks_exact(4).map(|pixel| i32::from(pixel[2]));
        let (least, most) = (blue.clone().min().unwrap(), blue.max().unwrap());
        assert!(most - least < 40, "{}: stripes from {least} to {most}", shown.reader);
    }
}

/// For a look at real photos: opens those in the folder that
/// `PHOTO_DESK_PICTURES` names, prints sizes, colours and times without
/// their names, and writes what it got into the folder `shown` there.
#[test]
#[ignore]
fn pictures_of_a_folder() {
    let folder = PathBuf::from(std::env::var_os("PHOTO_DESK_PICTURES").expect("PHOTO_DESK_PICTURES names a folder"));
    let out = folder.join("shown");
    std::fs::create_dir_all(&out).unwrap();
    let mut photos: Vec<_> = std::fs::read_dir(&folder).unwrap().flatten().map(|entry| entry.path()).filter(|path| path.is_file()).collect();
    photos.sort();
    for (index, path) in photos.iter().enumerate() {
        for edge in [Some(384), Some(1920), None] {
            let started = Instant::now();
            match decode(path, edge, edge.is_none()) {
                Ok(photo) => {
                    let detail = |key: &str| photo.metadata.get(key).cloned().unwrap_or_default();
                    println!(
                        "{index} {} at {edge:?}: {}x{} of {:?} in {:.0} ms, {}, {} {}",
                        photo.format, photo.width, photo.height, photo.original_size, started.elapsed().as_secs_f64() * 1000., detail("bit_depth"), detail("color_space"), detail("raw_rendering")
                    );
                    let name = format!("{index}-{}.png", edge.map_or("full".into(), |edge| edge.to_string()));
                    RgbaImage::from_raw(photo.width, photo.height, photo.pixels.to_vec()).unwrap().save(out.join(name)).unwrap();
                }
                Err(error) => println!("{index} at {edge:?}: {error}"),
            }
        }
    }
}
