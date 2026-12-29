//! LibRaw's exported C interface. All images and contexts have explicit owners;
//! no C++ object layout or private LibRaw structure is accessed.
use super::*;
use libloading::Library;
use std::ffi::{CStr, c_char, c_int, c_uint, c_void};
use std::sync::OnceLock;

#[cfg(windows)]
const LIBRARY: &str = "raw_r.dll";
#[cfg(target_os = "macos")]
const LIBRARY: &str = "libraw_r.dylib";
#[cfg(not(any(windows, target_os = "macos")))]
const LIBRARY: &str = "libraw_r.so";

type Context = *mut c_void;
type Action = unsafe extern "C" fn(Context) -> c_int;
type SetInt = unsafe extern "C" fn(Context, c_int);
type MakeImage = unsafe extern "C" fn(Context, *mut c_int) -> *mut Processed;
/// Only LibRaw for Windows opens a file by its wide name. Everywhere else a
/// path is bytes, and is handed over as it is.
#[cfg(windows)]
type Open = unsafe extern "C" fn(Context, *const u16) -> c_int;
#[cfg(not(windows))]
type Open = unsafe extern "C" fn(Context, *const c_char) -> c_int;

/// Public `libraw_processed_image_t` header from libraw_types.h (0.21/0.22).
#[repr(C)]
struct Processed {
    kind: c_int,
    height: u16,
    width: u16,
    colors: u16,
    bits: u16,
    data_size: c_uint,
    data: [u8; 1],
}
/// Only public stable prefixes of the types returned by the C metadata getters.
#[repr(C)]
struct CameraPrefix {
    guard: [c_char; 4],
    make: [c_char; 64],
    model: [c_char; 64],
}
#[repr(C)]
struct ExposurePrefix {
    iso: f32,
    shutter: f32,
    aperture: f32,
    focal_length: f32,
}
#[repr(C)]
struct LensPrefix {
    min_focal: f32,
    max_focal: f32,
    min_aperture: f32,
    max_aperture: f32,
    exif_max_aperture: f32,
    make: [c_char; 128],
    lens: [c_char; 128],
}

struct Api {
    _library: Library,
    init: unsafe extern "C" fn(c_uint) -> Context,
    open: Open,
    close: unsafe extern "C" fn(Context),
    unpack: Action,
    unpack_thumb: Action,
    process: Action,
    adjust_sizes: Action,
    make_image: MakeImage,
    make_thumb: MakeImage,
    clear: unsafe extern "C" fn(*mut Processed),
    width: Action,
    height: Action,
    set_output_color: SetInt,
    set_output_bps: SetInt,
    set_demosaic: SetInt,
    set_no_auto_bright: SetInt,
    get_camera: unsafe extern "C" fn(Context) -> *const CameraPrefix,
    get_exposure: unsafe extern "C" fn(Context) -> *const ExposurePrefix,
    get_lens: unsafe extern "C" fn(Context) -> *const LensPrefix,
    get_cam_mul: unsafe extern "C" fn(Context, c_int) -> f32,
    set_user_mul: unsafe extern "C" fn(Context, c_int, f32),
    error: unsafe extern "C" fn(c_int) -> *const c_char,
}

impl Api {
    fn load() -> Result<Self, String> {
        let path = super::codec_in_app(LIBRARY)
            .or_else(|| super::codec_in_source(LIBRARY))
            .ok_or_else(|| crate::lang::t("error.raw_missing").to_string())?
            .canonicalize()
            .map_err(|e| e.to_string())?;
        unsafe {
            #[cfg(windows)]
            let library: Library = libloading::os::windows::Library::load_with_flags(&path, 0x1100)
                .map_err(|e| format!("Could not load RAW decoder: {e}"))?
                .into();
            #[cfg(not(windows))]
            let library = Library::new(&path).map_err(|e| e.to_string())?;
            macro_rules! sym {
                ($name:literal) => {
                    *library
                        .get(concat!($name, "\0").as_bytes())
                        .map_err(|e| format!("RAW decoder export {}: {e}", $name))?
                };
            }
            Ok(Self {
                init: sym!("libraw_init"),
                #[cfg(windows)]
                open: sym!("libraw_open_wfile"),
                #[cfg(not(windows))]
                open: sym!("libraw_open_file"),
                close: sym!("libraw_close"),
                unpack: sym!("libraw_unpack"),
                unpack_thumb: sym!("libraw_unpack_thumb"),
                process: sym!("libraw_dcraw_process"),
                adjust_sizes: sym!("libraw_adjust_sizes_info_only"),
                make_image: sym!("libraw_dcraw_make_mem_image"),
                make_thumb: sym!("libraw_dcraw_make_mem_thumb"),
                clear: sym!("libraw_dcraw_clear_mem"),
                width: sym!("libraw_get_iwidth"),
                height: sym!("libraw_get_iheight"),
                set_output_color: sym!("libraw_set_output_color"),
                set_output_bps: sym!("libraw_set_output_bps"),
                set_demosaic: sym!("libraw_set_demosaic"),
                set_no_auto_bright: sym!("libraw_set_no_auto_bright"),
                get_camera: sym!("libraw_get_iparams"),
                get_exposure: sym!("libraw_get_imgother"),
                get_lens: sym!("libraw_get_lensinfo"),
                get_cam_mul: sym!("libraw_get_cam_mul"),
                set_user_mul: sym!("libraw_set_user_mul"),
                error: sym!("libraw_strerror"),
                _library: library,
            })
        }
    }
    fn check(&self, result: c_int) -> Result<(), String> {
        if result == 0 {
            Ok(())
        } else {
            let message = unsafe {
                let error = (self.error)(result);
                if error.is_null() {
                    format!("LibRaw error {result}")
                } else {
                    CStr::from_ptr(error).to_string_lossy().into_owned()
                }
            };
            Err(message)
        }
    }
}

