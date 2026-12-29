# Changelog

What changes from one version of Photo Desk to the next. Versions follow
[Semantic Versioning](https://semver.org/).

## [Unreleased]

### Fixed

- A long file name under a thumbnail ends inside its tile, in the filmstrip and in
  the grid; before, it could run into the next one. Larger tiles show more of the
  name, and pointing at a shortened one shows all of it.
- Windows with Microsoft's HEIF extension: HEIC photos that have a colour profile,
  or say that they are in sRGB, are shown in their right colours; before, many of
  them looked too dull. Kept thumbnails are made again once.
- Windows: WebP pictures with a colour profile are shown in their right colours;
  before, the profile was ignored.

## [2.1.0] - 2026-12-27

### Added

- Photo Desk for macOS (13 or newer, Apple silicon and Intel) and for Linux
  (Ubuntu 24.04, Debian 13 or newer, x64 and ARM). It does the same there as on
  Windows, except for a second window. On a Mac the menus are at the top of the
  screen; on Linux the menus and the window's buttons share the top row, so the
  window needs no title bar.
- An installer for Windows, for one user account and without an administrator. The
  zip is still there, now with `portable` in its name; both use the same settings.
  Removing the app also takes back its entries under "Open with" in Explorer.
- The environment variable `PHOTO_DESK_DATA_DIR` names another folder for the
  settings, for instance to try something out.

### Changed

- The folder tree and the keyword tree are calmer: the arrow that opens an entry
  is at the right edge, one thin line shows each level, and the shown folder and
  what is in it are one block.

### Fixed

- Online map tiles are deleted after 30 days, as the map's note says;
  before, they stayed until the folder was deleted.
- The line that names the source of a map can always be read in full, as the
  maps' licenses ask. On a narrow map the number of photos lay over it, and
  its beginning was cut off. The number now stands above it, and a long line
  takes as many lines as it needs.

## [2.0.0] - 2026-12-14

The first published release: a native Windows app in Rust that replaces the
earlier Python version, now under the name Photo Desk.

### Added

- Culling as in Lightroom Classic: 0–5 stars, pick and reject flags, the same
  keys. Ratings and flags are saved as XMP in the file or in a sidecar that
  Lightroom reads; image data is never changed.
- Folder tree, thumbnail grid and filmstrip. Camera JPEGs show their built-in
  preview at once, and a folder seen before opens with its thumbnails ready.
- Camera RAW, HEIC/HEIF, JPEG 2000, PSD, PCX, QOI and every format a Windows
  imaging codec provides.
- Filters on any metadata field, with a search bar that suggests fields and
  values, and saved presets.
- Compare view with linked zoom.
- Statistics: charts for cameras, lenses, focal length (also as 35 mm
  equivalent), exposure and time, with your own groups and steps, and grids of
  years, weeks and days.
- Keywords in a tree you regroup by dragging, stored where Lightroom and
  digiKam read them.
- A map that works offline; street and satellite maps only after you switch
  them on. The route between the photos shows which way it runs.
- A location editor in a window of its own: place photos by dragging or by
  pasting coordinates. Nothing is written to the files before you press Apply.
- Positions from nearby photos: a photo without a position can take the one
  of a photo from the same camera taken a few minutes earlier or later, shown
  with the photo it comes from.
- Information panel with histogram or color wheel, an info overlay on **I**,
  light and dark mode, English and German, editable keyboard shortcuts.

### Changed

- The app was called Photo viewer. At its first start Photo Desk takes over
  the folder `%LOCALAPPDATA%\Photo viewer` with your settings, the review
  index and the photo store. If double-click opening in Explorer was set up
  for the old program, it is moved to Photo Desk on that start too.

[2.1.0]: https://github.com/norfila/photo-desk/releases/tag/v2.1.0
[2.0.0]: https://github.com/norfila/photo-desk/releases/tag/v2.0.0
