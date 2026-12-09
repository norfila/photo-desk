"""Cut the Tabler icon font down to the icons the app uses.

Usage:  python scripts/subset-icons.py <path to tabler-icons.ttf>

The full font (about 2 MB, 5,500 icons) comes from the npm package
@tabler/icons-webfont, file dist/fonts/tabler-icons.ttf; the version in use is
noted in rust-viewer/THIRD_PARTY_NOTICES.md. The icons kept are listed in
rust-viewer/assets/icons/icons.txt. The result, a few kilobytes, is written to
rust-viewer/assets/icons/tabler-icons-subset.ttf and compiled into the program.
Prints each icon's code point, which rust-viewer/src/icons.rs has to match.

Needs fontTools (pip install fonttools).
"""
import sys
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont

ICONS = Path(__file__).resolve().parent.parent / "rust-viewer" / "assets" / "icons"


def main() -> int:
    if len(sys.argv) != 2:
        print(__doc__)
        return 2
    wanted = [
        line.strip()
        for line in (ICONS / "icons.txt").read_text(encoding="utf-8").splitlines()
        if line.strip() and not line.startswith("#")
    ]
    font = TTFont(sys.argv[1])
    code_of = {name: code for code, name in font.getBestCmap().items()}
    missing = [name for name in wanted if name not in code_of]
    if missing:
        print("Not in this font:", ", ".join(missing))
        return 1
    options = subset.Options()
    options.layout_features = []  # no ligatures: icons are addressed by code point
    options.name_IDs = [0, 1, 2, 3, 4, 5, 6, 13, 14]  # keep the font's name, copyright and licence
    options.notdef_outline = False
    options.glyph_names = False
    options.hinting = False
    subsetter = subset.Subsetter(options)
    subsetter.populate(unicodes=[code_of[name] for name in wanted])
    subsetter.subset(font)
    target = ICONS / "tabler-icons-subset.ttf"
    font.save(target)
    for name in wanted:
        print(f"{name:20s} U+{code_of[name]:04X}")
    print(f"{len(wanted)} icons, {target.stat().st_size} bytes: {target}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
