# Photo Desk

A native Windows photo viewer written in Rust, for browsing a shoot quickly and
culling it the way Lightroom Classic does. Ratings and flags are saved with the
photos as Lightroom saves them; image data is never changed.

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

Besides the usual formats, the viewer reads HEIC/HEIF, JPEG 2000, PSD composites,
PCX, QOI and anything a Windows imaging codec provides. AVIF needs a Windows AV1
codec.

## Install

Download `photo-desk-<version>-windows-x64.zip` from the
[latest release](https://github.com/norfila/photo-desk/releases/latest), extract it
completely and open **Photo Desk\Photo Desk.exe**. Keep the executable, the `codecs`
and `licenses` folders and the runtime DLLs together when you move it. You can also
build it from source (below).

Runs on 64-bit Windows 10 and 11. The build is unsigned, so Windows may warn the
first time, and it has no automatic updater. To open photos by double-click in
Explorer, use **File → Preferences… → System → Set up double-click opening…**.

## Build from source

Requirements: 64-bit Windows 10/11, Rust stable with the Microsoft (MSVC) toolchain
and its C++ build tools, and a Windows resource compiler (`rc.exe` or Zig).
Dependency versions are pinned in `rust-viewer\Cargo.lock`.

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\build-rust.ps1 -Test -Package
```

The build is offline by default and uses the local Cargo cache; add `-Online` for the
first dependency download on a new machine. It stages the portable folder in
`dist\Photo Desk` and, with `-Package`, creates `dist\photo-desk-<version>-windows-x64.zip`.
`build.cmd` builds and packages from a development terminal.

The native codec DLLs (LibRaw, libheif) and their license texts come from
`rust-viewer\assets\codecs`. More
build details, including a plain `cargo build`, are in the
[Rust build notes](rust-viewer/README.md).

## Settings and data

- Preferences and filter presets: `%LOCALAPPDATA%\Photo Desk\settings.json`
- Review index for fast filtering: `%LOCALAPPDATA%\Photo Desk\reviews.json`
- What was read from the photos (details, keywords, the ratings and flags in the files) and their
  thumbnails, per photo folder, so a folder seen before is ready at once:
  `%LOCALAPPDATA%\Photo Desk\store`, at most 1 GB. It is safe to delete; both are then made again.
- Keyword lists for the tree and the type-ahead: `%LOCALAPPDATA%\Photo Desk\keywords.json`
- Map tiles, when street or satellite view is on: `%LOCALAPPDATA%\Photo Desk\map-tiles`

Photo Desk was called Photo viewer before version 2.0.0. At its first start it takes
over the folder `%LOCALAPPDATA%\Photo viewer` with everything in it.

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
support includes x265, which is under GPLv2; see the third-party notices for
its source code.