struct Raw<'a> {
    api: &'a Api,
    pointer: Context,
}
impl Drop for Raw<'_> {
    fn drop(&mut self) {
        unsafe {
            (self.api.close)(self.pointer);
        }
    }
}
struct MemoryImage<'a> {
    api: &'a Api,
    pointer: *mut Processed,
}
impl Drop for MemoryImage<'_> {
    fn drop(&mut self) {
        unsafe {
            (self.api.clear)(self.pointer);
        }
    }
}

fn ascii(bytes: &[c_char]) -> String {
    let bytes: Vec<u8> = bytes
        .iter()
        .take_while(|&&byte| byte != 0)
        .map(|&byte| byte as u8)
        .collect();
    String::from_utf8_lossy(&bytes).trim().to_owned()
}

/// RAW files show the camera's embedded preview at every stage, so the photo
/// keeps the camera's rendering while browsing and zooming. `develop` allows a
/// LibRaw sensor development only when that preview is clearly smaller than
/// the sensor and more detail is requested (`detail`). The returned flag says
/// whether a sharper version is still available.
pub(super) fn decode(
    path: &Path,
    max_edge: Option<u32>,
    detail: bool,
    develop: bool,
    orientation: u32,
    metadata: &mut Metadata,
) -> Result<(Vec<u8>, u32, u32, [u32; 2], String, bool), String> {
    static API: OnceLock<Result<Api, String>> = OnceLock::new();
    let api = API.get_or_init(Api::load).as_ref().map_err(Clone::clone)?;
    #[cfg(windows)]
    let name: Vec<u16> = {
        use std::os::windows::ffi::OsStrExt;
        path.as_os_str().encode_wide().chain(Some(0)).collect()
    };
    #[cfg(not(windows))]
    let name = {
        use std::os::unix::ffi::OsStrExt;
        std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(|e| e.to_string())?
    };
    unsafe {
        let raw = Raw {
            api,
            pointer: (api.init)(0),
        };
        if raw.pointer.is_null() {
            return Err("Could not allocate a RAW decoder".into());
        }
        api.check((api.open)(raw.pointer, name.as_ptr()))?;
        let mut original = [
            (api.width)(raw.pointer).max(1) as u32,
            (api.height)(raw.pointer).max(1) as u32,
        ];
        metadata.insert("color_space".into(), "sRGB".into());
        let camera = (api.get_camera)(raw.pointer);
        if let Some(camera) = camera.as_ref() {
            let make = ascii(&camera.make);
            let model = ascii(&camera.model);
            let value = if model.to_lowercase().starts_with(&make.to_lowercase()) {
                model
            } else {
                format!("{make} {model}").trim().into()
            };
            if !value.is_empty() {
                metadata.insert("camera".into(), value);
            }
        }
        if let Some(exposure) = (api.get_exposure)(raw.pointer).as_ref() {
            for (key, value, prefix, suffix) in [
                ("iso", exposure.iso, "", ""),
                ("aperture", exposure.aperture, "f/", ""),
                ("focal_length", exposure.focal_length, "", " mm"),
            ] {
                if value.is_finite() && value > 0.0 {
                    metadata
                        .entry(key.into())
                        .or_insert_with(|| format!("{prefix}{value}{suffix}"));
                }
            }
            if exposure.shutter > 0.0 {
                metadata.entry("exposure".into()).or_insert_with(|| {
                    if exposure.shutter < 1.0 {
                        format!("1/{:.0} s", 1.0 / exposure.shutter)
                    } else {
                        format!("{} s", exposure.shutter)
                    }
                });
            }
        }
        if let Some(lens) = (api.get_lens)(raw.pointer).as_ref() {
            let value = ascii(&lens.lens);
            if !value.is_empty() {
                metadata.entry("lens".into()).or_insert(value);
            }
        }
        if (api.unpack_thumb)(raw.pointer) == 0 {
            let mut error = 0;
            let thumb = MemoryImage {
                api,
                pointer: (api.make_thumb)(raw.pointer, &mut error),
            };
            let edge = if detail { None } else { max_edge };
            if !thumb.pointer.is_null() && error == 0 {
                if let Ok((pixels, width, height, native)) = unpack_image(&thumb, edge, metadata) {
                    let sensor_edge = original[0].max(original[1]).max(1);
                    let native_edge = native[0].max(native[1]);
                    // Many cameras embed a full-size JPEG; treat ≥85% as full size.
                    let full_size = native_edge as f32 >= sensor_edge as f32 * 0.85;
                    if !detail || full_size || !develop {
                        let (pixels, width, height) = orient(pixels, width, height, orientation);
                        // This helper advances LibRaw's processing state. Call it only
                        // when returning a preview, never before a sensor development.
                        if (api.adjust_sizes)(raw.pointer) == 0 {
                            original = [
                                (api.width)(raw.pointer).max(1) as u32,
                                (api.height)(raw.pointer).max(1) as u32,
                            ];
                        } else if (5..=8).contains(&orientation) {
                            original.swap(0, 1);
                        }
                        metadata.insert(
                            "raw_rendering".into(),
                            if full_size {
                                "Camera embedded preview (full size)".into()
                            } else {
                                format!("Camera embedded preview ({} × {})", native[0], native[1])
                            },
                        );
                        let sharper = edge.is_some_and(|edge| native_edge > edge)
                            || (develop && !full_size && !detail);
                        return Ok((pixels, width, height, original, "RAW".into(), sharper));
                    }
                }
            }
        }
        // Camera white balance, display sRGB, 8-bit output; LibRaw supplies EXIF rotation.
        (api.set_output_color)(raw.pointer, 1);
        (api.set_output_bps)(raw.pointer, 8);
        (api.set_demosaic)(raw.pointer, if detail { 3 } else { 0 });
        (api.set_no_auto_bright)(raw.pointer, 1);
        for channel in 0..4 {
            let value = (api.get_cam_mul)(raw.pointer, channel);
            if value.is_finite() && value > 0.0 {
                (api.set_user_mul)(raw.pointer, channel, value);
            }
        }
        api.check((api.unpack)(raw.pointer))?;
        api.check((api.process)(raw.pointer))?;
        let mut error = 0;
        let image = MemoryImage {
            api,
            pointer: (api.make_image)(raw.pointer, &mut error),
        };
        api.check(error)?;
        if image.pointer.is_null() {
            return Err("RAW decoder did not return pixels".into());
        }
        original = [
            (*image.pointer).width as u32,
            (*image.pointer).height as u32,
        ];
        let (pixels, width, height, _) = unpack_image(&image, max_edge, metadata)?;
        metadata.insert(
            "raw_rendering".into(),
            if detail {
                "Developed sensor data"
            } else {
                "Developed sensor preview"
            }
            .into(),
        );
        Ok((
            pixels,
            width,
            height,
            original,
            "RAW".into(),
            !detail || max_edge.is_some_and(|edge| original[0].max(original[1]) > edge),
        ))
    }
}

