"""Build what is offered for download on macOS and Linux.

Usage:  python3 scripts/package.py [--online] [--jobs N] [--trial FOLDER [--number N]]

On a Mac:  dist/photo-desk-<version>-macos-universal.dmg, for Apple silicon and Intel
On Linux:  dist/photo-desk-<version>-linux-x64.deb or -arm64.deb, for Ubuntu and Debian,
           for the processor it is built on; it runs on this version and newer ones

Run it on the system the file is for. The file for Windows comes from
scripts/build-rust.ps1.

Cargo works offline with the packages that are there; --online lets it download
what is missing. LibRaw is built first if it is not there (scripts/build-codecs.py).

--trial makes "Photo Desk Trial.app" in FOLDER instead, for this Mac's processor
only. To macOS it is another app, and it keeps its settings in FOLDER/settings,
so it touches nothing of an installed Photo Desk. With --number 2 it is "Photo Desk
Trial 2.app", an app of its own again beside the first one.

Needs Rust and a C and C++ compiler: Xcode's command line tools on a Mac, on Linux
build-essential, zlib1g-dev and curl. A Mac needs both of Rust's parts:
rustup target add aarch64-apple-darwin x86_64-apple-darwin
"""
import argparse
import hashlib
import json
import os
import platform
import plistlib
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
RUST = ROOT / "rust-viewer"
BUILD = ROOT / "build"
DIST = ROOT / "dist"
MAC = sys.platform == "darwin"

NAME = "Photo Desk"
PROGRAM = "photo-desk"
IDENTIFIER = "io.github.norfila.photo-desk"
HOMEPAGE = "https://github.com/norfila/photo-desk"
# The lowest macOS, which reads AVIF photos; the same in scripts/build-codecs.py.
MACOS = "13.0"
LIBRARY = "libraw_r.dylib" if MAC else "libraw_r.so"

# Why macOS asks for a permission when a photo folder lies in one of these places.
PLACES = ["Desktop", "Documents", "Downloads", "RemovableVolumes", "NetworkVolumes"]
REASON = {
    "en": "Photo Desk shows the photos in the folders you open.",
    "de": "Photo Desk zeigt die Fotos in den Ordnern, die Sie öffnen.",
}

# The names macOS has for the kinds of files the app opens, with their endings, and
# the endings it has no name for. All RAW kinds go by their common name, as in
# Preview: an exact one would take them away from Preview as soon as the app is there.
MAC_KINDS = {
    "public.camera-raw-image": "3fr arw cr2 cr3 crw dcr dng erf fff iiq mos mrw nef nrw orf pef raf raw rwl rw2 sr2 srf srw",
    "public.jpeg": "jpg jpeg jpe",
    "public.png": "png",
    "public.tiff": "tif tiff",
    "public.heic": "heic",
    "public.heif": "heif hif",
    "public.avif": "avif",
    "public.jpeg-2000": "j2k jp2 jpf jpx",
    "public.pbm": "pbm pgm ppm",
    "org.webmproject.webp": "webp",
    "com.compuserve.gif": "gif",
    "com.microsoft.bmp": "bmp dib",
    "com.microsoft.ico": "ico",
    "com.microsoft.dds": "dds",
    "com.adobe.photoshop-image": "psd",
    "com.truevision.tga-image": "tga",
    "": "bay cap dcs drf eip gpr jfif k25 kdc mdc mef obm pcx pnm ptx pxn qoi r3d rwz x3f",
}
# Linux goes by the kind of a file, not by its ending. These are the kinds it has
# a name for among those the app opens.
KINDS = """
image/jpeg image/png image/gif image/tiff image/webp image/bmp image/avif image/heif
image/vnd.microsoft.icon image/x-portable-pixmap image/x-portable-graymap
image/x-portable-bitmap image/x-portable-anymap image/vnd.zbrush.pcx image/x-tga image/qoi
image/jp2 image/jpx image/x-jp2-codestream image/x-dds image/vnd.adobe.photoshop
image/x-adobe-dng image/x-canon-cr2 image/x-canon-cr3 image/x-canon-crw
image/x-fuji-raf image/x-kodak-dcr image/x-kodak-k25 image/x-kodak-kdc image/x-minolta-mrw
image/x-nikon-nef image/x-nikon-nrw image/x-olympus-orf image/x-panasonic-rw
image/x-panasonic-rw2 image/x-pentax-pef image/x-sigma-x3f image/x-sony-arw image/x-sony-sr2
image/x-sony-srf
""".split()
# What the program loads or starts while it runs. Nothing warns when one is missing.
NEEDED = """
libx11-6 libx11-xcb1 libxcb1 libxcursor1 libxi6 libxkbcommon0 libxkbcommon-x11-0 libegl1 libgl1
libdbus-1-3 libcurl4t64|libcurl4 xdg-utils
libheif1 libheif-plugin-libde265 libheif-plugin-aomdec|libheif-plugin-dav1d
""".split()
# Dialogs come from the desktop, or from one of these two; dbus-send marks a photo
# in the file manager.
WANTED = ["xdg-desktop-portal", "zenity|kdialog", "dbus-bin"]

