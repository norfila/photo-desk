//! Matched to ../cpp/main.cpp: full WIC decode into an owned BGRA buffer.
//! These tiny command-line executables isolate startup/decoding from GUI design.
use std::env;
use std::ffi::OsStr;
use std::ffi::OsString;
use std::io::{self, Write};
use std::os::windows::ffi::OsStrExt;
use std::ptr;
use std::time::Instant;
use windows::core::PCWSTR;
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};

fn json_string(value: &str) -> String {
    let mut result = String::from("\"");
    for character in value.chars() {
        match character {
            '"' => result.push_str("\\\""),
            '\\' => result.push_str("\\\\"),
            '\n' => result.push_str("\\n"),
            '\r' => result.push_str("\\r"),
            '\t' => result.push_str("\\t"),
            value if value < ' ' => result.push_str(&format!("\\u{:04x}", value as u32)),
            value => result.push(value),
        }
    }
    result.push('"');
    result
}

fn checksum(pixels: &[u8]) -> u64 {
    let mut hash = 14695981039346656037_u64;
    for byte in pixels.iter().step_by(4096) {
        hash = (hash ^ u64::from(*byte)).wrapping_mul(1099511628211);
    }
    if !pixels.is_empty() && (pixels.len() - 1) % 4096 != 0 {
        hash = (hash ^ u64::from(pixels[pixels.len() - 1])).wrapping_mul(1099511628211);
    }
    hash
}

struct DecodeResult {
    path: OsString,
    width: u32,
    height: u32,
    decode_ms: f64,
    hash: u64,
}

unsafe fn decode(factory: &IWICImagingFactory, path: &OsStr) -> Result<DecodeResult, Box<dyn std::error::Error>> {
    let wide: Vec<u16> = path.encode_wide().chain(Some(0)).collect();
    let started = Instant::now();
    let decoder = unsafe { factory.CreateDecoderFromFilename(
        PCWSTR(wide.as_ptr()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand,
    )? };
    let frame = unsafe { decoder.GetFrame(0)? };
    let converter = unsafe { factory.CreateFormatConverter()? };
    unsafe { converter.Initialize(&frame, &GUID_WICPixelFormat32bppBGRA,
        WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)? };
    let (mut width, mut height) = (0_u32, 0_u32);
    unsafe { converter.GetSize(&mut width, &mut height)? };
    let stride = width.checked_mul(4).ok_or("Image row is too large")?;
    let length = stride.checked_mul(height).ok_or("Image is too large for WIC CopyPixels")? as usize;
    if length == 0 { return Err("Empty image".into()); }
    // Match C++'s explicit memory initialization; zeroed allocation can be
    // optimized differently by the CRT/allocator and skew a language comparison.
    let mut pixels = vec![0xA5_u8; length];
    unsafe { converter.CopyPixels(ptr::null(), stride, &mut pixels)? };
    let hash = checksum(&pixels);
    let decode_ms = started.elapsed().as_secs_f64() * 1000.0;
    Ok(DecodeResult { path: path.to_os_string(), width, height, decode_ms, hash })
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.len() == 1 && args[0] == "--ready" {
        println!("{{\"mode\":\"ready\"}}");
        io::stdout().flush()?;
        return Ok(());
    }
    if args.len() < 2 || args[0] != "--decode" {
        return Err("Usage: photo-rust-bench --ready | --decode IMAGE...".into());
    }
    let batch_started = Instant::now();
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()?; }
    // Release all COM interfaces before apartment teardown, including errors.
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let factory: IWICImagingFactory = unsafe {
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?
        };
        let mut images = Vec::with_capacity(args.len() - 1);
        for path in &args[1..] {
            images.push(unsafe { decode(&factory, path)? });
        }
        let total_ms = batch_started.elapsed().as_secs_f64() * 1000.0;
        let serialized: Vec<String> = images.iter().map(|item| format!(
            "{{\"path\":{},\"width\":{},\"height\":{},\"decode_ms\":{:.6},\"checksum\":{}}}",
            json_string(&item.path.to_string_lossy()), item.width, item.height, item.decode_ms, item.hash
        )).collect();
        println!("{{\"mode\":\"decode\",\"images\":[{}],\"total_ms\":{:.6}}}",
            serialized.join(","), total_ms);
        io::stdout().flush()?;
        Ok(())
    })();
    unsafe { CoUninitialize(); }
    result
}

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
