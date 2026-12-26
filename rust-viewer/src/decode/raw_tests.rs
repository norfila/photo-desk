//! RAW files made up by the tests: six coloured patches in an uneven layout,
//! so that a wrong size, orientation or colour shows on every computer, also
//! without anyone's photos.
use super::*;

/// How the sensor data is stored; each kind needs another part of LibRaw.
#[derive(Clone, Copy, Debug)]
enum Kind {
    /// 16 bit, not compressed, with a black level.
    Plain,
    /// Floating-point numbers packed with zlib.
    Deflated,
    /// Lossy DNG: full colours in a JPEG.
    Lossy,
}

const PATCH: usize = 64;
const COLUMNS: usize = 3;
const ROWS: usize = 2;
const NAMES: [&str; 6] = ["red", "green", "blue", "white", "grey", "orange"];
/// The light on each patch in linear sRGB, in the order the sensor stores
/// them: three in the upper row, three in the lower one.
const LIGHT: [[f64; 3]; 6] = [
    [0.80, 0.05, 0.05],
    [0.05, 0.60, 0.10],
    [0.05, 0.10, 0.70],
    [1.00, 1.00, 1.00],
    [0.20, 0.20, 0.20],
    [0.80, 0.40, 0.05],
];
/// The camera's own preview, on purpose with other colours.
const PREVIEW: [[u8; 3]; 6] = [
    [200, 30, 40],
    [30, 160, 60],
    [20, 50, 190],
    [250, 250, 250],
    [15, 15, 15],
    [240, 140, 20],
];
/// What the sensor sees of a white surface; the white balance undoes it.
const NEUTRAL: [f64; 3] = [0.5, 1.0, 0.7];

/// How the patches lie in the picture as it is shown, for each orientation.
fn shown(orientation: u16) -> (&'static [&'static str], usize) {
    match orientation {
        1 => (&["red", "green", "blue", "white", "grey", "orange"], 3),
        3 => (&["orange", "grey", "white", "blue", "green", "red"], 3),
        6 => (&["white", "red", "grey", "green", "orange", "blue"], 2),
        8 => (&["blue", "orange", "green", "grey", "red", "white"], 2),
        _ => unreachable!(),
    }
}

/// LibRaw's brightness curve (the one of ITU-R BT.709) for a developed photo.
fn developed(light: f64) -> f64 {
    255. * if light < 0.018 { light * 4.5 } else { 1.099 * light.powf(0.45) - 0.099 }
}

struct Entry {
    tag: u16,
    kind: u16,
    count: usize,
    bytes: Vec<u8>,
}
fn short(tag: u16, values: &[u16]) -> Entry {
    Entry { tag, kind: 3, count: values.len(), bytes: values.iter().flat_map(|v| v.to_le_bytes()).collect() }
}
fn long(tag: u16, values: &[usize]) -> Entry {
    Entry { tag, kind: 4, count: values.len(), bytes: values.iter().flat_map(|&v| (v as u32).to_le_bytes()).collect() }
}
fn rational(tag: u16, signed: bool, values: &[f64]) -> Entry {
    let bytes = values.iter().flat_map(|v| [((v * 10_000.).round() as i32).to_le_bytes(), 10_000i32.to_le_bytes()].concat()).collect();
    Entry { tag, kind: if signed { 10 } else { 5 }, count: values.len(), bytes }
}
fn bytes(tag: u16, values: &[u8]) -> Entry {
    Entry { tag, kind: 1, count: values.len(), bytes: values.to_vec() }
}
fn text(tag: u16, value: &str) -> Entry {
    let bytes = [value.as_bytes(), &[0]].concat();
    Entry { tag, kind: 2, count: bytes.len(), bytes }
}
/// Appends a directory to the file and returns where it starts.
fn directory(file: &mut Vec<u8>, mut entries: Vec<Entry>) -> usize {
    entries.sort_by_key(|entry| entry.tag);
    for entry in &mut entries {
        if entry.bytes.len() > 4 {
            file.resize(file.len().next_multiple_of(2), 0);
            let at = file.len() as u32;
            file.append(&mut entry.bytes);
            entry.bytes = at.to_le_bytes().to_vec();
        }
        entry.bytes.resize(4, 0);
    }
    file.resize(file.len().next_multiple_of(2), 0);
    let at = file.len();
    file.extend((entries.len() as u16).to_le_bytes());
    for entry in entries {
        file.extend(entry.tag.to_le_bytes());
        file.extend(entry.kind.to_le_bytes());
        file.extend((entry.count as u32).to_le_bytes());
        file.extend(entry.bytes);
    }
    file.extend([0; 4]);
    at
}

