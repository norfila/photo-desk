//! A photo's position: what it is, how it is typed, pasted and shown, and the
//! forms EXIF and XMP keep it in. No files, no interface.
//!
//! Degrees are kept as whole steps of a ten-millionth (about a centimetre on
//! the ground) and the altitude in centimetres, so two positions are either
//! the same or not, and a value read from a photo and written back is the
//! value that was read.

/// Steps per degree.
const STEPS: i64 = 10_000_000;
/// EXIF seconds are written as ten-thousandths (3 mm on the ground).
const SECOND_PARTS: i64 = 10_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Position {
    latitude: i32,
    longitude: i32,
    /// Centimetres above sea level (negative: below).
    altitude: Option<i32>,
}

/// What an edit does to a photo's position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// Latitude and longitude are replaced; the altitude becomes the
    /// position's (none: the photo's altitude is taken away, since it
    /// belonged to the old place).
    Set(Position),
    Remove,
}

/// An EXIF fraction.
pub type Fraction = (u32, u32);

impl Position {
    /// `None` for anything that is not a place on Earth.
    pub fn new(latitude: f64, longitude: f64) -> Option<Self> {
        let fits = latitude.is_finite() && longitude.is_finite() && latitude.abs() <= 90. && longitude.abs() <= 180.;
        fits.then(|| Self {
            latitude: (latitude * STEPS as f64).round() as i32,
            longitude: (longitude * STEPS as f64).round() as i32,
            altitude: None,
        })
    }
    /// With the altitude in metres; one that makes no sense is left out.
    pub fn with_altitude(mut self, metres: Option<f64>) -> Self {
        self.altitude = metres.filter(|m| m.is_finite() && m.abs() <= 100_000.).map(|m| (m * 100.).round() as i32);
        self
    }
    pub fn latitude(&self) -> f64 {
        f64::from(self.latitude) / STEPS as f64
    }
    pub fn longitude(&self) -> f64 {
        f64::from(self.longitude) / STEPS as f64
    }
    /// Metres above sea level.
    pub fn altitude(&self) -> Option<f64> {
        self.altitude.map(|cm| f64::from(cm) / 100.)
    }

    /// `52.5165, 13.3777`: what Copy puts on the clipboard, and what map
    /// websites take in their search box.
    pub fn text(&self) -> String {
        format!("{}, {}", plain(self.latitude(), 6), plain(self.longitude(), 6))
    }

    /// The photo's Location fields as the information panel, the filter and
    /// the map read them.
    pub fn summary(&self) -> Vec<(&'static str, String)> {
        let mut fields = vec![
            ("latitude", degrees_text(self.latitude().abs(), if self.latitude < 0 { "S" } else { "N" })),
            ("longitude", degrees_text(self.longitude().abs(), if self.longitude < 0 { "W" } else { "E" })),
        ];
        if let Some(metres) = self.altitude() {
            fields.push(("altitude", altitude_text(metres)));
        }
        fields
    }

    // ---- EXIF: a hemisphere letter and degrees, minutes, seconds as fractions

    pub fn exif_latitude(&self) -> (u8, [Fraction; 3]) {
        (if self.latitude < 0 { b'S' } else { b'N' }, sexagesimal(self.latitude))
    }
    pub fn exif_longitude(&self) -> (u8, [Fraction; 3]) {
        (if self.longitude < 0 { b'W' } else { b'E' }, sexagesimal(self.longitude))
    }
    /// 0 for above sea level, 1 for below, and the metres.
    pub fn exif_altitude(&self) -> Option<(u8, Fraction)> {
        self.altitude.map(|cm| (u8::from(cm < 0), (cm.unsigned_abs(), 100)))
    }
    /// From the EXIF values; `None` when they hold no usable position (the
    /// empty block some cameras write has zero denominators).
    pub fn from_exif(
        latitude: (u8, [Fraction; 3]),
        longitude: (u8, [Fraction; 3]),
        altitude: Option<(u8, Fraction)>,
    ) -> Option<Self> {
        let degrees = |(letter, parts): (u8, [Fraction; 3]), negative: u8| -> Option<f64> {
            if parts.iter().any(|(_, denominator)| *denominator == 0) {
                return None;
            }
            let value: f64 =
                parts.iter().zip([1., 60., 3600.]).map(|((n, d), scale)| f64::from(*n) / f64::from(*d) / scale).sum();
            Some(if letter.to_ascii_uppercase() == negative { -value } else { value })
        };
        let position = Self::new(degrees(latitude, b'S')?, degrees(longitude, b'W')?)?;
        let metres = altitude
            .filter(|(_, (_, denominator))| *denominator != 0)
            .map(|(below, (n, d))| f64::from(n) / f64::from(d) * if below == 1 { -1. } else { 1. });
        Some(position.with_altitude(metres))
    }

