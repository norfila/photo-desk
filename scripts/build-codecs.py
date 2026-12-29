"""Build LibRaw, the decoder for camera RAW files, for macOS or Linux.

Usage:  python3 scripts/build-codecs.py [--archives FOLDER] [--output FOLDER] [--jobs N]

On Windows the library is ready made in rust-viewer/assets/codecs. Here it is
built from its makers' source code, in the same version and with the same parts
switched on: Sigma X3F and Raspberry Pi files, compressed floating-point DNG
(zlib, which every system has) and lossy DNG. Lossy DNG needs libjpeg-turbo,
which is built into the library. Nothing in the sources is changed.

The two archives are taken from FOLDER, or downloaded into build/codecs/archives
when they are not there. An archive whose checksum differs is refused.

The result is build/codecs/macos/libraw_r.dylib (Apple silicon and Intel in one
file) or build/codecs/linux/libraw_r.so (for the processor it is built on), with
the license texts beside it. Only the functions of LibRaw's C interface can be
seen from outside, so the JPEG functions inside never meet those of another
library in the same program.

Needs a C and C++ compiler (Xcode's command line tools, or build-essential), curl
for the download, and on Linux zlib1g-dev. The compilers can be named with CC and CXX.
"""
import argparse
import concurrent.futures
import hashlib
import os
import re
import shlex
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WORK = ROOT / "build" / "codecs"
MAC = sys.platform == "darwin"

LIBRAW = "0.22.2"
JPEG = "3.2.2"
ARCHIVES = {
    f"LibRaw-{LIBRAW}.tar.gz": (
        "https://www.libraw.org/data/LibRaw-0.22.2.tar.gz",
        "de86b035655accff8d4010f1a221fdf50d353cb7b1422ba26f14a0db92612cfa",
    ),
    f"libjpeg-turbo-{JPEG}.tar.gz": (
        "https://github.com/libjpeg-turbo/libjpeg-turbo/releases/download/3.2.2/libjpeg-turbo-3.2.2.tar.gz",
        "6d47c2b56790451c118a7a5d6a905c7a0f0ca51ba7adeaf5321f576d95ed385a",
    ),
}
# The lowest macOS the library runs on; the same as the app's (scripts/package.py).
MACOS = "13.0"
LIBRARY = "libraw_r.dylib" if MAC else "libraw_r.so"
# The parts that the library for Windows has too.
LIBRAW_PARTS = ["-DUSE_ZLIB", "-DUSE_JPEG", "-DUSE_X3FTOOLS", "-DUSE_6BY9RPI"]
# What CMake would find out about the compiler and write into libjpeg-turbo's
# headers. Its faster assembler parts are left out: they need another tool to
# build, give the same picture, and matter only for lossy DNG.
JPEG_SETTINGS = {
    "JPEG_LIB_VERSION": "80",
    "VERSION": JPEG,
    "LIBJPEG_TURBO_VERSION_NUMBER": "3002002",
    "COPYRIGHT_YEAR": "1991-2026",
    "C_ARITH_CODING_SUPPORTED": "1",
    "D_ARITH_CODING_SUPPORTED": "1",
    "BUILD": "Photo Desk",
    "HIDDEN": '__attribute__((visibility("hidden")))',
    "INLINE": "__inline__ __attribute__((always_inline))",
    "THREAD_LOCAL": "__thread",
    "CMAKE_PROJECT_NAME": "libjpeg-turbo",
    "SIZE_T": "8",
    "HAVE_BUILTIN_CTZL": "1",
    "SIMD_ARCHITECTURE": "NONE",
}
LICENSES = {
    f"LibRaw-{LIBRAW}": ["COPYRIGHT", "LICENSE.LGPL", "LICENSE.CDDL"],
    f"libjpeg-turbo-{JPEG}": ["LICENSE.md", "README.ijg"],
}


