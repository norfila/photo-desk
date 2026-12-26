//! Pictures through macOS' own readers (ImageIO), and colour conversion.
use super::*;
use objc2::rc::autoreleasepool;
use objc2_core_foundation::{CFBoolean, CFData, CFDictionary, CFNumber, CFRetained, CFString, CFType, CFURL, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapInfo, CGColorRenderingIntent, CGColorSpace, CGColorSpaceModel, CGContext, CGDataProvider, CGImage, CGImageAlphaInfo,
    kCGColorSpaceAdobeRGB1998, kCGColorSpaceSRGB,
};
use objc2_image_io::{
    CGImageSource, kCGImagePropertyDepth, kCGImagePropertyOrientation, kCGImagePropertyPixelHeight, kCGImagePropertyPixelWidth,
    kCGImagePropertyProfileName, kCGImageSourceCreateThumbnailFromImageAlways, kCGImageSourceCreateThumbnailWithTransform, kCGImageSourceShouldCache,
    kCGImageSourceThumbnailMaxPixelSize,
};

pub(super) type Pixels = (Vec<u8>, u32, u32, [u32; 2], u32);

pub(super) fn dimensions(path: &Path) -> Result<[u32; 2], String> {
    autoreleasepool(|_| {
        // Reads no more of the file than it needs for this.
        let source = CFURL::from_file_path(path).and_then(|url| unsafe { CGImageSource::with_url(&url, None) });
        let picture = Picture::of(source)?;
        Ok(if is_heif(path) { turned(picture.size, picture.orientation) } else { picture.size })
    })
}

/// The picture as it is stored. Those that `decode` takes for upright are
/// turned here, as their containers say.
pub(super) fn decode_file(path: &Path, max_edge: Option<u32>, metadata: &mut Metadata) -> Result<Pixels, String> {
    // Read here and not by the system: when a disk is gone in the middle of a
    // photo, that shows the rest in black and reports no error.
    let bytes = std::fs::read(path).map_err(|error| crate::platform::reason(&error))?;
    decode_bytes(&bytes, max_edge, metadata, is_heif(path))
}
pub(super) fn decode_memory(bytes: &[u8], max_edge: Option<u32>, metadata: &mut Metadata) -> Result<Pixels, String> {
    decode_bytes(bytes, max_edge, metadata, false)
}
fn decode_bytes(bytes: &[u8], max_edge: Option<u32>, metadata: &mut Metadata, upright: bool) -> Result<Pixels, String> {
    autoreleasepool(|_| {
        let source = unsafe { CGImageSource::with_data(&CFData::from_bytes(bytes), None) };
        let picture = Picture::of(source)?;
        let [width, height] = picture.size;
        let requested = target(width, height, max_edge);
        let image = picture.image((requested != picture.size).then_some(requested))?;
        let mut has_profile = has_own_profile(bytes).unwrap_or(picture.has_profile);
        let pixels = if has_profile {
            in_srgb(&image)?
        } else if let Some(image) = marked_adobe_rgb(bytes, &image) {
            has_profile = true;
            in_srgb(&image)?
        } else {
            as_stored(&image).map_or_else(|| in_srgb(&image), Ok)?
        };
        if let Some(depth) = picture.depth {
            metadata.insert("bit_depth".into(), format!("{depth}-bit"));
        }
        if has_profile {
            metadata.insert("color_space".into(), "sRGB (ICC converted)".into());
            metadata.insert("color_profile".into(), "Embedded ICC profile".into());
        }
        let [width, height] = size_of(&image);
        let frames = unsafe { picture.source.count() } as u32;
        if upright {
            let (pixels, width, height) = orient(pixels, width, height, picture.orientation);
            return Ok((pixels, width, height, turned(picture.size, picture.orientation), frames));
        }
        Ok((pixels, width, height, picture.size, frames))
    })
}
fn turned([width, height]: [u32; 2], orientation: u32) -> [u32; 2] {
    if (5..=8).contains(&orientation) { [height, width] } else { [width, height] }
}

