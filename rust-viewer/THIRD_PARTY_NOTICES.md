# Native component notices

The viewer's interface, scheduling, filtering, and application logic are Rust code.
The release contains native libraries and statically linked Rust dependencies.
Applicable license texts and the exact Cargo dependency inventory are in `licenses`.
Photo Desk's own code is under the MIT License (`LICENSE.txt`).

The downloads for Windows, macOS and Linux do not contain the same native libraries.

| Component | Purpose | In the download for | Upstream |
| --- | --- | --- | --- |
| Rust standard library | Native runtime support | all | https://www.rust-lang.org/ |
| egui / eframe | Native interface and GPU rendering | all | https://github.com/emilk/egui |
| image | Additional image formats and animation | all | https://github.com/image-rs/image |
| LibRaw | Camera RAW decoding | all | https://www.libraw.org/ |
| libjpeg-turbo | JPEG data inside RAW files, part of LibRaw | macOS, Linux | https://libjpeg-turbo.org/ |
| objc2 | macOS system API bindings | macOS | https://github.com/madsmtm/objc2 |
| windows-rs | Windows system API bindings | Windows | https://github.com/microsoft/windows-rs |
| libheif | HEIF and AVIF container decoding | Windows | https://github.com/strukturag/libheif |
| libde265 | HEVC decoding used by libheif | Windows | https://github.com/strukturag/libde265 |
| x265 | Optional codec dependency in the upstream libheif binary distribution | Windows | https://www.videolan.org/developers/x265.html |
| GCC runtime / winpthreads | Native libheif dependency support | Windows | https://gcc.gnu.org/ and https://www.mingw-w64.org/ |
| Microsoft Visual C++ runtime | Native LibRaw binary support | Windows | https://learn.microsoft.com/cpp/windows/redistributing-visual-cpp-files |

## Native libraries on macOS and Linux

LibRaw 0.22.2 is built from its makers' source code, unchanged, by
`scripts/build-codecs.py`. Photo Desk uses it under the GNU Lesser General Public
License 2.1; its makers also offer it under the CDDL 1.0. It is a library of its own
and can be replaced by another build of it: `Contents/Frameworks/libraw_r.dylib` in the
Mac app, `/usr/lib/photo-desk/codecs/libraw_r.so` on Linux. Source code:
https://www.libraw.org/data/LibRaw-0.22.2.tar.gz

LibRaw contains libjpeg-turbo 3.2.2 there. This software is based in part on the work
of the Independent JPEG Group. Source code:
https://github.com/libjpeg-turbo/libjpeg-turbo/releases/tag/3.2.2

Their license texts are in `licenses/LibRaw-0.22.2` and
`licenses/libjpeg-turbo-3.2.2`. HEIC and AVIF photos are read by macOS itself, and on
Linux by the libheif of the system; neither is part of the download.

## Native libraries on Windows

The HEIF libraries come from the pillow-heif 1.8.1 binary wheel, which its
authors distribute under GPLv2 because it includes x265. Source code:
libheif https://github.com/strukturag/libheif, libde265
https://github.com/strukturag/libde265, x265
https://github.com/Multicorewareinc/x265/tree/4.3 (details in
`licenses/pillow_heif-1.8.1/LICENSES_bundled.txt`).

The bundled LibRaw and libheif binaries were taken from the rawpy 0.28.0 and
pillow-heif 1.8.1 binary wheels and are used as native libraries only. Their license
and bundled-library notices are kept in `assets/codecs/licenses` and shipped under
`licenses/rawpy-*` and `licenses/pillow_heif-*`. Preserve the
license texts with redistributions and consult upstream license terms for changes or
further distribution of these components.

Windows Imaging Component, DirectWrite, Windows Shell, and other Windows system APIs
are supplied by the operating system, not bundled with the viewer.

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
a time, and keeps them in the folder `map-tiles` beside its settings for 30 days.

The optional satellite view shows Sentinel-2 cloudless 2024 by EOX IT Services GmbH
(https://s2maps.eu), which contains modified Copernicus Sentinel data 2024, licensed
under Creative Commons Attribution-NonCommercial-ShareAlike 4.0
(https://creativecommons.org/licenses/by-nc-sa/4.0/). The viewer shows this credit on
the map whenever satellite images are on, requests only the tiles in view (at most
level 15, the data's 10 m resolution) and caches them like the street tiles.
