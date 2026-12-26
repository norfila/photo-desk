"""Try the finished program as a user gets it, without anybody watching.

Usage:  python3 scripts/try-app.py PROGRAM FOLDER [--no-window]

The program opens the pictures that come with the source code, among them HEIC
and AVIF, and is asked about a RAW file that is none, which LibRaw has to answer.
Then it goes through all its views and draws each of them into a picture in
FOLDER, for somebody to look at. That needs a screen and OpenGL; --no-window
leaves it out. The settings of a Photo Desk on this computer stay as they are.
"""
import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

sys.dont_write_bytecode = True  # No __pycache__ among the scripts.
from package import check_reads_raw

ROOT = Path(__file__).resolve().parent.parent
SCREENSHOTS = sorted((ROOT / "docs" / "screenshots").glob("*.png"))
# Windows opens AVIF only with a codec that does not come with it.
PATCHES = [ROOT / "rust-viewer" / "tests" / "pictures" / name for name in ("patches.heic", "patches.avif")]
OPENED = SCREENSHOTS + (PATCHES[:1] if sys.platform == "win32" else PATCHES)


def main() -> None:
    parser = argparse.ArgumentParser(description="Try the finished program without anybody watching.")
    parser.add_argument("program")
    parser.add_argument("folder", type=Path)
    parser.add_argument("--no-window", action="store_true", help="only open pictures")
    options = parser.parse_args()
    program = shutil.which(options.program) or sys.exit(f"There is no program {options.program}.")
    program, folder = Path(program).resolve(), options.folder.resolve()
    folder.mkdir(parents=True, exist_ok=True)

    opened = asked(program, "--verify-codecs", folder, OPENED, "codecs.json", 120)
    print(f"It opened {len(opened)} pictures.")
    check_reads_raw(program)
    print("LibRaw is there and answers.")
    if options.no_window:
        return
    drawn = asked(program, "--verify", folder, SCREENSHOTS, "verification.json", 900)
    # An empty window looks the same in every view.
    pictures = {hashlib.sha256(path.read_bytes()).digest() for path in folder.glob("*.png")}
    if len(pictures) < len(drawn) / 2:
        sys.exit(f"The {len(drawn)} views gave only {len(pictures)} different pictures.")
    print(f"It drew {len(drawn)} views.")


def asked(program: Path, check: str, folder: Path, pictures: list, answers: str, seconds: int) -> list:
    """Lets the program do one of its own checks, and returns what it says about each part."""
    (folder / answers).unlink(missing_ok=True)
    with tempfile.TemporaryDirectory() as empty:
        environment = {**os.environ, "PHOTO_DESK_DATA_DIR": str(Path(empty) / "settings")}
        try:
            code = subprocess.run([program, check, folder, *pictures], cwd=empty, env=environment, timeout=seconds).returncode
        except subprocess.TimeoutExpired:
            code = f"nothing, it was still busy after {seconds} seconds"
    said = json.loads((folder / answers).read_text(encoding="utf-8")) if (folder / answers).is_file() else []
    failed = [part for part in said if part.get("ok") is not True]
    if code != 0 or failed or len(said) < len(pictures):
        for part in failed:
            print(json.dumps(part))
        sys.exit(f"{check} ended with {code}; {len(said)} answers, {len(failed)} of them bad.")
    return said


main()
