"""Development-only codec QA; the shipped application does not use Python."""
from pathlib import Path
import hashlib
import json
import struct
import subprocess
import sys

from PIL import Image, ImageCms, ImageOps
import numpy as np

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "artifacts" / "rust-codecs"
OUT.mkdir(parents=True, exist_ok=True)
PROBE = ROOT / "rust-viewer/target/release/rust-decode-probe.exe"


def run(path, *options):
    completed = subprocess.run([str(PROBE), *options, str(path)], capture_output=True, text=True, check=True)
    return json.loads(completed.stdout.splitlines()[-1])


checks = []
source = Image.new("RGB", (120, 80))
source.paste((245, 25, 20), (0, 0, 60, 40))
source.paste((25, 240, 20), (60, 0, 120, 40))
source.paste((20, 25, 245), (0, 40, 60, 80))
source.paste((230, 220, 30), (60, 40, 120, 80))
for orientation in range(1, 9):
    exif = Image.Exif()
    exif[274] = orientation
    exif[271] = "Canon"
    exif[272] = "EOS R5"
    exif[42036] = "RF 50mm F1.8 STM"
    exif[33434] = 1 / 250
    exif[33437] = 2.8
    exif[34855] = 400
    path = OUT / f"orientation-{orientation}.jpg"
    source.save(path, quality=95, exif=exif)
    png = OUT / f"orientation-{orientation}-decoded.png"
    result = run(path, "--full", "--png", str(png))
    expected = np.array(ImageOps.exif_transpose(Image.open(path)).convert("RGBA"), dtype=np.int16)
    actual = np.array(Image.open(png), dtype=np.int16)
    delta = np.abs(expected - actual)
    assert expected.shape == actual.shape
    assert float(delta.mean()) < 2, (orientation, delta.mean())
    assert result["metadata"]["camera"] == "Canon EOS R5"
    assert result["metadata"]["iso"] == "400"
    checks.append({"check": f"EXIF orientation {orientation}", "mean_channel_difference": float(delta.mean()), "passed": True})

icc = Path(r"C:\Windows\System32\spool\drivers\color\AdobeRGB1998.icc")
if icc.exists():
    path = OUT / "adobe-rgb.jpg"
    source.save(path, quality=98, icc_profile=icc.read_bytes())
    png = OUT / "adobe-rgb-decoded.png"
    result = run(path, "--full", "--png", str(png))
    expected = ImageCms.profileToProfile(Image.open(path), str(icc), ImageCms.createProfile("sRGB"), outputMode="RGBA")
    delta = np.abs(np.array(expected, dtype=np.int16) - np.array(Image.open(png), dtype=np.int16))
    assert "ICC converted" in result["metadata"]["color_space"], result
    assert float(delta.mean()) < 3, delta.mean()
    checks.append({"check": "Adobe RGB ICC to sRGB", "mean_channel_difference": float(delta.mean()), "passed": True})

for suffix in ("gif", "webp", "png"):
    path = OUT / f"animated.{suffix}"
    Image.new("RGB", (40, 20), "red").save(path, save_all=True, append_images=[Image.new("RGB", (40, 20), "blue")], duration=[80, 120], loop=0)
    result = run(path)
    assert result["frames"] == 2, result
    checks.append({"check": f"Animated {suffix.upper()}", "passed": True})

path = OUT / "gray16.tiff"
Image.fromarray(np.array([[0, 16384, 32768, 65535]], dtype=np.uint16)).save(path)
png = OUT / "gray16-decoded.png"
run(path, "--full", "--png", str(png))
values = list(Image.open(png).convert("RGB").get_flattened_data())
assert [v[0] for v in values] == [0, 64, 128, 255], values
checks.append({"check": "16-bit grayscale TIFF", "passed": True})

path = OUT / "composite.psd"
header = b"8BPS" + struct.pack(">H6xHIIHH", 1, 3, source.height, source.width, 8, 3)
path.write_bytes(header + struct.pack(">IIIH", 0, 0, 0, 0) + b"".join(source.getchannel(c).tobytes() for c in "RGB"))
png = OUT / "composite-decoded.png"
run(path, "--full", "--png", str(png))
assert np.array_equal(np.asarray(Image.open(png).convert("RGB")), np.asarray(source))
checks.append({"check": "Photoshop merged RGB composite", "passed": True})
path = OUT / "sample.pcx"
source.save(path)
png = OUT / "pcx-decoded.png"
run(path, "--full", "--png", str(png))
assert np.array_equal(np.asarray(Image.open(png).convert("RGB")), np.asarray(source))
checks.append({"check": "PCX RGB", "passed": True})