def main() -> int:
    if not MAC and not sys.platform.startswith("linux"):
        print("Nothing to build here: the libraries for Windows are in rust-viewer/assets/codecs.")
        return 0
    parser = argparse.ArgumentParser(description="Build LibRaw for macOS or Linux.")
    parser.add_argument("--archives", type=Path, default=WORK / "archives", help="where the two source archives are")
    parser.add_argument("--output", type=Path, default=WORK / ("macos" if MAC else "linux"))
    parser.add_argument("--jobs", type=int, default=os.cpu_count() or 2, help="how many files are compiled at once")
    options = parser.parse_args()

    sources = WORK / "sources"
    shutil.rmtree(sources, ignore_errors=True)
    sources.mkdir(parents=True)
    for name in ARCHIVES:
        subprocess.run(["tar", "-xzf", archive(name, options.archives), "-C", sources], check=True)
    raw, jpeg = sources / f"LibRaw-{LIBRAW}", sources / f"libjpeg-turbo-{JPEG}"
    settings = configure_jpeg(jpeg, sources / "jpeg-settings")

    built = [build(arch, raw, jpeg, settings, sources, options.jobs) for arch in (["arm64", "x86_64"] if MAC else [None])]
    options.output.mkdir(parents=True, exist_ok=True)
    library = options.output / LIBRARY
    library.unlink(missing_ok=True)
    if MAC:
        subprocess.run(["lipo", "-create", "-output", library, *built], check=True)
        # Joining spoils the signature; without one, Apple silicon refuses to load it.
        subprocess.run(["codesign", "--force", "--sign", "-", library], check=True, stderr=subprocess.DEVNULL)
    else:
        shutil.copyfile(built[0], library)
        library.chmod(0o755)
    for folder, names in LICENSES.items():
        target = options.output / "licenses" / folder
        target.mkdir(parents=True, exist_ok=True)
        for name in names:
            shutil.copyfile(sources / folder / name, target / name)
    check(library)
    shutil.rmtree(sources)
    print(f"LibRaw {LIBRAW} with libjpeg-turbo {JPEG}: {library} ({library.stat().st_size / 1e6:.1f} MB)")
    return 0


def archive(name: str, folder: Path) -> Path:
    """The source archive, downloaded if it is missing, and refused if it is not the one that was chosen."""
    address, expected = ARCHIVES[name]
    path = folder / name
    if not path.is_file():
        folder.mkdir(parents=True, exist_ok=True)
        print(f"Downloading {address}")
        partial = path.with_name(name + ".part")
        subprocess.run(["curl", "--fail", "--location", "--silent", "--show-error", "--proto", "=https", "--output", partial, address], check=True)
        partial.replace(path)
    found = hashlib.sha256(path.read_bytes()).hexdigest()
    if found != expected:
        sys.exit(f"{path} is not the expected archive: SHA-256 {found} instead of {expected}")
    return path


def configure_jpeg(jpeg: Path, target: Path) -> Path:
    """Write the headers that libjpeg-turbo's own build makes from its templates with CMake."""
    target.mkdir()
    for name in ("jconfig.h", "jconfigint.h", "jversion.h"):
        lines = []
        for line in (jpeg / "src" / f"{name}.in").read_text(encoding="utf-8").splitlines():
            switch = re.match(r"#cmakedefine (\w+)(.*)", line)
            if switch and switch.group(1) not in JPEG_SETTINGS:
                line = f"/* #undef {switch.group(1)} */"
            elif switch:
                line = f"#define {switch.group(1)}{switch.group(2)}"
            lines.append(re.sub(r"@(\w+)@", lambda found: JPEG_SETTINGS[found.group(1)], line))
        (target / name).write_text("\n".join(lines) + "\n", encoding="utf-8")
    return target


def listed(text: str, start: str, end: str, ending: str) -> list:
    """The source files a build file names between `start` and `end`."""
    part = text.split(start, 1)[1].split(end, 1)[0]
    return re.findall(r"[\w/.-]+" + re.escape(ending) + r"\b", part)