    // ---- XMP: `52,30.990000N`, and the altitude as a fraction

    pub fn xmp_latitude(&self) -> String {
        xmp_degrees(self.latitude, 'N', 'S')
    }
    pub fn xmp_longitude(&self) -> String {
        xmp_degrees(self.longitude, 'E', 'W')
    }
    /// The fraction and the reference ("0" above sea level, "1" below).
    pub fn xmp_altitude(&self) -> Option<(String, &'static str)> {
        self.altitude.map(|cm| (format!("{}/100", cm.unsigned_abs()), if cm < 0 { "1" } else { "0" }))
    }
    pub fn from_xmp(latitude: &str, longitude: &str, altitude: Option<&str>, below: Option<&str>) -> Option<Self> {
        let position = Self::new(xmp_coordinate(latitude, 'S')?, xmp_coordinate(longitude, 'W')?)?;
        let metres = altitude.and_then(|text| {
            let value = match text.split_once('/') {
                Some((n, d)) => {
                    let d: f64 = d.trim().parse().ok()?;
                    (d != 0.).then_some(n.trim().parse::<f64>().ok()? / d)?
                }
                None => text.trim().parse().ok()?,
            };
            Some(if below.map(str::trim) == Some("1") { -value } else { value })
        });
        Some(position.with_altitude(metres))
    }
}

/// `48.858370° N`.
pub fn degrees_text(value: f64, hemisphere: &str) -> String {
    format!("{value:.6}° {hemisphere}")
}
/// `35.0 m`.
pub fn altitude_text(metres: f64) -> String {
    format!("{metres:.1} m")
}

/// A number with at most `decimals` decimals and no trailing zeros.
fn plain(value: f64, decimals: usize) -> String {
    let text = format!("{value:.decimals$}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0".into() } else { text.to_owned() }
}

/// Degrees, minutes and seconds of `steps` (its size, without the sign).
fn sexagesimal(steps: i32) -> [Fraction; 3] {
    let steps = i64::from(steps.unsigned_abs());
    let mut degrees = steps / STEPS;
    let rest = (steps % STEPS) * 60;
    let mut minutes = rest / STEPS;
    let rest = (rest % STEPS) * 60;
    // Seconds in ten-thousandths, rounded to the nearest.
    let mut seconds = (rest * SECOND_PARTS + STEPS / 2) / STEPS;
    if seconds == 60 * SECOND_PARTS {
        seconds = 0;
        minutes += 1;
    }
    if minutes == 60 {
        minutes = 0;
        degrees += 1;
    }
    [(degrees as u32, 1), (minutes as u32, 1), (seconds as u32, SECOND_PARTS as u32)]
}

fn xmp_degrees(steps: i32, positive: char, negative: char) -> String {
    let size = i64::from(steps.unsigned_abs());
    let mut degrees = size / STEPS;
    // Minutes in millionths.
    let mut minutes = ((size % STEPS) * 60 * 1_000_000 + STEPS / 2) / STEPS;
    if minutes == 60_000_000 {
        minutes = 0;
        degrees += 1;
    }
    let letter = if steps < 0 { negative } else { positive };
    format!("{degrees},{}.{:06}{letter}", minutes / 1_000_000, minutes % 1_000_000)
}

/// `52,30.99N` or `52,30,59.4N` in signed degrees.
fn xmp_coordinate(text: &str, negative: char) -> Option<f64> {
    let text = text.trim();
    let letter = text.chars().next_back()?.to_ascii_uppercase();
    let positive = if negative == 'S' { 'N' } else { 'E' };
    if letter != negative && letter != positive {
        return None;
    }
    let mut value = 0.;
    let mut parts = 0;
    for (part, scale) in text[..text.len() - 1].split(',').zip([1., 60., 3600.]) {
        let part: f64 = part.trim().parse().ok()?;
        if part < 0. {
            return None;
        }
        value += part / scale;
        parts += 1;
    }
    (parts >= 2).then_some(if letter == negative { -value } else { value })
}