DESKTOP_ENTRY = f"""[Desktop Entry]
Type=Application
Name={NAME}
GenericName=Photo Viewer
GenericName[de]=Fotobetrachter
Comment=Browse, rate and sort photos
Comment[de]=Fotos ansehen, bewerten und sortieren
Exec={PROGRAM} %F
Icon={PROGRAM}
Terminal=false
StartupNotify=true
StartupWMClass={PROGRAM}
Categories=Graphics;Photography;Viewer;
MimeType={";".join(KINDS)};
"""
DESCRIPTION = """photo viewer for browsing and culling a shoot
 Photo Desk shows a folder's photos at once, also camera RAW and HEIC, and rates
 them the way Lightroom Classic does. Ratings, flags, keywords and positions are
 saved with the photos as Lightroom saves them; image data is never changed.
 .
 It works offline. Only the street and satellite maps come from the web, and only
 after they were switched on.
"""


def main() -> int:
    if not MAC and not sys.platform.startswith("linux"):
        sys.exit("This builds the files for macOS and Linux and has to run there; for Windows there is scripts/build-rust.ps1.")
    parser = argparse.ArgumentParser(description="Build what is offered for download on macOS and Linux.")
    parser.add_argument("--online", action="store_true", help="let Cargo download packages that are missing")
    parser.add_argument("--jobs", type=int, help="how many files are compiled at once")
    parser.add_argument("--trial", type=Path, metavar="FOLDER", help="make a trial app for this Mac in FOLDER")
    parser.add_argument("--number", type=int, metavar="N", help="a trial app that runs beside earlier ones")
    options = parser.parse_args()
    version = re.search(r'^version = "([^"]+)"', (RUST / "Cargo.toml").read_text(encoding="utf-8"), re.M).group(1)
    if options.trial and not MAC:
        sys.exit("The trial app is for a Mac; on Linux the program runs from any folder.")
    codecs = libraw(options.jobs)
    if options.trial:
        target = "aarch64-apple-darwin" if platform.machine() == "arm64" else "x86_64-apple-darwin"
        folder = options.trial.resolve()
        number = options.number or ""
        app = mac_app(folder, f"{NAME} Trial {number}".strip(), f"{IDENTIFIER}.trial{number}", version, codecs, [target], options, {"PHOTO_DESK_DATA_DIR": str(folder / "settings")})
        print(f"Trial app: {app}")
        return 0
    DIST.mkdir(exist_ok=True)
    file = for_mac(version, codecs, options) if MAC else for_linux(version, codecs, options)
    print(f"{file.relative_to(ROOT)} ({file.stat().st_size / 1e6:.1f} MB), SHA-256 {hashlib.sha256(file.read_bytes()).hexdigest()}")
    return 0


def run(*command, **more) -> None:
    subprocess.run([str(part) for part in command], check=True, **more)


def said(*command, **more) -> str:
    return subprocess.run([str(part) for part in command], check=True, capture_output=True, text=True, **more).stdout


def empty(folder: Path) -> Path:
    shutil.rmtree(folder, ignore_errors=True)
    folder.mkdir(parents=True)
    return folder


def libraw(jobs) -> Path:
    """The folder with LibRaw for this system, built if it is not there yet."""
    folder = BUILD / "codecs" / ("macos" if MAC else "linux")
    if not (folder / LIBRARY).is_file():
        run(sys.executable, ROOT / "scripts" / "build-codecs.py", *(["--jobs", jobs] if jobs else []))
    return folder


