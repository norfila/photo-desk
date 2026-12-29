//! HEIC through libheif. On Windows it comes first for the photos whose
//! colours it knows better than Windows' optional codec (`decode_surely`), and
//! reads all of them where that codec is missing. The packaged libheif and its
//! dependencies are loaded as native DLLs.
//! On Linux it is the only reader for these photos, and libheif comes with the
//! system.
use super::*;
use libloading::Library;
use std::ffi::{CStr, c_char, c_int, c_void};
use std::sync::OnceLock;
type Pointer = *mut c_void;

#[repr(C)]
struct Error {
    code: c_int,
    subcode: c_int,
    message: *const c_char,
}
impl Error {
    fn check(self) -> Result<(), String> {
        if self.code == 0 {
            Ok(())
        } else {
            Err(unsafe {
                if self.message.is_null() {
                    format!("HEIF decoder error {}", self.code)
                } else {
                    CStr::from_ptr(self.message).to_string_lossy().into_owned()
                }
            })
        }
    }
}

struct Api {
    _library: Library,
    alloc: unsafe extern "C" fn() -> Pointer,
    free: unsafe extern "C" fn(Pointer),
    read: unsafe extern "C" fn(Pointer, *const c_void, usize, *const c_void) -> Error,
    primary: unsafe extern "C" fn(Pointer, *mut Pointer) -> Error,
    release_handle: unsafe extern "C" fn(Pointer),
    width: unsafe extern "C" fn(Pointer) -> c_int,
    height: unsafe extern "C" fn(Pointer) -> c_int,
    decode: unsafe extern "C" fn(Pointer, *mut Pointer, c_int, c_int, *const c_void) -> Error,
    release_image: unsafe extern "C" fn(Pointer),
    plane: unsafe extern "C" fn(Pointer, c_int, *mut c_int) -> *const u8,
    profile_size: unsafe extern "C" fn(Pointer) -> usize,
    profile: unsafe extern "C" fn(Pointer, *mut c_void) -> Error,
    bits: unsafe extern "C" fn(Pointer) -> c_int,
    #[cfg(windows)]
    named_colours: unsafe extern "C" fn(Pointer, *mut *mut NamedColours) -> Error,
    #[cfg(windows)]
    release_named: unsafe extern "C" fn(*mut NamedColours),
}
/// The start of libheif's `heif_color_profile_nclx`: a colour space given by
/// its number in the photo's container.
#[cfg(windows)]
#[repr(C)]
struct NamedColours {
    _version: u8,
    primaries: c_int,
}
/// Another name than the one with the version belongs to a package for
/// developers.
#[cfg(not(windows))]
fn library() -> Result<Library, String> {
    // SAFETY: a library of the system, whose start-up code does no more than
    // set up its decoders.
    unsafe { Library::new("libheif.so.1") }.map_err(|error| crate::lang::tf("error.heif_missing", &[("error", &error.to_string())]))
}
#[cfg(windows)]
fn library() -> Result<Library, String> {
    let mut paths = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            paths.push(dir.join("codecs/heif.dll"));
        }
    }
    paths.extend(super::codec_in_source("heif.dll"));
    let path = paths
        .into_iter()
        .find(|path| path.is_file())
        .ok_or("The bundled HEIF decoder is missing (codecs/heif.dll)")?
        .canonicalize()
        .map_err(|e| e.to_string())?;
    Ok(unsafe { libloading::os::windows::Library::load_with_flags(&path, 0x1100) }
        .map_err(|e| {
            format!(
                "{e}: {} ({})",
                std::io::Error::last_os_error(),
                path.display()
            )
        })?
        .into())
}
impl Api {
    fn load() -> Result<Self, String> {
        let library = library()?;
        unsafe {
            macro_rules! sym {
                ($name:literal) => {
                    *library
                        .get(concat!($name, "\0").as_bytes())
                        .map_err(|e| e.to_string())?
                };
            }
            Ok(Self {
                alloc: sym!("heif_context_alloc"),
                free: sym!("heif_context_free"),
                read: sym!("heif_context_read_from_memory_without_copy"),
                primary: sym!("heif_context_get_primary_image_handle"),
                release_handle: sym!("heif_image_handle_release"),
                width: sym!("heif_image_handle_get_width"),
                height: sym!("heif_image_handle_get_height"),
                decode: sym!("heif_decode_image"),
                release_image: sym!("heif_image_release"),
                plane: sym!("heif_image_get_plane_readonly"),
                profile_size: sym!("heif_image_handle_get_raw_color_profile_size"),
                profile: sym!("heif_image_handle_get_raw_color_profile"),
                bits: sym!("heif_image_handle_get_luma_bits_per_pixel"),
                #[cfg(windows)]
                named_colours: sym!("heif_image_handle_get_nclx_color_profile"),
                #[cfg(windows)]
                release_named: sym!("heif_nclx_color_profile_free"),
                _library: library,
            })
        }
    }
}
struct Owner<'a> {
    pointer: Pointer,
    release: unsafe extern "C" fn(Pointer),
    _api: &'a Api,
}
impl Drop for Owner<'_> {
    fn drop(&mut self) {
        if !self.pointer.is_null() {
            unsafe { (self.release)(self.pointer) }
        }
    }
}

fn api() -> Result<&'static Api, String> {
    static API: OnceLock<Result<Api, String>> = OnceLock::new();
    API.get_or_init(Api::load).as_ref().map_err(Clone::clone)
}