// ---------------------------------------------------------------------------
// Typed and pasted coordinates

/// A latitude and a longitude from text as people copy it: `52.5165, 13.3777`,
/// `52.5165° N 13.3777° E`, `52°30'59.4"N 13°22'39.7"E`, `geo:52.5165,13.3777`,
/// a map link with `@52.5165,13.3777`, or decimal commas (`52,5165 13,3777`).
pub fn parse(text: &str) -> Option<Position> {
    let mut text = text.trim();
    if let Some(rest) = text.strip_prefix("geo:") {
        text = rest.split([';', '?']).next()?;
    } else if text.contains("://") {
        // A map link: the position follows an @.
        let rest = &text[text.find('@')? + 1..];
        let mut parts = rest.split([',', '/', '?']);
        let pair = format!("{}, {}", parts.next()?, parts.next()?);
        return parse(&pair);
    }
    let text = decimal_points(text);
    let tokens = tokens(&text)?;
    let (first, second) = halves(&tokens)?;
    let (a, a_axis) = coordinate(first)?;
    let (b, b_axis) = coordinate(second)?;
    let (latitude, longitude) = match (a_axis, b_axis) {
        (Some(Axis::Longitude), None | Some(Axis::Latitude)) | (None, Some(Axis::Latitude)) => (b, a),
        (Some(Axis::Latitude), Some(Axis::Latitude)) | (Some(Axis::Longitude), Some(Axis::Longitude)) => return None,
        _ => (a, b),
    };
    Position::new(latitude, longitude)
}

/// One typed coordinate in signed degrees: `52.5165`, `52.5165 N`,
/// `52° 30' 59.4" N`, `-13,3777`. `latitude` says which letters and range apply.
pub fn parse_one(text: &str, latitude: bool) -> Option<f64> {
    let text = text.trim().replace(',', ".");
    let (value, axis) = coordinate(&tokens(&text)?)?;
    let wanted = if latitude { Axis::Latitude } else { Axis::Longitude };
    let limit = if latitude { 90. } else { 180. };
    (axis.is_none_or(|axis| axis == wanted) && value.abs() <= limit).then_some(value)
}

/// A typed altitude in metres: `35`, `35.5 m`, `-12,3`.
pub fn parse_altitude(text: &str) -> Option<f64> {
    let text = text.trim().trim_end_matches(['m', 'M']).trim().replace(',', ".");
    text.parse::<f64>().ok().filter(|m| m.is_finite() && m.abs() <= 100_000.)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Token {
    Number(f64),
    /// A minus sign in front of the next number.
    Minus,
    Letter(char),
    /// A comma or semicolon between the two coordinates.
    Break,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Axis {
    Latitude,
    Longitude,
}

/// `52,5165 13,3777` and `52,5165; 13,3777` use commas as decimal points:
/// no point anywhere, and every comma stands between two digits of a piece
/// that has only that one comma.
fn decimal_points(text: &str) -> String {
    if text.contains('.') || !text.contains(',') {
        return text.to_owned();
    }
    let pieces: Vec<&str> = text.split(|c: char| c.is_whitespace() || c == ';').filter(|p| !p.is_empty()).collect();
    let numbers = pieces.iter().filter(|p| p.chars().any(|c| c.is_ascii_digit())).count();
    let decimal = |piece: &&str| {
        piece.matches(',').count() == 1
            && piece.split(',').all(|side| side.chars().any(|c| c.is_ascii_digit()))
            && !piece.ends_with(',')
    };
    if numbers >= 2 && pieces.iter().filter(|p| p.contains(',')).all(decimal) {
        text.replace(',', ".")
    } else {
        text.to_owned()
    }
}

/// Numbers, hemisphere letters and breaks; `None` for anything else in the text.
fn tokens(text: &str) -> Option<Vec<Token>> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if c.is_ascii_digit() || (c == '.' && rest[1..].starts_with(|n: char| n.is_ascii_digit())) {
            let end = rest.find(|n: char| !(n.is_ascii_digit() || n == '.')).unwrap_or(rest.len());
            found.push(Token::Number(rest[..end].parse().ok()?));
            rest = &rest[end..];
            continue;
        }
        match c {
            '-' | '−' => found.push(Token::Minus),
            '+' => {}
            ',' | ';' => found.push(Token::Break),
            // Degree, minute and second marks only separate.
            '°' | 'º' | '\'' | '’' | '′' | '"' | '”' | '″' | ':' => {}
            c if c.is_whitespace() => {}
            c if c.is_alphabetic() => {
                // German writes O (Ost) for east.
                let letter = match c.to_ascii_uppercase() {
                    'O' => 'E',
                    other => other,
                };
                let alone = !rest[c.len_utf8()..].starts_with(char::is_alphabetic)
                    && !matches!(found.last(), Some(Token::Letter(_)) if text[..text.len() - rest.len()].ends_with(char::is_alphabetic));
                if !alone || !matches!(letter, 'N' | 'S' | 'E' | 'W') {
                    return None;
                }
                found.push(Token::Letter(letter));
            }
            _ => return None,
        }
        rest = &rest[c.len_utf8()..];
    }
    Some(found)
}

