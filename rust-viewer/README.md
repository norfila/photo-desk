# Photo Desk — Rust edition

Photo Desk is a native image viewer for Windows, macOS and Linux, written in Rust. This
page names keys and places as they are on Windows; the
[user guide](https://github.com/norfila/photo-desk/blob/main/docs/USER-GUIDE.md) says what is different on the other systems.

On Windows run **Photo Desk.exe**; no installation or terminal is needed. Keep the
`codecs` and `licenses` folders beside the executable when moving a portable installation.

In the source checkout, **Photo Desk.lnk** opens this compiled executable directly.
The normal build refreshes that shortcut. Batch files such as `run.cmd` are legacy
entry points and can briefly open a command shell; use the shortcut or executable.

Open photos or a folder from the toolbar, drag them onto the window, or pass filenames
on the command line. Later Explorer opens are sent directly to the running viewer.
For a separate window on Windows, hold Ctrl while double-clicking in Explorer (until the window
appears) or right-click and choose **Open in new Photo Desk window** (Windows 11:
**Show more options**); `--new-window` does the same. Windows share the review
library safely, so ratings and flags set in either window are kept.
Ratings and flags are saved with the photos the way Lightroom Classic saves them:
`xmp:Rating` and `xmpDM:pick` inside JPEG, PNG, TIFF, and DNG files, and an `.xmp`
sidecar beside RAW and HEIC files. Only that XMP changes; image data is never
rewritten. Ratings already stored in a folder's files are read when it opens. The
existing review library is kept as an index, so earlier ratings remain available.
Turn file saving off in Preferences if you prefer. Keyboard shortcuts follow
Lightroom Classic and can be changed in Preferences; press F1 for the list.

**Fit** shows the entire photo. **Fill** fills the canvas and crops overflowing edges.
Double-click a thumbnail for the photo view; F shows only the photo fullscreen and
F11 makes the window fullscreen in its current layout. In photo view
and fullscreen, a compact toolbar floats at the top center over the image, keeping
the full canvas available. Wider windows show the filename, camera, and available
exposure information; narrower windows keep the core controls.

Use its pin button or F10 to keep the toolbar visible or let it hide automatically.
When unpinned, move to the top edge to reveal it. The toolbar remains visible while
you use its controls or move into the More menu. Preferences remember
**Keep the floating toolbar visible** together with the other viewing choices.

To use the viewer from Explorer, choose **⋯ → Preferences… → Set up double-click
opening…**. The app registers in Open With for your account and opens Windows Default Apps, where you
choose the image types it should open. Registration does not replace Windows' protected
default-app choices automatically.

Camera RAW uses the bundled LibRaw decoder and shows the camera's embedded preview
at every zoom level, so a RAW photo keeps the camera's look instead of switching to a
different rendering. When a camera's preview is small, Preferences can allow a LibRaw
sensor development when zooming past it (flatter, neutral look; slower). On Windows, the
bundled libheif reads HEIC/HEIF that has a colour profile or says it is in sRGB, because
Windows' codec gets those colours wrong; the rest uses that codec where it is installed,
else libheif too. **AVIF requires a compatible Windows AV1 imaging codec**; the bundled libheif build does not include AV1 decoding.
On a Mac, macOS reads both formats, and on Linux the system's libheif.
A recognized extension does not guarantee every file variant or camera model works.

## Where the systems differ in the code

- `src/platform/windows.rs`, `macos.rs` and `linux.rs` have the same functions, one for
  each thing the app asks of the system; `unix.rs` is what macOS and Linux share.
- `src/platform/files.rs` saves, copies and moves photos on macOS and Linux, and
  `files_tests.rs` tests it, also on small disks of other kinds that it makes on a Mac.
- `src/menus.rs` says what the menus hold, once for all systems. Windows and Linux draw
  them in the window; on a Mac `src/mac_menus.rs` and `src/platform/menu_bar.rs` give the
  same entries to macOS, which shows them at the top of the screen.
- `src/decode/windows.rs`, `macos.rs` and `portable.rs` (Linux) read the usual picture
  formats. The tests on a Mac run the last one too.
- A text that differs has a second key in `lang/*.toml`, ending in `-macos` or `-linux`.
- `Cargo.toml` lists what only one system needs under that system.

## Build from source on Windows

Requirements: Windows 10/11, Rust stable for x86-64 with the Microsoft (MSVC)
toolchain (`stable-x86_64-pc-windows-msvc`) and its C++ build tools, and a Windows
resource compiler (Visual Studio's `rc.exe` or Zig). Cargo.lock pins dependency versions.
The GNU Rust toolchain cannot build the window toolkit (egui 0.37); the build script
stops with a message if it is the active one. A Zig and a Cargo package cache under
`.benchmark-toolchains` are used automatically when present.

```powershell
powershell -ExecutionPolicy Bypass -File scripts/build-rust.ps1 -Test -Package
```

The default build is offline and uses already downloaded Cargo dependencies. Use
`-Online` for the initial dependency download on a new development machine. The
release is staged in `dist/Photo Desk`, and `-Package` creates
`dist/photo-desk-<version>-windows-x64-portable.zip` and,
if Inno Setup 6 is there, the installer beside it.

The packaging script copies the native LibRaw and libheif codec DLLs and their license
texts from `rust-viewer/assets/codecs`. LibRaw and libheif can instead be
built independently from the upstream projects listed in THIRD_PARTY_NOTICES.md.

A plain `cargo build --release --locked` also works from `rust-viewer` when `rc.exe`
is on PATH. `PHOTO_DESK_ZIG` can select an explicit Zig
executable for resource compilation. The embedded manifest enables per-monitor DPI
scaling and does not request administrator privileges.

## Build from source on macOS and Linux

Requirements: Rust stable, Python 3 and a C++ compiler (Xcode's command line tools on a
Mac; `build-essential`, `zlib1g-dev` and `curl` on Ubuntu and Debian). A Mac needs Rust for
both kinds of processor: `rustup target add aarch64-apple-darwin x86_64-apple-darwin`.

```sh
python3 scripts/build-codecs.py     # LibRaw and libjpeg-turbo, from their makers' source code
cd rust-viewer && cargo test --release && cargo run --release
```

`python3 scripts/package.py` makes the download: a `.dmg` for both kinds of Mac, or a `.deb`
for the Linux it runs on. It builds the RAW library first when that is missing, looks at
what is in the package, and tries the finished app without opening a window.

On a Mac the app is signed without an Apple account ("ad hoc") and with the hardened
runtime. It may load the RAW library in its `Frameworks` folder only because it has the
entitlement `com.apple.security.cs.disable-library-validation`; that also lets you put
another build of LibRaw there.