def cargo(*arguments, options) -> list:
    return ["cargo", *arguments, "--locked", *([] if options.online else ["--offline"]), "--manifest-path", RUST / "Cargo.toml"]


def programs(targets: list, options) -> list:
    """The program for each of the processors."""
    # Compilers write the paths of the sources into a program, and with them the
    # name of the user. The last of these that fits is taken.
    home = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo"))
    neutral = json.dumps([f"--remap-path-prefix={folder}={name}" for folder, name in [(Path.home(), "home"), (ROOT, PROGRAM), (home, "cargo")]])
    command = cargo("build", "--release", "--target-dir", BUILD / "rust", *(["--jobs", options.jobs] if options.jobs else []), options=options)
    for target in targets:
        command += ["--target", target, "--config", f"target.{target}.rustflags={neutral}"]
    run(*command, env={**os.environ, "MACOSX_DEPLOYMENT_TARGET": MACOS})
    return [BUILD / "rust" / target / "release" / PROGRAM for target in targets]


def licenses(folder: Path, codecs: Path, targets: list, options) -> None:
    """The license texts of everything in the package, in the folders the Windows download has too."""
    folder.mkdir(parents=True)
    shutil.copyfile(ROOT / "LICENSE", folder / "LICENSE.txt")
    shutil.copyfile(RUST / "THIRD_PARTY_NOTICES.md", folder / "THIRD_PARTY_NOTICES.md")
    shutil.copytree(codecs / "licenses", folder, dirs_exist_ok=True)
    (folder / "tabler-icons").mkdir()
    shutil.copyfile(RUST / "assets" / "icons" / "LICENSE", folder / "tabler-icons" / "LICENSE")
    rust = Path(said("rustc", "--print", "sysroot").strip()) / "share" / "doc" / "rust"
    (folder / "rust-standard-library").mkdir()
    shutil.copyfile(rust / "COPYRIGHT-library.html", folder / "rust-standard-library" / "COPYRIGHT-library.html")

    platforms = [part for target in targets for part in ("--filter-platform", target)]
    packages = json.loads(said(*cargo("metadata", "--format-version", "1", *platforms, options=options)))["packages"]
    chosen = [part for target in targets for part in ("--target", target)]
    tree = said(*cargo("tree", *chosen, "--edges", "normal,no-proc-macro", "--prefix", "none", "--format", "{p}", options=options))
    built_in = {" ".join(line.split()[:2]) for line in tree.splitlines() if line.strip()}
    inventory, missing = [], []
    for package in packages:
        name, version = package["name"], package["version"]
        if not package["source"] or f"{name} v{version}" not in built_in:
            continue
        inventory.append({key: package[key] for key in ("name", "version", "license", "repository")})
        source = Path(package["manifest_path"]).parent
        texts = [path for path in source.iterdir() if path.is_file() and re.match(r"(licen[cs]e|copying|notice|unlicense|copyright)([-_.]|$)", path.name, re.I)]
        texts += (source / "fonts").glob("*.txt")
        # A package without a text of its own: the one from its repository, or
        # the standard text where a package can be had under Apache-2.0.
        repository = (package["repository"] or "").rstrip("/").split("/")[-1]
        kept = ROOT / "scripts" / "license-texts" / f"{repository}.txt"
        if not any(re.match(r"(licen|copying)", path.name, re.I) for path in texts):
            if kept.is_file():
                texts.append(kept)
            elif "Apache-2.0" in (package["license"] or ""):
                texts.append(rust / "licenses" / "Apache-2.0.txt")
            else:
                missing.append(f"{name} {version} ({package['license']}, {package['repository']})")
        target = folder / f"rust-{name}-{version}"
        target.mkdir()
        for text in texts:
            shutil.copyfile(text, target / ("LICENSE.txt" if text == kept else text.name))
    if missing:
        sys.exit("There is no license text for:\n  " + "\n  ".join(missing))
    (folder / "cargo-dependencies.json").write_text(json.dumps(inventory, indent=2) + "\n", encoding="utf-8")


