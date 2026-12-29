//! Pictures through Windows' own decoders (WIC), and colour conversion.
use super::*;
use std::os::windows::ffi::OsStrExt;
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize,
};
use windows::core::{Interface, PCWSTR};

struct Apartment(bool);
impl Apartment {
    fn new() -> Self {
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe {
                CoUninitialize();
            }
        }
    }
}
pub(super) type Pixels = (Vec<u8>, u32, u32, [u32; 2], u32);

pub(super) fn dimensions(path: &Path) -> Result<[u32; 2], String> {
    let _apartment = Apartment::new();
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| e.to_string())?;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let decoder = factory
            .CreateDecoderFromFilename(
                PCWSTR(wide.as_ptr()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )
            .map_err(|e| e.to_string())?;
        let frame = decoder.GetFrame(0).map_err(|e| e.to_string())?;
        let (mut width, mut height) = (0, 0);
        frame
            .GetSize(&mut width, &mut height)
            .map_err(|e| e.to_string())?;
        Ok([width, height])
    }
}

pub(super) fn decode_file(
    path: &Path,
    max_edge: Option<u32>,
    metadata: &mut Metadata,
) -> Result<Pixels, String> {
    let _apartment = Apartment::new();
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| e.to_string())?;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let decoder = factory
            .CreateDecoderFromFilename(
                PCWSTR(wide.as_ptr()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )
            .map_err(|e| e.to_string())?;
        decode_frame(&factory, &decoder, max_edge, metadata).map_err(|e| e.to_string())
    }
}

pub(super) fn decode_memory(
    bytes: &[u8],
    max_edge: Option<u32>,
    metadata: &mut Metadata,
) -> Result<Pixels, String> {
    let _apartment = Apartment::new();
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| e.to_string())?;
        let stream = factory.CreateStream().map_err(|e| e.to_string())?;
        stream
            .InitializeFromMemory(bytes)
            .map_err(|e| e.to_string())?;
        let decoder = factory
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
            .map_err(|e| e.to_string())?;
        decode_frame(&factory, &decoder, max_edge, metadata).map_err(|e| e.to_string())
    }
}

pub(super) fn convert_icc(
    pixels: &[u8],
    width: u32,
    height: u32,
    profile: &[u8],
) -> Result<Vec<u8>, String> {
    let _apartment = Apartment::new();
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| e.to_string())?;
        let bitmap = factory
            .CreateBitmapFromMemory(
                width,
                height,
                &GUID_WICPixelFormat32bppRGBA,
                width * 4,
                pixels,
            )
            .map_err(|e| e.to_string())?;
        let source = factory.CreateColorContext().map_err(|e| e.to_string())?;
        source
            .InitializeFromMemory(profile)
            .map_err(|e| e.to_string())?;
        let destination = factory.CreateColorContext().map_err(|e| e.to_string())?;
        destination
            .InitializeFromExifColorSpace(1)
            .map_err(|e| e.to_string())?;
        let transform = factory
            .CreateColorTransformer()
            .map_err(|e| e.to_string())?;
        transform
            .Initialize(
                &bitmap,
                &source,
                &destination,
                &GUID_WICPixelFormat32bppRGBA,
            )
            .map_err(|e| e.to_string())?;
        let mut result = vec![0u8; pixels.len()];
        transform
            .CopyPixels(std::ptr::null(), width * 4, &mut result)
            .map_err(|e| e.to_string())?;
        Ok(result)
    }
}

/// How many colour profiles a WebP picture has. Its reader answers an empty
/// list, which is what the `windows` crate's own call hands over, with none;
/// asked without a list it tells. HEIC and AVIF are the same in that, but must
/// not be asked so: their reader has changed the colours already (`heif.rs`).
unsafe fn webp_profiles(frame: &IWICBitmapFrameDecode) -> u32 {
    let mut count = 0;
    let answer = unsafe {
        (Interface::vtable(frame).GetColorContexts)(Interface::as_raw(frame), 0, std::ptr::null_mut(), &mut count)
    };
    if answer.is_ok() { count } else { 0 }
}

/// Whether a "profile" only says that the picture is in sRGB, as the reader
/// for WebP does of one without a profile: there is nothing to convert.
unsafe fn only_says_srgb(context: &IWICColorContext) -> bool {
    unsafe {
        context.GetType().is_ok_and(|kind| kind == WICColorContextExifColorSpace)
            && context.GetExifColorSpace().is_ok_and(|space| space == 1)
    }
}

