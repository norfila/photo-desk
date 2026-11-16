# Python, C++, and Rust image-loading probes

These small Windows programs compare process startup and full
image decoding. They are separate from Photo viewer and do not change it.

All call the same Windows Imaging Component (WIC) methods: COM factory,
`CreateDecoderFromFilename`, first frame, BGRA32 format conversion, and
`CopyPixels` into an owned buffer explicitly initialized to `0xA5`. Each image is fully decoded.
All calculate the same sampled 64-bit FNV-1a checksum for output validation.
Only one decoded image buffer is retained at a time. No thumbnail shortcut,
prefetch, or previously decoded pixel cache is used.

The harness measures a fresh process until its flushed JSON result arrives,
and also records exit latency and the executable's internal decode timers.
The batch timer includes COM initialization, factory creation, per-image
allocation/decoding/checksum, and per-image buffer/interface release. Per-image
timers stop before releasing the image. JSON serialization is outside the
internal batch timer, and inside the process-to-result measurement.

The default workload is a 24 MP JPEG, 48 MP JPEG, 96 MP JPEG, and 24 MP LZW TIFF:
192 megapixels across four files. A warm-up precedes seven timed rounds per
case. Run order alternates between C++ and Rust, and dimensions/checksums are
validated on every run. OS file cache is warm and is never flushed. Compilation,
dependency downloads, and fixture generation are excluded.

Explicit nonzero initialization makes both programs write the allocated buffer
before decoding. An earlier exploratory test used zero-initialized buffers,
which permitted different allocator optimizations. Its results remain under
`artifacts/native-comparison`; the final comparison with explicit memory
initialization is under `artifacts/native-comparison-matched`.

This probes language/runtime overhead around a shared native decoder. It does
not benchmark a complete GUI, window paint, display scaling, EXIF/ICC handling,
RAW development, or alternative Rust/C++ decoder libraries. Results cannot be
compared directly to Photo viewer's smaller progressive previews.

## Builds

Portable compilers are kept under the ignored `.benchmark-toolchains` directory;
no system installation or global environment changes were made. The exact
official archive URLs and verified SHA256 values are in its `provenance.json`.

- Python: CPython 3.13.12 (64 bit), stdlib `ctypes` COM calls, no Pillow/Qt imports
  and no external Python packages. Native allocation and `memset` initialize
  the output once; the sampled checksum loop runs in Python. Its separately
  reported `checksum_ms` remains included in the pipeline times.
- C++17: Clang 22.1.8 through Zig 0.17.1, `-O3`, x86_64 Windows GNU.
- Rust: rustc 1.99.1, x86_64 Windows GNU; release optimization level 3, thin LTO,
  one codegen unit, abort on panic, stripped symbols.
- Rust uses Microsoft's `windows` 0.58.0 bindings and pinned Cargo.lock.
  These bindings use GNU import libraries compatible with the portable linker.
  The newer bindings' raw-DLL import tooling did not work with this combination;
  the same fixed WIC API is used by the successful build.

```powershell
& .\benchmarks\native_compare\cpp\build.ps1
& .\benchmarks\native_compare\rust\build.ps1
# Add -Online to the Rust build on a new machine to populate its local cache.

.\.venv\Scripts\python.exe benchmarks\native_compare\runner.py `
  --cpp benchmarks\native_compare\cpp\cpp_wic.exe `
  --rust benchmarks\native_compare\bin\rust-target\release\photo-rust-bench.exe
```

The runner writes `artifacts/native-comparison/results.json` and `results.md`,
including every measured sample, execution order, machine details, file sizes,
checksum validation, medians, and ranges. `--images`, `--rounds`,
`--batch-passes`, and `--out` allow other workloads.

To include Python, use its base interpreter (avoiding the virtual-environment
launcher) and six rounds so each of the six language orders occurs once:

```powershell
$benchmarkPython = & .\.venv\Scripts\python.exe -c "import sys; print(sys._base_executable)"
.\.venv\Scripts\python.exe benchmarks\native_compare\runner.py `
  --cpp benchmarks\native_compare\cpp\cpp_wic.exe `
  --rust benchmarks\native_compare\bin\rust-target\release\photo-rust-bench.exe `
  --python $benchmarkPython --rounds 6 --out artifacts\python-cpp-rust-comparison
```

Python is launched with `-I` to isolate user environment settings. Interpreter,
standard-library imports, ctypes bindings, and stdout setup are included in
startup. These probes hold the decoder constant; the viewer itself has additional
GUI startup costs.

API references: [Microsoft WIC decoding](https://learn.microsoft.com/en-us/windows/win32/api/wincodec/nf-wincodec-iwicimagingfactory-createdecoderfromfilename),
[format conversion](https://learn.microsoft.com/en-us/windows/win32/api/wincodec/nf-wincodec-iwicformatconverter-initialize),
and [Rust for Windows](https://github.com/microsoft/windows-rs).