def build(arch, raw: Path, jpeg: Path, settings: Path, sources: Path, jobs: int) -> Path:
    """Compile and link the library for one processor."""
    cc, cxx = shlex.split(os.environ.get("CC", "cc")), shlex.split(os.environ.get("CXX", "c++"))
    objects = sources / f"objects-{arch or 'here'}"
    # No path of this computer in the library.
    common = ["-O3", "-fPIC", f"-ffile-prefix-map={sources}=."]
    system = ["-arch", arch, f"-mmacosx-version-min={MACOS}"] if MAC else []
    jobs_to_do = []
    for name in listed((jpeg / "CMakeLists.txt").read_text(encoding="utf-8"), "set(JPEG_SOURCES", ")", ".c") + ["src/jaricom.c", "src/jcarith.c", "src/jdarith.c"]:
        jobs_to_do.append((jpeg / name, [*cc, *system, *common, f"-I{settings}", f"-I{jpeg / 'src'}"]))
    for name in listed((raw / "Makefile.am").read_text(encoding="utf-8"), "lib_libraw_a_SOURCES =", "\n\n", ".cpp"):
        jobs_to_do.append((raw / name, [*cxx, *system, *common, "-std=c++11", "-pthread", "-w", *LIBRAW_PARTS, f"-I{raw}", f"-I{settings}", f"-I{jpeg / 'src'}"]))

    def compile_one(job):
        source, command = job
        target = objects / source.relative_to(sources).with_suffix(".o")
        target.parent.mkdir(parents=True, exist_ok=True)
        done = subprocess.run([*command, "-c", "-o", target, source], capture_output=True, text=True)
        if done.returncode:
            sys.stderr.write(done.stderr)
            raise SystemExit(f"{source.relative_to(sources)} could not be compiled")
        return target

    with concurrent.futures.ThreadPoolExecutor(jobs) as pool:
        compiled = list(pool.map(compile_one, jobs_to_do))
    library = objects / LIBRARY
    # Of all the functions inside, only LibRaw's C interface is offered.
    if MAC:
        link = ["-dynamiclib", "-install_name", f"@rpath/{LIBRARY}", "-Wl,-exported_symbol,_libraw_*", "-Wl,-dead_strip", "-Wl,-x"]
    else:
        names = objects / "exports.map"
        names.write_text("{ global: libraw_*; local: *; };\n", encoding="utf-8")
        link = ["-shared", f"-Wl,-soname,{LIBRARY}", f"-Wl,--version-script={names}", "-Wl,-z,relro,-z,now", "-Wl,--as-needed", "-Wl,--no-undefined", "-Wl,-s"]
    subprocess.run([*cxx, *system, *link, "-pthread", "-o", library, *compiled, "-lz", "-lm"], check=True)
    return library


def check(library: Path) -> None:
    """What a compiler does not notice: a missing processor, a needed library that only this computer has, a path of this computer."""
    said = lambda *command: subprocess.run(command, check=True, capture_output=True, text=True).stdout
    faults = []
    if MAC:
        if sorted(said("lipo", "-archs", library).split()) != ["arm64", "x86_64"]:
            faults.append("it is not for both kinds of Mac")
        needed = [line.split()[0] for line in said("otool", "-L", library).splitlines() if line.startswith("\t")]
        faults += [f"it needs {name}" for name in needed if not name.startswith(("/usr/lib/", "/System/", "@rpath/" + LIBRARY))]
        lowest = set(re.findall(r"minos (\S+)", said("otool", "-l", library)))
        if lowest != {MACOS}:
            faults.append(f"it is for macOS {', '.join(sorted(lowest))}")
        offered = re.findall(r" T (\S+)", said("nm", "-g", library))
    else:
        offered = re.findall(r" T (\S+)", said("nm", "-D", "--defined-only", library))
    if not offered or any(not name.lstrip("_").startswith("libraw_") for name in offered):
        faults.append("it offers other functions than LibRaw's")
    content = library.read_bytes()
    for folder in (ROOT, Path.home()):
        if str(folder).encode() in content:
            faults.append(f"it contains the path {folder}")
    if faults:
        library.unlink()
        sys.exit(f"{library.name} was built, but {'; '.join(faults)}.")


if __name__ == "__main__":
    sys.exit(main())
