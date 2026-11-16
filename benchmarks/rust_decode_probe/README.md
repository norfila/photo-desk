This small development executable exercises the same Rust decoder used by Photo viewer. It does not load the GUI or start Python. `verify.py` is an optional development check that generates fixtures and compares decoded pixels against Pillow/LCMS; it is not shipped or used by the viewer.

From the workspace root, use the repository's Rust toolchain environment and run:

```powershell
cargo build --release --offline --manifest-path benchmarks/rust_decode_probe/Cargo.toml --target-dir rust-viewer/target
cargo test --release --offline --manifest-path benchmarks/rust_decode_probe/Cargo.toml --target-dir rust-viewer/target
rust-viewer/target/release/rust-decode-probe.exe .benchmark-fixtures/v1-jpeg-96mp.jpg
rust-viewer/target/release/rust-decode-probe.exe --thumbnail tests/local-fixtures/iss030e122639.NEF
rust-viewer/target/release/rust-decode-probe.exe --full tests/local-fixtures/iss030e122639.NEF
.venv/Scripts/python.exe benchmarks/rust_decode_probe/verify.py
```

The default pass bounds the image's longest edge at 1920 pixels. `--thumbnail` uses 384 pixels; `--full` requests all pixels and a real LibRaw development for RAW. `--png OUTPUT.png` writes the decoded display pixels for inspection. Timing includes metadata, native decode, size reduction, orientation, ICC conversion, animation preparation, and sampled histogram construction; it excludes application startup and display upload.

The optional test files in `.benchmark-fixtures`, `tests/local-fixtures`, and `artifacts/codec-fixtures` are used when present. `artifacts/rust-codecs/verification.json` records the generated image-quality checks. They include all eight EXIF orientations, Adobe RGB ICC conversion for JPEG/PSD/JPEG2000, animated GIF/WebP/PNG, 16-bit TIFF, PCX/PSD pixels, and a real NEF embedded preview and full development with rotated-camera and unchanged-source checks.