if icc.exists():
    profile = icc.read_bytes()
    resource = b"8BIM" + struct.pack(">H", 1039) + b"\0\0" + struct.pack(">I", len(profile)) + profile + (b"\0" if len(profile) % 2 else b"")
    path = OUT / "adobe-composite.psd"
    path.write_bytes(header + struct.pack(">II", 0, len(resource)) + resource + struct.pack(">IH", 0, 0) + b"".join(source.getchannel(c).tobytes() for c in "RGB"))
    png = OUT / "adobe-composite-decoded.png"
    result = run(path, "--full", "--png", str(png))
    expected = ImageCms.profileToProfile(source, str(icc), ImageCms.createProfile("sRGB"), outputMode="RGBA")
    delta = np.abs(np.asarray(expected, dtype=np.int16) - np.asarray(Image.open(png), dtype=np.int16))
    assert "ICC converted" in result["metadata"]["color_space"]
    assert float(delta.mean()) < 3
    checks.append({"check": "Photoshop Adobe RGB ICC to sRGB", "mean_channel_difference": float(delta.mean()), "passed": True})

    path = OUT / "adobe-rgb.jp2"
    source.save(path, format="JPEG2000")
    data = path.read_bytes()
    at = 0
    while at + 8 < len(data):
        length, kind = struct.unpack_from(">I4s", data, at)
        if kind == b"jp2h":
            child = at + 8
            while child + 8 < at + length:
                child_length, child_kind = struct.unpack_from(">I4s", data, child)
                if child_kind == b"colr":
                    colr = struct.pack(">I4sBBB", len(profile) + 11, b"colr", 2, 0, 0) + profile
                    inner = data[at + 8:child] + colr + data[child + child_length:at + length]
                    data = data[:at] + struct.pack(">I4s", len(inner) + 8, b"jp2h") + inner + data[at + length:]
                    break
                child += child_length
            break
        at += length
    path.write_bytes(data)
    png = OUT / "adobe-jp2-decoded.png"
    result = run(path, "--full", "--png", str(png))
    delta = np.abs(np.asarray(expected, dtype=np.int16) - np.asarray(Image.open(png), dtype=np.int16))
    assert "ICC converted" in result["metadata"]["color_space"]
    assert float(delta.mean()) < 3
    checks.append({"check": "JPEG2000 Adobe RGB ICC to sRGB", "mean_channel_difference": float(delta.mean()), "passed": True})

path = ROOT / "tests/local-fixtures/iss030e122639.NEF"
if path.exists():
    digest = hashlib.sha256(path.read_bytes()).hexdigest()
    preview = run(path)
    full = run(path, "--full")
    assert preview["preview"] and not full["preview"]
    assert preview["original_size"] == full["original_size"]
    assert hashlib.sha256(path.read_bytes()).hexdigest() == digest
    data = bytearray(path.read_bytes())
    endian = "<" if data[:2] == b"II" else ">"
    ifd = struct.unpack_from(endian + "I", data, 4)[0]
    count = struct.unpack_from(endian + "H", data, ifd)[0]
    for index in range(count):
        position = ifd + 2 + 12 * index
        tag, kind, length = struct.unpack_from(endian + "HHI", data, position)
        if tag == 274 and kind == 3 and length == 1:
            struct.pack_into(endian + "H", data, position + 8, 6)
            portrait = OUT / "portrait.NEF"
            portrait.write_bytes(data)
            portrait_preview = run(portrait)
            portrait_full = run(portrait, "--full")
            assert portrait_preview["original_size"] == portrait_full["original_size"] == full["original_size"][::-1]
            assert portrait_preview["width"] < portrait_preview["height"]
            assert portrait_full["width"] < portrait_full["height"]
            break
    checks.append({"check": "Real Nikon NEF embedded/full/portrait/read-only", "preview_ms": preview["elapsed_ms"], "full_ms": full["elapsed_ms"], "passed": True})

results = {"checks": checks, "passed": len(checks)}
(OUT / "verification.json").write_text(json.dumps(results, indent=2), encoding="utf-8")
print(json.dumps(results, indent=2))