fn jpeg(patch: usize, colours: &[[u8; 3]; 6]) -> Vec<u8> {
    let image = image::RgbImage::from_fn((patch * COLUMNS) as u32, (patch * ROWS) as u32, |x, y| {
        image::Rgb(colours[y as usize / patch * COLUMNS + x as usize / patch])
    });
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 100).encode_image(&image).unwrap();
    bytes
}

/// A small DNG file. With a preview it is a quarter of the sensor's area, so
/// that a sensor development still has something to add.
fn dng(kind: Kind, orientation: u16, preview: bool) -> Vec<u8> {
    let (width, height) = (PATCH * COLUMNS, PATCH * ROWS);
    // Red, green, green, blue: which colour the sensor sees at a place.
    let seen = |x: usize, y: usize| {
        let channel = [[0, 1], [1, 2]][y % 2][x % 2];
        LIGHT[y / PATCH * COLUMNS + x / PATCH][channel] * NEUTRAL[channel]
    };
    let mut file = b"II*\0\0\0\0\0".to_vec();
    let mut sensor = match kind {
        Kind::Plain => {
            let (black, white) = (512u16, 15_000u16);
            for y in 0..height {
                for x in 0..width {
                    let value = f64::from(black) + seen(x, y) * f64::from(white - black);
                    file.extend((value.round() as u16).to_le_bytes());
                }
            }
            vec![short(258, &[16]), short(259, &[1]), short(50714, &[black]), short(50717, &[white])]
        }
        Kind::Deflated => {
            let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
            for y in 0..height {
                // The highest byte of every number first, then the next one,
                // and of each byte only the difference to the one before.
                let row: Vec<[u8; 4]> = (0..width).map(|x| (seen(x, y) as f32).to_be_bytes()).collect();
                let planes: Vec<u8> = (0..4).flat_map(|plane| row.iter().map(move |value| value[plane])).collect();
                let differences: Vec<u8> = (0..planes.len()).map(|i| planes[i].wrapping_sub(if i == 0 { 0 } else { planes[i - 1] })).collect();
                std::io::Write::write_all(&mut packed, &differences).unwrap();
            }
            file.extend(packed.finish().unwrap());
            vec![short(258, &[32]), short(259, &[8]), short(317, &[3]), short(339, &[3]), short(50717, &[1])]
        }
        Kind::Lossy => {
            let stored = LIGHT.map(|light| {
                std::array::from_fn(|channel| {
                    let value = light[channel] * NEUTRAL[channel];
                    (255. * if value <= 0.003_130_8 { value * 12.92 } else { 1.055 * value.powf(1. / 2.4) - 0.055 }).round() as u8
                })
            });
            file.extend(jpeg(PATCH, &stored));
            vec![short(258, &[8, 8, 8]), short(259, &[34892])]
        }
    };
    let samples = if matches!(kind, Kind::Lossy) { 3 } else { 1 };
    sensor.extend([
        long(254, &[0]),
        long(256, &[width]),
        long(257, &[height]),
        short(262, &[if samples == 3 { 34892 } else { 32803 }]),
        long(273, &[8]),
        short(277, &[samples]),
        long(278, &[height]),
        long(279, &[file.len() - 8]),
    ]);
    if samples == 1 {
        sensor.extend([short(33421, &[2, 2]), bytes(33422, &[0, 1, 1, 2])]);
    }
    let mut first = vec![
        text(271, "Example"),
        text(272, "Six patches"),
        short(274, &[orientation]),
        bytes(50706, &[1, 4, 0, 0]),
        bytes(50707, &[1, 1, 0, 0]),
        text(50708, "Example Six patches"),
        // From XYZ to the camera's colours: a camera that sees linear sRGB.
        rational(50721, true, &[3.2405, -1.5371, -0.4985, -0.9693, 1.8760, 0.0416, 0.0556, -0.2040, 1.0572]),
        rational(50728, false, &NEUTRAL),
        short(50778, &[21]),
    ];
    if preview {
        let picture = jpeg(PATCH / 2, &PREVIEW);
        let at = file.len();
        file.extend(&picture);
        let sensor = directory(&mut file, sensor);
        first.extend([
            long(254, &[1]),
            long(256, &[width / 2]),
            long(257, &[height / 2]),
            short(258, &[8, 8, 8]),
            short(259, &[7]),
            short(262, &[6]),
            long(273, &[at]),
            short(277, &[3]),
            long(278, &[height / 2]),
            long(279, &[picture.len()]),
            long(330, &[sensor]),
        ]);
    } else {
        first.extend(sensor);
    }
    let at = directory(&mut file, first) as u32;
    file[4..8].copy_from_slice(&at.to_le_bytes());
    file
}

