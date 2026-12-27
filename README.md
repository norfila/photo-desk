# Photo Desk

A native photo viewer for Windows, macOS and Linux, written in Rust, for browsing
a shoot quickly and culling it the way Lightroom Classic does. Ratings and flags are
saved with the photos as Lightroom saves them; image data is never changed.

![Folder tree, a photo with its information panel, and the filmstrip with keywords and ratings](docs/screenshots/main.png)

<p>
  <img src="docs/screenshots/compare.png" width="49%" alt="Compare view with two photos side by side">
  <img src="docs/screenshots/map.png" width="49%" alt="Map view with the photos' places joined as a route whose arrows show its direction, and the places listed beside it">
</p>
<p>
  <img src="docs/screenshots/keywords.png" width="49%" alt="Thumbnail grid with each photo's keywords under it, and the keyword tree beside it">
  <img src="docs/screenshots/filters.png" width="49%" alt="Filter search suggesting metadata fields and values as you type">
</p>

The screenshots show made-up example pictures.

## Features

- Lightroom Classic–style culling: 0–5 stars, pick and reject flags, the same keys
- Ratings and flags written as XMP into the file or a sidecar that Lightroom reads
- Keywords in a tree you regroup by dragging, in separate lists (animals, people, …),
  stored in the photos where Lightroom and digiKam read them
- Fast thumbnail-first browsing: camera JPEGs show their built-in preview at once,
  and the next photos are prepared ahead of you
- Folder tree that shows a folder together with its subfolders, thumbnail grid, and
  sorting by name, date, rating or type
- Camera RAW via LibRaw, shown with the camera's own embedded preview
- Filters on any metadata field, with a search bar, value pickers and saved presets
- Compare view with linked zoom, statistics charts, and a map (offline by default)
  that shows where photos were taken
- A location editor like digiKam's, in a window of its own: a list of photos under
  the map, positions placed
  by dragging and written into the photo files only when you press Apply; photos
  taken before the camera had found its position can take it from the photos taken
  minutes later, each proposal shown with the photo it comes from
- Full metadata panel with histogram or color wheel, an info overlay on **I** as in
  Lightroom, English and German interface, editable shortcuts

How everything works in detail: [docs/USER-GUIDE.md](docs/USER-GUIDE.md)

Besides the usual formats, the viewer reads HEIC/HEIF, AVIF, JPEG 2000, PSD
composites, PCX and QOI, and on Windows anything an imaging codec provides. AVIF
needs an AV1 codec there.

## Install

