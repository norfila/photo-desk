# Native component notices

The viewer's interface, scheduling, filtering, and application logic are Rust code.
The release contains native libraries and statically linked Rust dependencies.
Applicable license texts and the exact Cargo dependency inventory are in `licenses`.
Photo viewer's own code is under the MIT License (`LICENSE.txt`).

The HEIF libraries come from the pillow-heif 1.8.1 binary wheel, which its
authors distribute under GPLv2 because it includes x265. Source code:
libheif https://github.com/strukturag/libheif, libde265
https://github.com/strukturag/libde265, x265
https://github.com/Multicorewareinc/x265/tree/4.3 (details in
`licenses/pillow_heif-1.8.1/LICENSES_bundled.txt`).

| Component | Purpose | Upstream |
| --- | --- | --- |
| Rust standard library | Native runtime support | https://www.rust-lang.org/ |
| egui / eframe | Native interface and GPU rendering | https://github.com/emilk/egui |
| image | Additional image formats and animation | https://github.com/image-rs/image |
| windows-rs | Windows system API bindings | https://github.com/microsoft/windows-rs |
| LibRaw | Camera RAW decoding | https://www.libraw.org/ |
| libheif | HEIF and AVIF container decoding | https://github.com/strukturag/libheif |
| libde265 | HEVC decoding used by libheif | https://github.com/strukturag/libde265 |
| x265 | Optional codec dependency in the upstream libheif binary distribution | https://www.videolan.org/developers/x265.html |
| GCC runtime / winpthreads | Native libheif dependency support | https://gcc.gnu.org/ and https://www.mingw-w64.org/ |
| Microsoft Visual C++ runtime | Native LibRaw binary support | https://learn.microsoft.com/cpp/windows/redistributing-visual-cpp-files |

## Icons

The interface icons are Tabler Icons 3.56.0 (https://tabler.io/icons, MIT License,
Copyright (c) 2020-2026 Paweł Kuna). Only the icons the viewer shows are built in:
`scripts/subset-icons.py` cuts the ones named in `assets/icons/icons.txt` out of the
Tabler icon font. The licence text is in `assets/icons/LICENSE` and ships under
`licenses/tabler-icons`.

## Map data

The built-in world map is made with Natural Earth country outlines
(https://www.naturalearthdata.com/, public domain), packed into
`assets/map/world.bin` by `scripts/build-world-map.py`.

The optional street map shows tiles from OpenStreetMap
(https://www.openstreetmap.org/). Map data © OpenStreetMap contributors, available
under the Open Database License (https://www.openstreetmap.org/copyright). The
viewer shows this credit on the map whenever street tiles are on, and follows the
OpenStreetMap tile usage policy: it requests only the tiles in view, at most two at
a time, and keeps them in `%LOCALAPPDATA%\Photo viewer\map-tiles` for 30 days.

The optional satellite view shows Sentinel-2 cloudless 2024 by EOX IT Services GmbH
(https://s2maps.eu), which contains modified Copernicus Sentinel data 2024, licensed
under Creative Commons Attribution-NonCommercial-ShareAlike 4.0
(https://creativecommons.org/licenses/by-nc-sa/4.0/). The viewer shows this credit on
the map whenever satellite images are on, requests only the tiles in view (at most
level 15, the data's 10 m resolution) and caches them like the street tiles.

Windows Imaging Component, DirectWrite, Windows Shell, and other Windows system APIs
are supplied by the operating system, not bundled with the viewer.

The bundled LibRaw and libheif binaries were taken from the rawpy 0.28.0 and
pillow-heif 1.8.1 binary wheels and are used as native libraries only. Their license
and bundled-library notices are kept in `assets/codecs/licenses` and shipped under
`licenses/rawpy-*` and `licenses/pillow_heif-*`. Preserve the
license texts with redistributions and consult upstream license terms for changes or
further distribution of these components.
