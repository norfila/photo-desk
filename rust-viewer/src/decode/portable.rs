//! Pictures through readers written in Rust, with their colour profiles: for
//! a system that has no reader of its own.
use super::*;
use moxcms::{ColorProfile, DataColorSpace, Layout, TransformOptions};
#[cfg(not(target_os = "macos"))]
use std::io::Cursor;
use std::io::Seek;

pub(super) type Pixels = (Vec<u8>, u32, u32, [u32; 2], u32);

/// The size of a kind of picture that the `image` crate does not know.
#[cfg(not(target_os = "macos"))]
pub(super) fn dimensions(path: &Path) -> Result<[u32; 2], String> {
    if is_heif(path) { heif::dimensions(path) } else { Err("The size of this picture is not known".into()) }
}

pub(super) fn decode_file(path: &Path, max_edge: Option<u32>, metadata: &mut Metadata) -> Result<Pixels, String> {
    #[cfg(not(target_os = "macos"))]
    if is_heif(path) {
        let (pixels, width, height, original) = heif::decode(path, max_edge, metadata)?;
        return Ok((pixels, width, height, original, 1));
    }
    picture(ImageReader::open(path).map_err(|error| crate::platform::reason(&error))?, max_edge, metadata)
}
#[cfg(not(target_os = "macos"))]
pub(super) fn decode_memory(bytes: &[u8], max_edge: Option<u32>, metadata: &mut Metadata) -> Result<Pixels, String> {
    picture(ImageReader::new(Cursor::new(bytes)), max_edge, metadata)
}

fn picture<R: BufRead + Seek>(reader: ImageReader<R>, max_edge: Option<u32>, metadata: &mut Metadata) -> Result<Pixels, String> {
    let text = |error: image::ImageError| error.to_string();
    let mut reader = reader.with_guessed_format().map_err(|error| crate::platform::reason(&error))?;
    // Enough for 16 bits in 300 megapixels, and an end to what a damaged file
    // may ask for.
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(2_500_000_000);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(text)?;
    let profile = decoder.icc_profile().ok().flatten();
    let says_adobe_rgb = profile.is_none() && decoder.exif_metadata().ok().flatten().is_some_and(|exif| exif::Reader::new().read_raw(exif).is_ok_and(|exif| is_marked_adobe_rgb(&exif)));
    let colours = decoder.original_color_type();
    let depth = colours.bits_per_pixel() / u16::from(colours.channel_count().max(1));
    let image = DynamicImage::from_decoder(decoder).map_err(text)?;
    metadata.insert("bit_depth".into(), format!("{depth}-bit"));
    let original = [image.width(), image.height()];
    let image = reduced(image, max_edge);
    let (width, height) = (image.width(), image.height());
    let profile = if says_adobe_rgb { Some(Ok(ColorProfile::new_adobe_rgb())) } else { profile.map(|profile| ColorProfile::new_from_slice(&profile)) };
    let pixels = match profile {
        None => image.into_rgba8().into_raw(),
        Some(profile) => match profile.map_err(|error| error.to_string()).and_then(|profile| in_srgb(&image, &profile)) {
            Ok(pixels) => {
                metadata.insert("color_space".into(), "sRGB (ICC converted)".into());
                metadata.insert("color_profile".into(), "Embedded ICC profile".into());
                pixels
            }
            Err(_) => {
                metadata.insert("color_profile".into(), "Embedded profile could not be applied".into());
                image.into_rgba8().into_raw()
            }
        },
    };
    Ok((pixels, width, height, original, 1))
}

/// The colours of a profile as sRGB, with the exactness of the picture.
fn in_srgb(image: &DynamicImage, profile: &ColorProfile) -> Result<Vec<u8>, String> {
    let (srgb, options) = (ColorProfile::new_srgb(), TransformOptions::default());
    let text = |error: moxcms::CmsError| error.to_string();
    let grey = profile.color_space == DataColorSpace::Gray;
    let from = if grey { Layout::GrayAlpha } else { Layout::Rgba };
    let length = image.width() as usize * image.height() as usize * 4;
    let colours = image.color();
    if colours.bytes_per_pixel() > colours.channel_count() {
        let pixels = if grey { image.to_luma_alpha16().into_raw() } else { image.to_rgba16().into_raw() };
        let mut converted = vec![0_u16; length];
        profile.create_transform_16bit(from, &srgb, Layout::Rgba, options).and_then(|transform| transform.transform(&pixels, &mut converted)).map_err(text)?;
        return Ok(converted.into_iter().map(|value| ((u32::from(value) + 128) / 257) as u8).collect());
    }
    let pixels = if grey { image.to_luma_alpha8().into_raw() } else { image.to_rgba8().into_raw() };
    let mut converted = vec![0_u8; length];
    profile.create_transform_8bit(from, &srgb, Layout::Rgba, options).and_then(|transform| transform.transform(&pixels, &mut converted)).map_err(text)?;
    Ok(converted)
}
#[cfg(not(target_os = "macos"))]
pub(super) fn convert_icc(pixels: &[u8], width: u32, height: u32, profile: &[u8]) -> Result<Vec<u8>, String> {
    let profile = ColorProfile::new_from_slice(profile).map_err(|error| error.to_string())?;
    let image = RgbaImage::from_raw(width, height, pixels.to_vec()).ok_or("Invalid pixel buffer")?;
    in_srgb(&image.into(), &profile)
}

/// `resize`, but quicker for a small version of a large photo: blocks of
/// pixels become one first, as many as leave twice of what is needed.
fn reduced(image: DynamicImage, max_edge: Option<u32>) -> DynamicImage {
    let [width, height] = target(image.width(), image.height(), max_edge);
    if [width, height] == [image.width(), image.height()] {
        return image;
    }
    let factor = image.width().max(image.height()) / (width.max(height) * 2);
    let image = match image {
        DynamicImage::ImageRgb8(image) if factor > 1 => blocks(&image, factor).into(),
        DynamicImage::ImageRgba8(image) if factor > 1 && image.pixels().all(|pixel| pixel[3] == 255) => blocks(&image, factor).into(),
        DynamicImage::ImageLuma8(image) if factor > 1 => blocks(&image, factor).into(),
        image => image,
    };
    image.resize_exact(width, height, image::imageops::FilterType::Triangle)
}
fn blocks<P: image::Pixel<Subpixel = u8> + 'static>(image: &image::ImageBuffer<P, Vec<u8>>, factor: u32) -> image::ImageBuffer<P, Vec<u8>> {
    let channels = usize::from(P::CHANNEL_COUNT);
    let (width, height, step) = (image.width().div_ceil(factor), image.height().div_ceil(factor), factor as usize);
    let row = image.width() as usize * channels;
    let mut result = Vec::with_capacity(width as usize * height as usize * channels);
    let mut sums = vec![0_u32; width as usize * channels];
    for rows in image.as_raw().chunks(row * step) {
        sums.fill(0);
        for row in rows.chunks_exact(row) {
            for (block, sums) in row.chunks(step * channels).zip(sums.chunks_exact_mut(channels)) {
                for pixel in block.chunks_exact(channels) {
                    sums.iter_mut().zip(pixel).for_each(|(sum, value)| *sum += u32::from(*value));
                }
            }
        }
        let count = |index: usize| (rows.len() / row * step.min(image.width() as usize - index * step)) as u32;
        for (index, sums) in sums.chunks_exact(channels).enumerate() {
            let count = count(index);
            result.extend(sums.iter().map(|sum| ((sum + count / 2) / count) as u8));
        }
    }
    image::ImageBuffer::from_raw(width, height, result).expect("as many pixels as blocks")
}