From the [latest release](https://github.com/norfila/photo-desk/releases/latest).
There is no automatic updater. Version 2.0.0 is for Windows only; the downloads for
macOS and Linux come with a later version.

**Windows** (10 and 11, 64-bit):

1. Download one of the two. They hold the same app and use the same settings.
   - **Installer**, `photo-desk-<version>-windows-x64-setup.exe`: run it. It installs
     for your user account only and needs no administrator. A newer version goes over
     the old one; remove the app in Windows' settings under Apps.
   - **Portable**, `photo-desk-<version>-windows-x64-portable.zip`: extract it completely
     and open **Photo Desk\Photo Desk.exe**. Keep the executable, the `codecs` and
     `licenses` folders and the runtime DLLs together when you move it. The settings are
     in your user profile, not in this folder.
2. The files are unsigned, so Windows may warn the first time: choose **More info**, then
   **Run anyway**.
3. To open photos by double-click in Explorer, use **File → Preferences… → System →
   Set up double-click opening…**.

**macOS** (13 or newer, Apple silicon and Intel):

1. Open the `.dmg` and drag Photo Desk into the Applications folder.
2. Start it. macOS blocks the first start, because the app is not registered with
   Apple. Click **Done**, not **Move to Trash**.
3. Open System Settings → Privacy & Security, scroll down and click **Open Anyway**.
   This is needed once for each version you download.
4. To open photos by double-click, open a folder with your photos and use **Photo Desk →
   Preferences… → System → Set up double-click opening…**.

The menus are in the menu bar at the top of the screen; on Windows and Linux they are
in the window. It was tried on macOS 27 with Apple silicon, but not on an Intel Mac or
an older macOS.

**Linux** (Ubuntu 24.04, Debian 13 or newer):

- `-linux-x64.deb` is for most computers, `-linux-arm64.deb` for those with an ARM
  processor.
- Install it from the folder it is in, for example:
  `sudo apt install ./photo-desk-<version>-linux-x64.deb`
- To open photos by double-click, use **File → Preferences… → System → Set up
  double-click opening**.

It has not been tried on a Linux desktop yet.

## Build from source

Every system builds its own download. Dependency versions are pinned in
`rust-viewer/Cargo.lock`. More details are in the
[Rust build notes](rust-viewer/README.md).

**Windows**: 64-bit Windows 10/11, Rust stable with the Microsoft (MSVC) toolchain
and its C++ build tools, and a Windows resource compiler (`rc.exe` or Zig).

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\build-rust.ps1 -Test -Package
```

It stages the portable folder in `dist\Photo Desk` and, with `-Package`, creates
`dist\photo-desk-<version>-windows-x64-portable.zip` and, if
[Inno Setup 6](https://jrsoftware.org/isinfo.php) is there, the installer beside it.
`build.cmd` builds and packages from a development terminal. The native codec DLLs (LibRaw, libheif) and their license texts
come from `rust-viewer\assets\codecs`.

**macOS and Linux**: Rust stable, Python 3 and a C++ compiler (Xcode's command line
tools on a Mac; `build-essential`, `zlib1g-dev` and `curl` on Ubuntu and Debian). A Mac
needs Rust for both kinds of processor:
`rustup target add aarch64-apple-darwin x86_64-apple-darwin`.

```sh
python3 scripts/package.py
```

It creates `dist/photo-desk-<version>-macos-universal.dmg` on a Mac and
`dist/photo-desk-<version>-linux-x64.deb` or `-arm64.deb` on Linux. The first time it
downloads the source code of LibRaw and libjpeg-turbo and builds them.

Cargo works offline by default and uses the packages that are there. For the first
build on a new computer add `-Online` on Windows, `--online` on macOS and Linux.

## Settings and data

Photo Desk keeps its files in one folder:

- Windows: `%LOCALAPPDATA%\Photo Desk`
- macOS: `~/Library/Application Support/Photo Desk`
- Linux: `~/.local/share/Photo Desk`

In it are:

- `settings.json`: preferences and filter presets
- `reviews.json`: the review index for fast filtering
- `store`: what was read from the photos (details, keywords, the ratings and flags in the files)
  and their thumbnails, per photo folder, so a folder seen before is ready at once; at most 1 GB.
  It is safe to delete; both are then made again.
- `keywords.json`: keyword lists for the tree and the type-ahead
- `map-tiles`: map tiles, when street or satellite view is on

Photo Desk was called Photo viewer before version 2.0.0. At its first start on Windows
it takes over the folder `%LOCALAPPDATA%\Photo viewer` with everything in it.

Photo Desk has no accounts, analytics or update check; it goes online only for
map tiles, when street or satellite view is switched on. Details are in the
[privacy policy](https://norfila.com/apps/photo-desk/privacy/).

## Project structure

- `rust-viewer/`: the application (Rust, egui), with its texts in `lang/`
- `scripts/`: build, packaging and map-data scripts

## Third-party components

Bundled libraries, map data and their licenses are listed in
[rust-viewer/THIRD_PARTY_NOTICES.md](rust-viewer/THIRD_PARTY_NOTICES.md).

## License

Photo Desk's own code is licensed under the [MIT License](LICENSE).
The libraries bundled with the built app keep their own licenses. The HEIC
support in the Windows download includes x265, which is under GPLv2; see the
third-party notices for its source code.