/// The first picture of a file, or the one its container calls the main one.
struct Picture {
    source: CFRetained<CGImageSource>,
    index: usize,
    size: [u32; 2],
    orientation: u32,
    depth: Option<u32>,
    has_profile: bool,
}
impl Picture {
    fn of(source: Option<CFRetained<CGImageSource>>) -> Result<Self, String> {
        let unknown = || "macOS does not know this kind of picture".to_string();
        let source = source.ok_or_else(unknown)?;
        // SAFETY: the keys are constants of the system, and the values are
        // looked at before they are used as numbers.
        unsafe {
            let index = source.primary_image_index();
            let properties = source.properties_at_index(index, None).ok_or_else(unknown)?;
            let properties = properties.cast_unchecked::<CFString, CFType>();
            let number = |key: &CFString| properties.get(key)?.downcast::<CFNumber>().ok()?.as_i64().and_then(|value| u32::try_from(value).ok());
            let size = [number(kCGImagePropertyPixelWidth), number(kCGImagePropertyPixelHeight)];
            let [Some(width @ 1..), Some(height @ 1..)] = size else {
                return Err(unknown());
            };
            Ok(Self {
                index,
                size: [width, height],
                orientation: number(kCGImagePropertyOrientation).unwrap_or(1),
                depth: number(kCGImagePropertyDepth),
                has_profile: properties.get(kCGImagePropertyProfileName).is_some(),
                source,
            })
        }
    }
    /// The picture, in the size asked for or in its own.
    fn image(&self, reduced: Option<[u32; 2]>) -> Result<CFRetained<CGImage>, String> {
        let (yes, no) = (CFBoolean::new(true), CFBoolean::new(false));
        let edge = reduced.map(|[width, height]| CFNumber::new_i64(width.max(height).into()));
        // SAFETY: the options are the ones these functions name, each with a
        // value of its kind.
        let image = unsafe {
            match &edge {
                None => {
                    // Decoded as it is drawn, not into memory of its own.
                    let options = CFDictionary::<CFString, CFType>::from_slices(&[kCGImageSourceShouldCache], &[no.as_ref()]);
                    self.source.image_at_index(self.index, Some(options.as_opaque()))
                }
                Some(edge) => {
                    // Never the small picture a camera or an editor left in
                    // the file: it may show an older version.
                    let options = CFDictionary::<CFString, CFType>::from_slices(
                        &[kCGImageSourceCreateThumbnailFromImageAlways, kCGImageSourceCreateThumbnailWithTransform, kCGImageSourceThumbnailMaxPixelSize],
                        &[yes.as_ref(), no.as_ref(), edge.as_ref()],
                    );
                    self.source.thumbnail_at_index(self.index, Some(options.as_opaque()))
                }
            }
        };
        image.ok_or_else(|| "macOS could not decode this picture".into())
    }
}
fn size_of(image: &CGImage) -> [u32; 2] {
    [CGImage::width(Some(image)) as u32, CGImage::height(Some(image)) as u32]
}