def check_kinds() -> None:
    """Whether the table above has every file ending the app opens, and no other."""
    source = (RUST / "src" / "library.rs").read_text(encoding="utf-8")
    lists = re.findall(r"pub const (?:RAW|OTHER)_EXTENSIONS: &\[&str\] = &\[(.*?)\];", source, re.S)
    opened = {ending for part in lists for ending in re.findall(r'"(\w+)"', part)}
    named = {ending for endings in MAC_KINDS.values() for ending in endings.split()}
    if opened != named:
        sys.exit(f"MAC_KINDS does not match the app's list of endings: {', '.join(sorted(opened ^ named))}")


def check_reads_raw(program: Path) -> None:
    """Whether the finished program can load LibRaw: asked about a file that is no
    photo, LibRaw itself has to answer. Outside the source folder, where the
    program would also find the library that was built there."""
    with tempfile.TemporaryDirectory() as folder:
        file = Path(folder) / "no-photo.dng"
        file.write_bytes(b"This is not a photo. " * 5000)
        subprocess.run([program, "--verify-codecs", folder, file], cwd=folder, timeout=60)
        answer = json.loads((Path(folder) / "codecs.json").read_text(encoding="utf-8"))[0]["error"]
    if "Unsupported file format" not in answer:
        sys.exit(f"The finished program cannot read RAW photos: {answer}")


def check_content(folder: Path) -> None:
    """No path of this computer in any of the files."""
    for path in folder.rglob("*"):
        if path.is_file() and not path.is_symlink():
            content = path.read_bytes()
            for place in (ROOT, Path.home()):
                if str(place).encode() in content:
                    sys.exit(f"{path} contains the path {place}")


# --- macOS ---------------------------------------------------------------------


def for_mac(version: str, codecs: Path, options) -> Path:
    image = BUILD / "package" / "image"
    app = mac_app(empty(image), NAME, IDENTIFIER, version, codecs, ["aarch64-apple-darwin", "x86_64-apple-darwin"], options)
    for part in (app / "Contents" / "MacOS" / PROGRAM, app / "Contents" / "Frameworks" / LIBRARY):
        if sorted(said("lipo", "-archs", part).split()) != ["arm64", "x86_64"]:
            sys.exit(f"{part.name} is not for both kinds of Mac.")
    check_content(app)
    (image / "Applications").symlink_to("/Applications")
    file = DIST / f"{PROGRAM}-{version}-macos-universal.dmg"
    hdiutil("create", "-volname", NAME, "-srcfolder", image, "-ov", "-format", "UDZO", file)
    # The app as a user gets it: out of the finished file.
    with tempfile.TemporaryDirectory() as folder:
        mounted = Path(folder) / "image"
        mounted.mkdir()
        hdiutil("attach", "-nobrowse", "-readonly", "-mountpoint", mounted, file)
        try:
            copied = Path(folder) / app.name
            run("ditto", mounted / app.name, copied)
        finally:
            hdiutil("detach", mounted)
        run("codesign", "--verify", "--deep", "--strict", copied)
        check_reads_raw(copied / "Contents" / "MacOS" / PROGRAM)
    return file


def hdiutil(*command) -> None:
    """Tries again when it fails: a disk is busy for a moment while other programs look at it."""
    for wait in (2, 5, 10, None):
        done = subprocess.run(["hdiutil", *(str(part) for part in command)], capture_output=True, text=True)
        if done.returncode == 0:
            return
        if wait is None:
            sys.exit(f"hdiutil {command[0]}: {done.stderr.strip()}")
        time.sleep(wait)


