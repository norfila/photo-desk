"""Pack Natural Earth country outlines into the viewer's built-in world map.

Input: ne_50m_admin_0_countries.geojson from
https://github.com/nvkelso/natural-earth-vector (public domain).
Output: rust-viewer/assets/map/world.bin, embedded in the executable.

Format (little endian): b"PVW1", u32 ring count, then per ring a u32 point
count followed by that many (i16 longitude, i16 latitude) pairs, each in
units of 180/32767 degrees. Rings are polygon outlines (outer boundaries and
holes); the viewer fills them even-odd and draws them as borders.

Usage: python -I scripts/build-world-map.py <geojson> <world.bin>
"""
import json
import struct
import sys

SCALE = 32767 / 180.0


def rings(geometry):
    if geometry["type"] == "Polygon":
        yield from geometry["coordinates"]
    elif geometry["type"] == "MultiPolygon":
        for polygon in geometry["coordinates"]:
            yield from polygon


def quantize(ring):
    points = []
    for lon, lat, *_ in ring:
        point = (round(lon * SCALE), round(lat * SCALE))
        if not points or points[-1] != point:
            points.append(point)
    if len(points) > 1 and points[0] == points[-1]:
        points.pop()
    return points


def main(source, target):
    with open(source, encoding="utf-8") as handle:
        features = json.load(handle)["features"]
    packed = []
    for feature in features:
        for ring in rings(feature["geometry"]):
            points = quantize(ring)
            if len(points) >= 3:
                packed.append(points)
    with open(target, "wb") as out:
        out.write(b"PVW1")
        out.write(struct.pack("<I", len(packed)))
        for points in packed:
            out.write(struct.pack("<I", len(points)))
            out.write(b"".join(struct.pack("<hh", x, y) for x, y in points))
    total = sum(len(p) for p in packed)
    print(f"{len(packed)} rings, {total} points -> {target}")


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