/// How a pixel lies in memory: its bytes, and what stands for transparency.
struct Kind<'a> {
    bytes: usize,
    space: Option<&'a CGColorSpace>,
    alpha: CGImageAlphaInfo,
}
/// Draws the picture into memory of this kind. macOS converts the colours if
/// the picture has other ones.
fn drawn(image: &CGImage, kind: Kind) -> Result<Vec<u8>, String> {
    let [width, height] = size_of(image).map(|length| length as usize);
    let row = width * kind.bytes;
    let mut pixels = vec![0; row * height];
    // SAFETY: the memory has the size that follows from the numbers, and
    // outlives the context.
    let context = unsafe { CGBitmapContextCreate(pixels.as_mut_ptr().cast(), width, height, 8, row, kind.space, kind.alpha.0) };
    let context = context.ok_or("macOS could not make room for this picture")?;
    let whole = CGRect::new(CGPoint::ZERO, CGSize::new(width as f64, height as f64));
    CGContext::draw_image(Some(&context), whole, Some(image));
    drop(context);
    Ok(pixels)
}
fn has_alpha(image: &CGImage) -> bool {
    use CGImageAlphaInfo as Alpha;
    !matches!(CGImage::alpha_info(Some(image)), Alpha::None | Alpha::NoneSkipFirst | Alpha::NoneSkipLast)
}
fn srgb() -> Result<CFRetained<CGColorSpace>, String> {
    CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB })).ok_or_else(|| "macOS has no sRGB colours".into())
}
fn in_srgb(image: &CGImage) -> Result<Vec<u8>, String> {
    let alpha = if has_alpha(image) { CGImageAlphaInfo::PremultipliedLast } else { CGImageAlphaInfo::NoneSkipLast };
    let srgb = srgb()?;
    let mut pixels = drawn(image, Kind { bytes: 4, space: Some(&srgb), alpha })?;
    for pixel in pixels.chunks_exact_mut(4) {
        if alpha == CGImageAlphaInfo::NoneSkipLast {
            pixel[3] = 255;
        } else {
            let alpha = pixel[3];
            pixel[..3].iter_mut().for_each(|value| *value = in_full(*value, alpha));
        }
    }
    Ok(pixels)
}
/// A value without the transparency that macOS has multiplied into it.
fn in_full(value: u8, alpha: u8) -> u8 {
    match u32::from(alpha) {
        0 => 0,
        alpha => ((u32::from(value) * 255 + alpha / 2) / alpha).min(255) as u8,
    }
}
/// Whether there is a colour profile in a JPEG or a GIF: of one without,
/// macOS says that it has the profile of sRGB. `None` for other files.
fn has_own_profile(bytes: &[u8]) -> Option<bool> {
    if bytes.starts_with(b"GIF8") {
        return Some(false);
    }
    let mut rest = bytes.strip_prefix(&[0xFF, 0xD8])?;
    while let [0xFF, marker, more @ ..] = rest {
        rest = match marker {
            // The picture itself begins, or the file ends.
            0xD9 | 0xDA => break,
            // A fill byte, and markers without contents.
            0xFF => &rest[1..],
            0x01 | 0xD0..=0xD7 => more,
            _ => {
                let length = usize::from(u16::from_be_bytes(more.get(..2)?.try_into().ok()?));
                if *marker == 0xE2 && more.get(2..length)?.starts_with(b"ICC_PROFILE\0") {
                    return Some(true);
                }
                more.get(length..)?
            }
        };
    }
    Some(false)
}
/// A photo as one in Adobe RGB if its camera only noted that in the EXIF
/// data, which macOS does not look at.
fn marked_adobe_rgb(bytes: &[u8], image: &CGImage) -> Option<CFRetained<CGImage>> {
    let exif = exif::Reader::new().read_from_container(&mut std::io::Cursor::new(bytes)).ok()?;
    let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceAdobeRGB1998 }))?;
    if is_marked_adobe_rgb(&exif) { CGImage::new_copy_with_color_space(Some(image), Some(&space)) } else { None }
}
/// The values of a picture that does not say what its colours are. They count
/// as sRGB, as everywhere in the app, while macOS has other ideas about grey.
/// `None` for one that has neither grey nor red, green and blue.
fn as_stored(image: &CGImage) -> Option<Vec<u8>> {
    let space = CGImage::color_space(Some(image))?;
    match CGColorSpace::model(Some(&space)) {
        CGColorSpaceModel::RGB => {
            let srgb = srgb().ok()?;
            in_srgb(&*CGImage::new_copy_with_color_space(Some(image), Some(&srgb))?).ok()
        }
        CGColorSpaceModel::Monochrome => {
            let tones = drawn(image, Kind { bytes: 1, space: Some(&space), alpha: CGImageAlphaInfo::None }).ok()?;
            let alpha = if has_alpha(image) { Some(drawn(image, Kind { bytes: 1, space: None, alpha: CGImageAlphaInfo::Only }).ok()?) } else { None };
            let alpha = |index: usize| alpha.as_ref().map_or(255, |alpha| alpha[index]);
            Some(tones.iter().enumerate().flat_map(|(index, tone)| {
                let (alpha, tone) = (alpha(index), in_full(*tone, alpha(index)));
                [tone, tone, tone, alpha]
            }).collect())
        }
        _ => None,
    }
}

pub(super) fn convert_icc(pixels: &[u8], width: u32, height: u32, profile: &[u8]) -> Result<Vec<u8>, String> {
    autoreleasepool(|_| {
        // SAFETY: data, as the function expects.
        let space = unsafe { CGColorSpace::with_icc_data(Some(&CFData::from_bytes(profile))) }.ok_or("macOS cannot use this colour profile")?;
        if CGColorSpace::model(Some(&space)) != CGColorSpaceModel::RGB {
            return Err("The colour profile is not one for red, green and blue".into());
        }
        let (width, height) = (width as usize, height as usize);
        if pixels.len() != width * height * 4 {
            return Err("Invalid pixel buffer".into());
        }
        let provider = CGDataProvider::with_cf_data(Some(&CFData::from_bytes(pixels)));
        // SAFETY: the provider has the bytes that follow from the numbers.
        let image = unsafe {
            CGImage::new(
                width,
                height,
                8,
                32,
                width * 4,
                Some(&space),
                CGBitmapInfo(CGImageAlphaInfo::Last.0),
                provider.as_deref(),
                std::ptr::null(),
                false,
                CGColorRenderingIntent::RenderingIntentDefault,
            )
        };
        in_srgb(&*image.ok_or("macOS could not take over these pixels")?)
    })
}