def mac_app(folder: Path, name: str, identifier: str, version: str, codecs: Path, targets: list, options, variables=None) -> Path:
    """The app in `folder`, signed without an Apple account."""
    check_kinds()
    built = programs(targets, options)
    app = folder / f"{name}.app"
    contents = empty(app) / "Contents"
    for part in ("MacOS", "Frameworks", "Resources/lang"):
        (contents / part).mkdir(parents=True)
    program, library = contents / "MacOS" / PROGRAM, contents / "Frameworks" / LIBRARY
    run("lipo", "-create", "-output", program, *built)
    shutil.copyfile(codecs / LIBRARY, library)
    library.chmod(0o755)
    # Everything that is no program lies in Resources, or the app cannot be signed.
    resources = contents / "Resources"
    shutil.copyfile(ROOT / "assets" / "photo-desk.icns", resources / "photo-desk.icns")
    for language in (RUST / "lang").glob("*.toml"):
        shutil.copyfile(language, resources / "lang" / language.name)
    licenses(resources / "licenses", codecs, targets, options)
    for language, reason in REASON.items():
        # With these folders, macOS shows its own dialogs in the user's language too.
        (resources / f"{language}.lproj").mkdir()
        (resources / f"{language}.lproj" / "InfoPlist.strings").write_bytes(plistlib.dumps({f"NS{place}FolderUsageDescription" if place[0] == "D" else f"NS{place}UsageDescription": reason for place in PLACES}))

    # "Alternate": the app is offered under "Open With", and takes no kind of file
    # away from the app that opens it today. An entry with names ignores endings.
    opens = {"CFBundleTypeRole": "Viewer", "LSHandlerRank": "Alternate"}
    information = {
        "CFBundleInfoDictionaryVersion": "6.0",
        "CFBundlePackageType": "APPL",
        "CFBundleExecutable": PROGRAM,
        "CFBundleIdentifier": identifier,
        "CFBundleName": name,
        "CFBundleDisplayName": name,
        "CFBundleShortVersionString": version,
        "CFBundleVersion": version,
        "CFBundleIconFile": "photo-desk",
        "CFBundleDevelopmentRegion": "en",
        "CFBundleLocalizations": list(REASON),
        "NSHumanReadableCopyright": re.search(r"Copyright .*", (ROOT / "LICENSE").read_text(encoding="utf-8")).group(),
        "LSApplicationCategoryType": "public.app-category.photography",
        "LSMinimumSystemVersion": MACOS,
        "NSHighResolutionCapable": True,
        # A MacBook with two graphics chips may stay with the frugal one.
        "NSSupportsAutomaticGraphicsSwitching": True,
        "CFBundleDocumentTypes": [
            {"CFBundleTypeName": "Photo", "LSItemContentTypes": [name for name in MAC_KINDS if name], **opens},
            {"CFBundleTypeName": "Photo", "CFBundleTypeExtensions": MAC_KINDS[""].split(), **opens},
            {"CFBundleTypeName": "Folder", "LSItemContentTypes": ["public.folder"], **opens},
        ],
        **plistlib.loads((resources / "en.lproj" / "InfoPlist.strings").read_bytes()),
        **({"LSEnvironment": variables} if variables else {}),
    }
    (contents / "Info.plist").write_bytes(plistlib.dumps(information, sort_keys=False))

    # Signed last, from the inside out. The hardened runtime loads only libraries
    # with the signature of an Apple account, unless the app says otherwise.
    with tempfile.NamedTemporaryFile(suffix=".plist") as entitlements:
        entitlements.write(plistlib.dumps({"com.apple.security.cs.disable-library-validation": True}))
        entitlements.flush()
        sign = ["codesign", "--force", "--sign", "-", "--options", "runtime"]
        run(*sign, library, stderr=subprocess.DEVNULL)
        run(*sign, "--entitlements", entitlements.name, app, stderr=subprocess.DEVNULL)
    run("codesign", "--verify", "--deep", "--strict", app)
    for part in (program, library):
        lowest = set(re.findall(r"minos (\S+)", said("otool", "-l", part)))
        if lowest != {MACOS}:
            sys.exit(f"{part.name} is for macOS {', '.join(sorted(lowest))}, not {MACOS}.")
        foreign = [line.split()[0] for line in said("otool", "-L", part).splitlines() if line.startswith("\t") and not line.strip().startswith(("/usr/lib/", "/System/", "@rpath/" + LIBRARY))]
        if foreign:
            sys.exit(f"{part.name} needs {', '.join(foreign)}, which other Macs do not have.")
    return app


# --- Linux ---------------------------------------------------------------------


def for_linux(version: str, codecs: Path, options) -> Path:
    machine = platform.machine()
    kinds = {"x86_64": ("amd64", "x64"), "aarch64": ("arm64", "arm64")}
    if machine not in kinds:
        sys.exit(f"There is no package for this kind of processor ({machine}).")
    architecture, label = kinds[machine]
    target = f"{machine}-unknown-linux-gnu"
    [program] = programs([target], options)
    tree = linux_tree(empty(BUILD / "package" / "deb"), program, codecs, [target], options)
    control(tree, version, architecture, linked_packages(tree))
    check_content(tree)
    file = DIST / f"{PROGRAM}-{version}-linux-{label}.deb"
    run("dpkg-deb", "--root-owner-group", "-Zxz", "--build", tree, file)
    # The program as a user gets it: out of the finished file.
    with tempfile.TemporaryDirectory() as folder:
        run("dpkg-deb", "--extract", file, folder)
        check_reads_raw(Path(folder) / "usr" / "lib" / PROGRAM / PROGRAM)
    return file