/// Compares the middle of every patch, in the order the photo is shown.
fn assert_patches(what: &str, pixels: &[u8], width: u32, height: u32, orientation: u16, tolerance: f64, colour: impl Fn(usize) -> [f64; 3]) {
    let (names, columns) = shown(orientation);
    let rows = names.len() / columns;
    for (i, name) in names.iter().enumerate() {
        let x = (width as usize * (2 * (i % columns) + 1)) / (2 * columns);
        let y = (height as usize * (2 * (i / columns) + 1)) / (2 * rows);
        let at = (y * width as usize + x) * 4;
        let expected = colour(NAMES.iter().position(|n| n == name).unwrap());
        for channel in 0..3 {
            let found = f64::from(pixels[at + channel]);
            assert!(
                (found - expected[channel]).abs() <= tolerance,
                "{what}: {name} is {:?} instead of {expected:.0?}",
                &pixels[at..at + 3]
            );
        }
        assert_eq!(pixels[at + 3], 255, "{what}: {name} is opaque");
    }
}

fn with_file(name: &str, content: &[u8], check: impl FnOnce(&Path)) {
    let path = std::env::temp_dir().join(format!("photo-desk-raw-{}-{name}", std::process::id()));
    std::fs::write(&path, content).unwrap();
    check(&path);
    assert_eq!(std::fs::read(&path).unwrap(), content, "a RAW file is only read");
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn a_raw_file_without_a_preview_is_developed_with_the_right_colours() {
    for kind in [Kind::Plain, Kind::Deflated, Kind::Lossy] {
        for orientation in [1u16, 3, 6, 8] {
            // An accent and a space, because the library gets the path as bytes.
            with_file(&format!("prévu {kind:?} {orientation}.dng"), &dng(kind, orientation, false), |path| {
                let what = format!("{kind:?}, orientation {orientation}");
                let size = if orientation >= 5 { [128, 192] } else { [192, 128] };
                for detail in [false, true] {
                    let photo = decode(path, None, detail).unwrap_or_else(|error| panic!("{what}: {error}"));
                    assert_eq!([photo.width, photo.height], size, "{what}");
                    assert_eq!(photo.original_size, size, "{what}");
                    assert_eq!(photo.preview, !detail, "{what}: a sharper version is still to come");
                    assert_eq!(photo.metadata["raw_rendering"], if detail { "Developed sensor data" } else { "Developed sensor preview" });
                    assert_eq!(photo.metadata["camera"], "Example Six patches");
                    let tolerance = if matches!(kind, Kind::Lossy) { 5. } else { 2. };
                    assert_patches(&what, &photo.pixels, photo.width, photo.height, orientation, tolerance, |i| LIGHT[i].map(developed));
                }
            });
        }
    }
}

#[test]
fn a_raw_file_shows_the_camera_preview_until_a_development_is_asked_for() {
    for orientation in [1u16, 3, 6, 8] {
        with_file(&format!("preview {orientation}.dng"), &dng(Kind::Plain, orientation, true), |path| {
            let what = format!("orientation {orientation}");
            let turned = orientation >= 5;
            let photo = decode(path, None, false).unwrap();
            assert_eq!([photo.width, photo.height], if turned { [64, 96] } else { [96, 64] }, "{what}");
            assert_eq!(photo.original_size, if turned { [128, 192] } else { [192, 128] }, "{what}: the size of the sensor");
            assert_eq!(photo.metadata["raw_rendering"], "Camera embedded preview (96 × 64)");
            assert_patches(&what, &photo.pixels, photo.width, photo.height, orientation, 4., |i| PREVIEW[i].map(f64::from));

            let small = decode(path, Some(48), false).unwrap();
            assert_eq!([small.width, small.height], if turned { [32, 48] } else { [48, 32] }, "{what}");
            assert!(small.preview, "{what}: the preview itself has more to give");
            assert_patches(&what, &small.pixels, small.width, small.height, orientation, 4., |i| PREVIEW[i].map(f64::from));

            let mut metadata = Metadata::new();
            let (pixels, width, height, original, _, sharper) =
                raw::decode(path, None, true, true, orientation.into(), &mut metadata).unwrap();
            assert_eq!([width, height], if turned { [128, 192] } else { [192, 128] }, "{what}");
            assert_eq!(original, [width, height], "{what}");
            assert!(!sharper, "{what}: this is all there is");
            assert_eq!(metadata["raw_rendering"], "Developed sensor data");
            assert_patches(&what, &pixels, width, height, orientation, 2., |i| LIGHT[i].map(developed));
        });
    }
}

#[test]
fn a_damaged_raw_file_is_an_error_and_not_a_crash() {
    let whole = dng(Kind::Lossy, 1, false);
    with_file("whole.dng", &whole, |path| assert!(decode(path, None, true).is_ok()));
    let table = u32::from_le_bytes(whole[4..8].try_into().unwrap()) as usize;
    let mut no_picture = whole.clone();
    no_picture[8..table / 2].fill(0);
    for (name, content) in [("empty.dng", &[][..]), ("cut.dng", &whole[..whole.len() - 40]), ("no picture.dng", &no_picture)] {
        with_file(name, content, |path| assert!(decode(path, None, true).is_err(), "{name}"));
    }
}

/// The files of these tests for trying a finished app:
/// `PHOTO_DESK_EXAMPLES=<folder> cargo test -- --ignored raw_examples`.
#[test]
#[ignore]
fn raw_examples() {
    let folder = PathBuf::from(std::env::var_os("PHOTO_DESK_EXAMPLES").expect("PHOTO_DESK_EXAMPLES names a folder"));
    std::fs::create_dir_all(&folder).unwrap();
    for (name, kind, orientation, preview) in [
        ("plain.dng", Kind::Plain, 1, false),
        ("plain-turned.dng", Kind::Plain, 6, false),
        ("deflated-turned.dng", Kind::Deflated, 8, false),
        ("lossy-turned.dng", Kind::Lossy, 6, false),
        ("with-preview-turned.dng", Kind::Plain, 6, true),
    ] {
        std::fs::write(folder.join(name), dng(kind, orientation, preview)).unwrap();
    }
}