unsafe fn decode_frame(
    factory: &IWICImagingFactory,
    decoder: &IWICBitmapDecoder,
    max_edge: Option<u32>,
    metadata: &mut Metadata,
) -> windows::core::Result<Pixels> {
    unsafe {
        let frame = decoder.GetFrame(0)?;
        let (mut width, mut height) = (0, 0);
        frame.GetSize(&mut width, &mut height)?;
        if let Ok(format) = frame.GetPixelFormat() {
            if let Ok(component) = factory.CreateComponentInfo(&format) {
                if let Ok(info) = component.cast::<IWICPixelFormatInfo>() {
                    if let (Ok(bits), Ok(channels)) =
                        (info.GetBitsPerPixel(), info.GetChannelCount())
                    {
                        let depth = match bits {
                            24 | 32 => 8,
                            48 | 64 => 16,
                            96 | 128 => 32,
                            _ => bits / channels.max(1),
                        };
                        metadata.insert("bit_depth".into(), format!("{depth}-bit"));
                    }
                }
            }
        }
        let original = [width, height];
        let requested = target(width, height, max_edge);
        let mut source: IWICBitmapSource = frame.cast()?;
        if requested != original {
            // Native JPEG DCT reduction avoids first decoding all 96 million pixels.
            if let Ok(transform) = frame.cast::<IWICBitmapSourceTransform>() {
                let (mut reduced_w, mut reduced_h) = (requested[0], requested[1]);
                let mut pixel_format = GUID_WICPixelFormat32bppRGBA;
                if transform
                    .GetClosestSize(&mut reduced_w, &mut reduced_h)
                    .is_ok()
                    && transform.GetClosestPixelFormat(&mut pixel_format).is_ok()
                {
                    let channels = if pixel_format == GUID_WICPixelFormat24bppBGR
                        || pixel_format == GUID_WICPixelFormat24bppRGB
                    {
                        3
                    } else if pixel_format == GUID_WICPixelFormat32bppRGBA
                        || pixel_format == GUID_WICPixelFormat32bppBGRA
                        || pixel_format == GUID_WICPixelFormat32bppBGR
                    {
                        4
                    } else {
                        0
                    };
                    if channels > 0 && reduced_w.max(reduced_h) < width.max(height) {
                        let stride = reduced_w
                            .checked_mul(channels)
                            .ok_or_else(|| windows::core::Error::from_win32())?;
                        let mut reduced = vec![0u8; stride as usize * reduced_h as usize];
                        if transform
                            .CopyPixels(
                                std::ptr::null(),
                                reduced_w,
                                reduced_h,
                                &pixel_format,
                                WICBitmapTransformRotate0,
                                stride,
                                &mut reduced,
                            )
                            .is_ok()
                        {
                            let bitmap = factory.CreateBitmapFromMemory(
                                reduced_w,
                                reduced_h,
                                &pixel_format,
                                stride,
                                &reduced,
                            )?;
                            source = bitmap.cast()?;
                            width = reduced_w;
                            height = reduced_h;
                        }
                    }
                }
            }
            if [width, height] != requested {
                let scaler = factory.CreateBitmapScaler()?;
                scaler.Initialize(
                    &source,
                    requested[0],
                    requested[1],
                    WICBitmapInterpolationModeFant,
                )?;
                source = scaler.cast()?;
            }
            width = requested[0];
            height = requested[1];
        }
        let webp = decoder.GetContainerFormat().is_ok_and(|format| format == GUID_ContainerFormatWebp);
        let mut count = 0;
        let mut converted = false;
        let answered = if webp {
            count = webp_profiles(&frame);
            true
        } else {
            frame.GetColorContexts(&mut [], &mut count).is_ok()
        };
        if answered && count > 0 && count <= 8 {
            let mut contexts: Vec<Option<IWICColorContext>> = (0..count)
                .map(|_| factory.CreateColorContext().ok())
                .collect();
            if frame.GetColorContexts(&mut contexts, &mut count).is_ok() {
                let context = contexts.first().and_then(Option::as_ref);
                if let Some(context) = context.filter(|context| !(webp && only_says_srgb(context))) {
                    let destination = factory.CreateColorContext()?;
                    destination.InitializeFromExifColorSpace(1)?;
                    let transform = factory.CreateColorTransformer()?;
                    if transform
                        .Initialize(
                            &source,
                            context,
                            &destination,
                            &GUID_WICPixelFormat32bppRGBA,
                        )
                        .is_ok()
                    {
                        source = transform.cast()?;
                        converted = true;
                        metadata.insert("color_space".into(), "sRGB (ICC converted)".into());
                        metadata.insert("color_profile".into(), "Embedded ICC profile".into());
                    } else {
                        metadata.insert(
                            "color_profile".into(),
                            "Embedded profile could not be applied".into(),
                        );
                    }
                }
            }
        }
        if !converted {
            let converter = factory.CreateFormatConverter()?;
            converter.Initialize(
                &source,
                &GUID_WICPixelFormat32bppRGBA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )?;
            source = converter.cast()?;
        }
        let stride = width
            .checked_mul(4)
            .ok_or_else(|| windows::core::Error::from_win32())?;
        let length = stride
            .checked_mul(height)
            .ok_or_else(|| windows::core::Error::from_win32())?;
        let mut pixels = vec![0u8; length as usize];
        source.CopyPixels(std::ptr::null(), stride, &mut pixels)?;
        Ok((
            pixels,
            width,
            height,
            original,
            decoder.GetFrameCount().unwrap_or(1),
        ))
    }
}