def linux_tree(tree: Path, program: Path, codecs: Path, targets: list, options) -> Path:
    """The files as they lie on the user's computer: the app in a folder of its own."""
    own = tree / "usr" / "lib" / PROGRAM
    for folder in (own / "codecs", own / "lang", tree / "usr" / "bin"):
        folder.mkdir(parents=True)
    shutil.copyfile(program, own / PROGRAM)
    shutil.copyfile(codecs / LIBRARY, own / "codecs" / LIBRARY)
    for language in (RUST / "lang").glob("*.toml"):
        shutil.copyfile(language, own / "lang" / language.name)
    licenses(own / "licenses", codecs, targets, options)
    (tree / "usr" / "bin" / PROGRAM).symlink_to(f"../lib/{PROGRAM}/{PROGRAM}")
    share = tree / "usr" / "share"
    entry = share / "applications" / f"{PROGRAM}.desktop"
    icon = share / "icons" / "hicolor" / "scalable" / "apps" / f"{PROGRAM}.svg"
    copyright = share / "doc" / PROGRAM / "copyright"
    for path in (entry, icon, copyright):
        path.parent.mkdir(parents=True)
    entry.write_text(DESKTOP_ENTRY, encoding="utf-8")
    shutil.copyfile(ROOT / "assets" / "photo-desk.svg", icon)
    copyright.write_text(f"{NAME}: {HOMEPAGE}\n\n{(ROOT / 'LICENSE').read_text(encoding='utf-8')}\nThe parts that come from others and their licenses: /usr/lib/{PROGRAM}/licenses\n", encoding="utf-8")
    # The rights do not depend on this computer's settings.
    for path in (tree, *tree.rglob("*")):
        if not path.is_symlink():
            path.chmod(0o755 if path.is_dir() or path.name == PROGRAM else 0o644)
    return tree


def linked_packages(tree: Path) -> list:
    """The packages with the libraries the program and LibRaw are linked to, each with the lowest version that will do."""
    own = tree / "usr" / "lib" / PROGRAM
    with tempfile.TemporaryDirectory() as folder:
        (Path(folder) / "debian").mkdir()
        (Path(folder) / "debian" / "control").write_text(f"Source: {PROGRAM}\n\nPackage: {PROGRAM}\nArchitecture: any\n", encoding="utf-8")
        answer = said("dpkg-shlibdeps", "-O", own / PROGRAM, own / "codecs" / LIBRARY, cwd=folder)
    return re.search(r"^shlibs:Depends=(.+)$", answer, re.M).group(1).split(", ")


def control(tree: Path, version: str, architecture: str, linked: list) -> None:
    """What the package manager has to know."""
    files = sorted(path for path in tree.rglob("*") if path.is_file() and not path.is_symlink())
    size = sum(path.stat().st_size for path in files) // 1024
    sums = "".join(f"{hashlib.md5(path.read_bytes()).hexdigest()}  {path.relative_to(tree)}\n" for path in files)
    listed = lambda names: ", ".join(name.replace("|", " | ") for name in names)
    folder = tree / "DEBIAN"
    folder.mkdir(mode=0o755)
    (folder / "md5sums").write_text(sums, encoding="utf-8")
    (folder / "control").write_text(
        f"Package: {PROGRAM}\n"
        f"Version: {version}\n"
        f"Architecture: {architecture}\n"
        "Maintainer: norfila <350883936+norfila@users.noreply.github.com>\n"
        f"Installed-Size: {size}\n"
        f"Depends: {listed(linked + NEEDED)}\n"
        f"Recommends: {listed(WANTED)}\n"
        "Section: graphics\n"
        "Priority: optional\n"
        f"Homepage: {HOMEPAGE}\n"
        f"Description: {DESCRIPTION}",
        encoding="utf-8",
    )
    for path in folder.iterdir():
        path.chmod(0o644)


if __name__ == "__main__":
    sys.exit(main())
