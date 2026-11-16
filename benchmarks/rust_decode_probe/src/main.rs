#[path = "../../../rust-viewer/src/types.rs"] mod types;
#[path = "../../../rust-viewer/src/decode.rs"] mod decode;
use std::path::PathBuf;

fn main() {
    let mut edge = Some(1920);
    let mut detail = false;
    let mut output = None;
    let mut paths = Vec::new();
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_string_lossy().as_ref() {
            "--full" => { edge=None;detail=true; },
            "--thumbnail" => edge=Some(384),
            "--png" => output=args.next().map(PathBuf::from),
            _ => paths.push(PathBuf::from(arg)),
        }
    }
    let mut failed = false;
    for path in paths {
        match decode::decode(&path,edge,detail) {
            Ok(image) => {
                let digest = image.pixels.chunks_exact(4).step_by(4096).fold(0u64, |hash,pixel| hash.wrapping_mul(1099511628211)^u32::from_le_bytes(pixel.try_into().unwrap()) as u64);
                println!("{}",serde_json::json!({"path":path,"width":image.width,"height":image.height,"original_size":image.original_size,
                    "elapsed_ms":image.elapsed_ms,"preview":image.preview,"frames":image.frames.len(),"format":image.format,"checksum":digest,"metadata":image.metadata}));
                if let Some(destination) = &output {
                    image::save_buffer(destination,&image.pixels,image.width,image.height,image::ColorType::Rgba8).unwrap();
                }
            },
            Err(error) => {failed=true;println!("{}",serde_json::json!({"path":path,"error":error}));},
        }
    }
    if failed {std::process::exit(1);}
}