/// Pixels resized to `max_edge`, plus the image's native size before resizing.
unsafe fn unpack_image(
    image: &MemoryImage<'_>,
    max_edge: Option<u32>,
    metadata: &mut Metadata,
) -> Result<(Vec<u8>, u32, u32, [u32; 2]), String> {
    unsafe {
        let value = &*image.pointer;
        if value.data_size == 0 || value.data_size > 2_000_000_000 {
            return Err("Invalid RAW preview size".into());
        }
        let bytes = std::slice::from_raw_parts(
            std::ptr::addr_of!(value.data).cast::<u8>(),
            value.data_size as usize,
        );
        if value.kind == 1 {
            let (pixels, width, height, native, _) =
                native::decode_memory(bytes, max_edge, metadata)?;
            return Ok((pixels, width, height, native));
        }
        if value.kind != 2 || value.bits != 8 || !(1..=4).contains(&value.colors) {
            return Err("Unsupported RAW pixel format".into());
        }
        let width = value.width as u32;
        let height = value.height as u32;
        let channels = value.colors as usize;
        if bytes.len() != width as usize * height as usize * channels {
            return Err("RAW pixel buffer size does not match its dimensions".into());
        }
        let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
        for pixel in bytes.chunks_exact(channels) {
            if channels < 3 {
                rgba.extend_from_slice(&[pixel[0], pixel[0], pixel[0], 255]);
            } else {
                rgba.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 255]);
            }
        }
        let image =
            RgbaImage::from_raw(width, height, rgba).ok_or("Invalid RAW image dimensions")?;
        let native = [width, height];
        let image = resize(DynamicImage::ImageRgba8(image), max_edge).into_rgba8();
        let (width, height) = image.dimensions();
        Ok((image.into_raw(), width, height, native))
    }
}