/// The size of the main picture, upright.
#[cfg(not(windows))]
pub(super) fn dimensions(path: &Path) -> Result<[u32; 2], String> {
    let api = api()?;
    let bytes = std::fs::read(path).map_err(|e| crate::platform::reason(&e))?;
    unsafe {
        let context = Owner { pointer: (api.alloc)(), release: api.free, _api: api };
        if context.pointer.is_null() {
            return Err("Could not allocate HEIF decoder".into());
        }
        (api.read)(context.pointer, bytes.as_ptr().cast(), bytes.len(), std::ptr::null()).check()?;
        let mut pointer = std::ptr::null_mut();
        (api.primary)(context.pointer, &mut pointer).check()?;
        let handle = Owner { pointer, release: api.release_handle, _api: api };
        match ((api.width)(handle.pointer), (api.height)(handle.pointer)) {
            (width @ 1.., height @ 1..) => Ok([width as u32, height as u32]),
            _ => Err("Invalid HEIF dimensions".into()),
        }
    }
}

pub(super) fn decode(
    path: &Path,
    max_edge: Option<u32>,
    metadata: &mut Metadata,
) -> Result<(Vec<u8>, u32, u32, [u32; 2]), String> {
    decode_if(path, max_edge, metadata, |_, _| true)
}

/// As `decode`, but only a photo with a colour profile, or one that says it is
/// in sRGB. Windows' codec shows those in wrong colours: it takes the video
/// formula of HD television for a photo's own, and where it has already turned
/// Display P3 into sRGB it still hands over the profile, so that applying it
/// would do so twice. A photo that only names another colour space, by number,
/// is left to Windows, which turns that into sRGB; this reader does not.
#[cfg(windows)]
pub(super) fn decode_surely(
    path: &Path,
    max_edge: Option<u32>,
    metadata: &mut Metadata,
) -> Result<(Vec<u8>, u32, u32, [u32; 2]), String> {
    const SRGB: c_int = 1;
    decode_if(path, max_edge, metadata, |api, handle| unsafe {
        if (api.profile_size)(handle) > 0 {
            return true;
        }
        let mut named = std::ptr::null_mut();
        if (api.named_colours)(handle, &mut named).check().is_err() || named.is_null() {
            return false;
        }
        let srgb = (*named).primaries == SRGB;
        (api.release_named)(named);
        srgb
    })
}

/// Decodes the main picture if `wanted` says so of its handle.
fn decode_if(
    path: &Path,
    max_edge: Option<u32>,
    metadata: &mut Metadata,
    wanted: impl FnOnce(&Api, Pointer) -> bool,
) -> Result<(Vec<u8>, u32, u32, [u32; 2]), String> {
    let api = api()?;
    let bytes = std::fs::read(path).map_err(|e| crate::platform::reason(&e))?;
    unsafe {
        let context = Owner {
            pointer: (api.alloc)(),
            release: api.free,
            _api: api,
        };
        if context.pointer.is_null() {
            return Err("Could not allocate HEIF decoder".into());
        }
        (api.read)(
            context.pointer,
            bytes.as_ptr().cast(),
            bytes.len(),
            std::ptr::null(),
        )
        .check()?;
        let mut pointer = std::ptr::null_mut();
        (api.primary)(context.pointer, &mut pointer).check()?;
        let handle = Owner {
            pointer,
            release: api.release_handle,
            _api: api,
        };
        if !wanted(api, handle.pointer) {
            return Err("Another reader knows this photo's colours better".into());
        }
        let width = (api.width)(handle.pointer);
        let height = (api.height)(handle.pointer);
        if width <= 0 || height <= 0 || width as u64 * height as u64 > 500_000_000 {
            return Err("Invalid or excessively large HEIF dimensions".into());
        }
        let original = [width as u32, height as u32];
        let mut pointer = std::ptr::null_mut();
        // RGB=1, interleaved RGBA=11. The default decoding options apply item transforms.
        (api.decode)(handle.pointer, &mut pointer, 1, 11, std::ptr::null()).check()?;
        let image = Owner {
            pointer,
            release: api.release_image,
            _api: api,
        };
        let mut stride = 0;
        let plane = (api.plane)(image.pointer, 10, &mut stride);
        if plane.is_null() || stride < (width * 4) {
            return Err("HEIF decoder did not return an RGBA plane".into());
        }
        let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
        for row in 0..height as usize {
            pixels.extend_from_slice(std::slice::from_raw_parts(
                plane.add(row * stride as usize),
                width as usize * 4,
            ));
        }
        let image = RgbaImage::from_raw(width as u32, height as u32, pixels)
            .ok_or("Invalid HEIF pixel buffer")?;
        let image = resize(DynamicImage::ImageRgba8(image), max_edge).into_rgba8();
        let (width, height) = image.dimensions();
        let mut pixels = image.into_raw();
        if let bits @ 1.. = (api.bits)(handle.pointer) {
            metadata.insert("bit_depth".into(), format!("{bits}-bit"));
        }
        let profile_size = (api.profile_size)(handle.pointer);
        if profile_size > 0 && profile_size < 32 * 1024 * 1024 {
            let mut profile = vec![0u8; profile_size];
            if (api.profile)(handle.pointer, profile.as_mut_ptr().cast())
                .check()
                .is_ok()
            {
                match native::convert_icc(&pixels, width, height, &profile) {
                    Ok(converted) => {
                        pixels = converted;
                        metadata.insert("color_space".into(), "sRGB (ICC converted)".into());
                        metadata.insert("color_profile".into(), "Embedded ICC profile".into());
                    }
                    Err(_) => {
                        metadata.insert(
                            "color_profile".into(),
                            "Embedded profile could not be applied".into(),
                        );
                    }
                }
            }
        }
        Ok((pixels, width, height, original))
    }
}
