use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=../assets/photo-viewer.ico");
    println!("cargo:rerun-if-changed=assets/viewer.manifest");
    println!("cargo:rerun-if-env-changed=PHOTO_VIEWER_ZIG");
    copy_languages();
    if !env::var("TARGET").unwrap_or_default().contains("windows") {
        return;
    }
    let project = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let icon = project
        .join("../assets/photo-viewer.ico")
        .canonicalize()
        .expect("viewer icon");
    let manifest = project
        .join("assets/viewer.manifest")
        .canonicalize()
        .expect("viewer manifest");
    let version = env::var("CARGO_PKG_VERSION").unwrap();
    let version_parts: Vec<_> = version.split('.').collect();
    let number = format!(
        "{},{},{},0",
        version_parts[0], version_parts[1], version_parts[2]
    );
    let rc = out.join("viewer.rc");
    fs::write(
        &rc,
        format!(
            r#"
1 ICON "{}"
1 24 "{}"
1 VERSIONINFO
FILEVERSION {}
PRODUCTVERSION {}
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "FileDescription", "Photo viewer\0"
      VALUE "FileVersion", "{}\0"
      VALUE "InternalName", "photo-viewer\0"
      VALUE "OriginalFilename", "Photo viewer.exe\0"
      VALUE "ProductName", "Photo viewer\0"
      VALUE "ProductVersion", "{}\0"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#,
            rc_path(&icon),
            rc_path(&manifest),
            number,
            number,
            version,
            version
        ),
    )
    .unwrap();

    let msvc = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default() == "msvc";
    let resource = out.join(if msvc { "viewer.res" } else { "viewer.o" });
    let local_zig = project.join("../.benchmark-toolchains/zig-x86_64-windows-0.17.1/zig.exe");
    let zig = env::var_os("PHOTO_VIEWER_ZIG")
        .map(PathBuf::from)
        .or_else(|| local_zig.exists().then_some(local_zig));
    let status = if let Some(zig) = &zig {
        let mut command = Command::new(zig);
        command.arg("rc").arg("/:auto-includes").arg("none");
        if !msvc {
            command
                .arg("/:output-format")
                .arg("coff")
                .arg("/:target")
                .arg("X64");
        }
        command.arg("/fo").arg(&resource).arg(&rc).status()
    } else if msvc {
        Command::new("rc.exe")
            .arg("/nologo")
            .arg("/fo")
            .arg(&resource)
            .arg(&rc)
            .status()
    } else {
        Command::new("windres.exe")
            .arg("-i")
            .arg(&rc)
            .arg("-O")
            .arg("coff")
            .arg("-o")
            .arg(&resource)
            .status()
    }
    .expect("A Windows resource compiler is required: Zig, rc.exe, or windres.exe");
    assert!(
        status.success(),
        "Windows icon/manifest resource compilation failed"
    );
    println!("cargo:rustc-link-arg={}", resource.display());
    if !msvc {
        if let Some(zig) = &zig {
            // The standalone Rust GNU distribution omits shlwapi's MinGW import
            // library. eframe's browser helper uses its Windows URL parser.
            let definition = zig
                .parent()
                .unwrap()
                .join("lib/libc/mingw/lib-common/shlwapi.def");
            if definition.exists() {
                let status = Command::new(zig)
                    .arg("dlltool")
                    .arg("-d")
                    .arg(&definition)
                    .arg("-l")
                    .arg(out.join("libshlwapi.a"))
                    .arg("-D")
                    .arg("shlwapi.dll")
                    .arg("-m")
                    .arg("i386:x86-64")
                    .status()
                    .expect("Generate Windows Shell import library");
                assert!(
                    status.success(),
                    "Windows Shell import-library generation failed"
                );
                println!("cargo:rustc-link-search=native={}", out.display());
            }
        }
    }
}

fn rc_path(path: &Path) -> String {
    path.to_string_lossy()
        .trim_start_matches(r"\\?\")
        .replace('\\', "\\\\")
}

/// Copy lang/*.toml beside the program that cargo builds. The program reads
/// its language files from there, and a file there overrides the English
/// built in, so an old copy would show old texts. (scripts/build-rust.ps1
/// copies them into the release folder in the same way.)
fn copy_languages() {
    let source = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("lang");
    println!("cargo:rerun-if-changed=lang");
    // OUT_DIR lies in <profile>/build/, one or two folders down depending
    // on the version of Cargo; the program is built into <profile>.
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let Some(profile) = out.ancestors().find(|dir| dir.file_name().is_some_and(|name| name == "build")).and_then(Path::parent) else {
        return;
    };
    let Ok(entries) = fs::read_dir(&source) else {
        return;
    };
    let target = profile.join("lang");
    if fs::create_dir_all(&target).is_err() {
        return;
    }
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|extension| extension == "toml") {
            let _ = fs::copy(&path, target.join(entry.file_name()));
        }
    }
}