/// The tokens of the first and of the second coordinate.
fn halves(tokens: &[Token]) -> Option<(&[Token], &[Token])> {
    let numbers = tokens.iter().filter(|t| matches!(t, Token::Number(_))).count();
    if numbers < 2 || numbers % 2 != 0 || numbers > 6 {
        return None;
    }
    // After half of the numbers, and after the letter that follows them.
    let mut seen = 0;
    let mut split = 0;
    for (index, token) in tokens.iter().enumerate() {
        if matches!(token, Token::Number(_)) {
            seen += 1;
            if seen == numbers / 2 {
                split = index + 1;
                break;
            }
        }
    }
    // `52.5165 N, 13.3777 E`: the letter belongs to the number before it,
    // unless the text starts with a letter (`N 52.5165 E 13.3777`).
    let leading = matches!(tokens.first(), Some(Token::Letter(_)));
    if !leading && matches!(tokens.get(split), Some(Token::Letter(_))) {
        split += 1;
    }
    Some((&tokens[..split], &tokens[split..]))
}

/// Signed degrees of one coordinate and, if a letter says so, its axis.
fn coordinate(tokens: &[Token]) -> Option<(f64, Option<Axis>)> {
    let mut parts = Vec::new();
    let mut negative = false;
    let mut letter = None;
    for token in tokens {
        match token {
            Token::Number(value) => parts.push(*value),
            Token::Minus if parts.is_empty() && !negative => negative = true,
            Token::Minus => return None,
            Token::Letter(c) if letter.is_none() => letter = Some(*c),
            Token::Letter(_) => return None,
            Token::Break => {}
        }
    }
    if parts.is_empty() || parts.len() > 3 || parts[1..].iter().any(|p| *p >= 60.) {
        return None;
    }
    // Minutes and seconds follow whole numbers only.
    if parts.len() > 1 && parts[..parts.len() - 1].iter().any(|p| p.fract() != 0.) {
        return None;
    }
    let mut value: f64 = parts.iter().zip([1., 60., 3600.]).map(|(part, scale)| part / scale).sum();
    let axis = letter.map(|c| if matches!(c, 'N' | 'S') { Axis::Latitude } else { Axis::Longitude });
    if negative || matches!(letter, Some('S' | 'W')) {
        // `-52 S` says it twice; that is not a place anyone means.
        if negative && letter.is_some() {
            return None;
        }
        value = -value;
    }
    Some((value, axis))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(latitude: f64, longitude: f64) -> Position {
        Position::new(latitude, longitude).unwrap()
    }

    #[test]
    fn pasted_coordinates_are_understood_in_the_forms_people_copy() {
        let berlin = at(52.5165, 13.3777);
        for text in [
            "52.5165, 13.3777",
            "52.5165 13.3777",
            " 52.51650,13.37770 ",
            "52.5165; 13.3777",
            "52,5165 13,3777",
            "52,5165; 13,3777",
            "52.5165° N, 13.3777° E",
            "52.5165°N 13.3777°E",
            "N 52.5165 E 13.3777",
            "N52.5165, E13.3777",
            "13.3777 E, 52.5165 N",
            "52.5165 N 13.3777 O",
            "geo:52.5165,13.3777",
            "geo:52.5165,13.3777;u=35",
            "geo:52.5165,13.3777?z=14",
            "https://www.google.com/maps/@52.5165,13.3777,15z",
            "https://www.openstreetmap.org/#map=15/x@52.5165,13.3777",
            "+52.5165, +13.3777",
        ] {
            assert_eq!(parse(text), Some(berlin), "{text}");
        }
        // Degrees, minutes and seconds; degrees and decimal minutes.
        assert_eq!(parse("52°30'59.4\"N 13°22'39.7\"E"), Some(at(52.5165, 13.3776944444)));
        assert_eq!(parse("52° 30′ 59.4″ N, 13° 22′ 39.7″ E"), Some(at(52.5165, 13.3776944444)));
        assert_eq!(parse("52° 30.99' N 13° 22.662' E"), Some(at(52.5165, 13.3777)));
        // South and west, by sign and by letter.
        assert_eq!(parse("-33.8568, 151.2153"), Some(at(-33.8568, 151.2153)));
        assert_eq!(parse("33.8568 S 151.2153 E"), Some(at(-33.8568, 151.2153)));
        assert_eq!(parse("40.6892, −74.0445"), Some(at(40.6892, -74.0445)));
        assert_eq!(parse("40.6892 N, 74.0445 W"), Some(at(40.6892, -74.0445)));
    }

    #[test]
    fn text_that_is_no_position_is_not_taken_for_one() {
        for text in [
            "",
            "Osnabrück",
            "52.5165",
            "52.5165, 13.3777, 12",
            "91, 8",
            "52, 181",
            "52.5165 N 13.3777 N",
            "-52.5165 S, 13.3777",
            "52°61'00\"N 8°00'00\"E",
            "52.5°10'N 8°E",
            "IMG_0052.jpg, 8",
            "52.5165, abc",
            "1.234.567, 8",
            "https://example.com/photo/52.5165,13.3777",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
    }

    #[test]
    fn single_fields_take_a_number_a_letter_or_degrees_minutes_seconds() {
        assert_eq!(parse_one("52.5165", true), Some(52.5165));
        assert_eq!(parse_one("52,5165", true), Some(52.5165));
        assert_eq!(parse_one("52.5165° N", true), Some(52.5165));
        assert_eq!(parse_one("33.8568 S", true), Some(-33.8568));
        assert_eq!(parse_one("-74.0445", false), Some(-74.0445));
        assert_eq!(parse_one("74.0445 W", false), Some(-74.0445));
        assert!((parse_one("13° 22' 39.7\" E", false).unwrap() - 13.3776944444).abs() < 1e-9);
        // The wrong letter for the field, out of range, or not a number.
        assert_eq!(parse_one("52.5165 E", true), None);
        assert_eq!(parse_one("13.3777 N", false), None);
        assert_eq!(parse_one("91", true), None);
        assert_eq!(parse_one("181", false), None);
        assert_eq!(parse_one("", true), None);
        assert_eq!(parse_one("north", true), None);
        assert_eq!(parse_altitude("35"), Some(35.));
        assert_eq!(parse_altitude("35,5 m"), Some(35.5));
        assert_eq!(parse_altitude("-12.3"), Some(-12.3));
        assert_eq!(parse_altitude("high"), None);
    }

    #[test]
    fn the_clipboard_text_is_short_and_comes_back_as_the_same_place() {
        assert_eq!(at(52.5165, 13.3777).text(), "52.5165, 13.3777");
        assert_eq!(at(-33.8568, 151.2153).text(), "-33.8568, 151.2153");
        assert_eq!(at(0., 0.).text(), "0, 0");
        assert_eq!(at(48.85837, 2.294481).text(), "48.85837, 2.294481");
        for place in [at(52.5165, 13.3777), at(-33.8568, 151.2153), at(0., -0.000001), at(90., 180.), at(-90., -180.)] {
            assert_eq!(parse(&place.text()), Some(place));
        }
    }

    #[test]
    fn the_summary_is_what_the_map_and_the_filter_read() {
        let place = at(-33.8568, 151.2153).with_altitude(Some(35.));
        assert_eq!(
            place.summary(),
            vec![
                ("latitude", "33.856800° S".to_owned()),
                ("longitude", "151.215300° E".to_owned()),
                ("altitude", "35.0 m".to_owned()),
            ]
        );
        assert_eq!(at(52.5165, 13.3777).summary().len(), 2);
    }

    #[test]
    fn exif_values_hold_the_position_to_the_centimetre_and_read_back_the_same() {
        let place = at(52.5165, 13.3777).with_altitude(Some(63.25));
        assert_eq!(place.exif_latitude(), (b'N', [(52, 1), (30, 1), (594_000, 10_000)]));
        assert_eq!(place.exif_longitude(), (b'E', [(13, 1), (22, 1), (397_200, 10_000)]));
        assert_eq!(place.exif_altitude(), Some((0, (6325, 100))));
        let south_west = at(-33.8568, -151.2153).with_altitude(Some(-12.5));
        assert_eq!(south_west.exif_latitude().0, b'S');
        assert_eq!(south_west.exif_longitude().0, b'W');
        assert_eq!(south_west.exif_altitude(), Some((1, (1250, 100))));
        // Every position comes back as itself, also where rounding carries
        // seconds into minutes and minutes into degrees.
        let mut places = vec![place, south_west, at(0., 0.), at(90., 180.), at(-90., -180.)];
        places.extend([at(51.9999999, 7.9999999), at(52.0166666, 8.0333333), at(-0.0000001, 0.0000001)]);
        for i in 0..2_000 {
            let f = f64::from(i);
            places.push(at(-90. + f * 0.0900001, -180. + f * 0.1800003));
        }
        for place in places {
            let back = Position::from_exif(place.exif_latitude(), place.exif_longitude(), place.exif_altitude());
            assert_eq!(back, Some(place), "{place:?}");
            let (letter, parts) = place.exif_latitude();
            assert!(letter == b'N' || letter == b'S');
            assert!(parts[1].0 < 60 && parts[2].0 < 600_000, "{parts:?}");
        }
        // A camera's empty block (0/0) is no position; a missing letter means north and east.
        assert_eq!(Position::from_exif((0, [(0, 0); 3]), (0, [(0, 0); 3]), None), None);
        let plain = [(52, 1), (30, 1), (594, 10)];
        assert_eq!(Position::from_exif((0, plain), (0, plain), None).map(|p| p.latitude()), Some(52.5165));
        // An altitude with a zero denominator is left out, not the position.
        assert_eq!(Position::from_exif((b'N', plain), (b'E', plain), Some((0, (5, 0)))).and_then(|p| p.altitude()), None);
    }

    #[test]
    fn xmp_values_read_back_the_same_and_other_writers_forms_are_read() {
        let place = at(52.5165, 13.3777).with_altitude(Some(63.25));
        assert_eq!(place.xmp_latitude(), "52,30.990000N");
        assert_eq!(place.xmp_longitude(), "13,22.662000E");
        assert_eq!(place.xmp_altitude(), Some(("6325/100".to_owned(), "0")));
        let mut places = vec![place, at(-33.8568, -151.2153).with_altitude(Some(-12.5)), at(51.9999999, 7.9999999)];
        for i in 0..2_000 {
            let f = f64::from(i);
            places.push(at(-90. + f * 0.0900001, -180. + f * 0.1800003));
        }
        for place in places {
            let (altitude, below) = place.xmp_altitude().unzip();
            let back = Position::from_xmp(&place.xmp_latitude(), &place.xmp_longitude(), altitude.as_deref(), below);
            assert_eq!(back, Some(place), "{place:?}");
        }
        // Degrees, minutes, seconds; a plain number as altitude.
        let read = Position::from_xmp("52,30,59.4N", "13,22,39.72E", Some("63.25"), None).unwrap();
        assert_eq!(read, place);
        assert_eq!(Position::from_xmp("52,30.99S", "13,22.662W", Some("25/2"), Some("1")), Some(at(-52.5165, -13.3777).with_altitude(Some(-12.5))));
        for (latitude, longitude) in [("", "13,22.662E"), ("52.5165", "13.3777"), ("52,30.99", "13,22.662E"), ("95,0.0N", "13,22.662E")] {
            assert_eq!(Position::from_xmp(latitude, longitude, None, None), None, "{latitude} {longitude}");
        }
    }
}
