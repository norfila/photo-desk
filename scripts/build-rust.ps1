param(
    [switch]$SkipBuild,
    [switch]$Package,
    [switch]$Test,
    [switch]$Online,
    [string]$OutputDirectory = ''
)
$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
$rustProject = Join-Path $projectRoot 'rust-viewer'
$taskTools = Join-Path $projectRoot '.benchmark-toolchains'
# Rust comes from the installed toolchain (rustup) and must target the Microsoft
# linker: the window toolkit's Windows bindings do not build with the GNU one.
$cargo = (Get-Command cargo.exe -ErrorAction Stop).Source
$rustHost = (& (Get-Command rustc.exe -ErrorAction Stop).Source -vV | Select-String '^host: (.+)$').Matches[0].Groups[1].Value
if ($rustHost -notlike '*-pc-windows-msvc') {
    throw "Photo Desk needs the Microsoft (MSVC) Rust toolchain; the active one is '$rustHost'. Run: rustup default stable-x86_64-pc-windows-msvc"
}
# Packages come from the project's own cache when it is there, so an offline
# build does not depend on what happens to be in the user's Cargo cache.
$localCargoHome = Join-Path $taskTools 'cargo-home'
if (Test-Path -LiteralPath $localCargoHome) { $env:CARGO_HOME = $localCargoHome }
$env:ZIG_GLOBAL_CACHE_DIR = Join-Path $taskTools 'zig-cache'
$env:ZIG_LOCAL_CACHE_DIR = Join-Path $taskTools 'zig-local-cache'
if (Test-Path -LiteralPath (Join-Path $taskTools 'zig-x86_64-windows-0.17.1\zig.exe')) {
    $env:PHOTO_DESK_ZIG = Join-Path $taskTools 'zig-x86_64-windows-0.17.1\zig.exe'
}
$manifest = Join-Path $rustProject 'Cargo.toml'
$target = Join-Path $projectRoot 'build\rust'
# Cargo reads rust-viewer\.cargo\config.toml by itself only when run from that folder.
$cargoArgs = @('--manifest-path', $manifest, '--target-dir', $target, '--locked', '--config', (Join-Path $rustProject '.cargo\config.toml'))
# The compiler writes source paths into the program (for error messages). Write
# short neutral names instead of this computer's folders, which include the
# Windows user name. The last matching prefix wins, so the cache comes after the
# project that may hold it. Cargo adds these to the flags in config.toml.
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
$remap = @("$projectRoot=photo-desk", "$cargoHome=cargo") | ForEach-Object { "'--remap-path-prefix=$_'" }
$cargoArgs += @('--config', ("target.$rustHost.rustflags=[" + ($remap -join ', ') + ']'))
if ($Online) { $env:CARGO_NET_OFFLINE = 'false' }
else { $env:CARGO_NET_OFFLINE = 'true'; $cargoArgs += '--offline' }

# Native codec libraries (LibRaw, libheif and their runtimes) with their license
# texts. Keep the names of dependent DLLs because libheif's import table contains them.
$codecAssets = Join-Path $rustProject 'assets\codecs'
if (-not (Test-Path -LiteralPath (Join-Path $codecAssets 'raw_r.dll'))) { throw "Codec libraries missing: $codecAssets" }
if (-not $SkipBuild) {
    & $cargo build --release @cargoArgs
    if ($LASTEXITCODE -ne 0) { throw 'Rust release build failed.' }
}
if ($Test) {
    & $cargo test --release @cargoArgs
    if ($LASTEXITCODE -ne 0) { throw 'Rust tests failed.' }
}
$executable = Join-Path $target 'release\photo-desk.exe'
if (-not (Test-Path -LiteralPath $executable)) { throw "No release executable found: $executable" }
$executableBytes = [IO.File]::ReadAllBytes($executable)
$peOffset = [BitConverter]::ToInt32($executableBytes, 0x3c)
$subsystem = [BitConverter]::ToUInt16($executableBytes, $peOffset + 4 + 20 + 68)
if ($subsystem -ne 2) { throw 'Refusing to package a console executable: Photo Desk must use the Windows GUI subsystem.' }
if (-not $OutputDirectory) { $OutputDirectory = Join-Path $projectRoot 'dist\Photo Desk' }
$output = [IO.Path]::GetFullPath($OutputDirectory)
New-Item -ItemType Directory -Path $output -Force | Out-Null
Copy-Item -LiteralPath $executable -Destination (Join-Path $output 'Photo Desk.exe') -Force
$codecs = Join-Path $output 'codecs'
New-Item -ItemType Directory -Path $codecs -Force | Out-Null
Get-ChildItem -LiteralPath $codecAssets -Filter '*.dll' | Copy-Item -Destination $codecs -Force
# Put the Microsoft C++ runtime next to the EXE as well, for normal Windows DLL search.
foreach ($name in @('msvcp140.dll', 'vcruntime140.dll', 'vcruntime140_1.dll', 'vcomp140.dll')) {
    $source = Join-Path $codecAssets $name
    if (Test-Path -LiteralPath $source) { Copy-Item -LiteralPath $source -Destination $output -Force }
}
Copy-Item -LiteralPath (Join-Path $rustProject 'README.md') -Destination (Join-Path $output 'README.md') -Force
# Interface languages: English is built in; these files add or adjust languages.
$languages = Join-Path $output 'lang'
New-Item -ItemType Directory -Path $languages -Force | Out-Null
Get-ChildItem -LiteralPath (Join-Path $rustProject 'lang') -Filter '*.toml' | Copy-Item -Destination $languages -Force
Copy-Item -LiteralPath (Join-Path $rustProject 'THIRD_PARTY_NOTICES.md') -Destination $output -Force
# Photo Desk's own licence.
Copy-Item -LiteralPath (Join-Path $projectRoot 'LICENSE') -Destination (Join-Path $output 'LICENSE.txt') -Force
$licenses = Join-Path $output 'licenses'
New-Item -ItemType Directory -Path $licenses -Force | Out-Null
Get-ChildItem -LiteralPath (Join-Path $codecAssets 'licenses') -Directory |
    Copy-Item -Destination $licenses -Recurse -Force
# The icon font is compiled into the program; its licence text travels with it.
$iconLicenses = Join-Path $licenses 'tabler-icons'
New-Item -ItemType Directory -Path $iconLicenses -Force | Out-Null
Copy-Item -LiteralPath (Join-Path $rustProject 'assets\icons\LICENSE') -Destination $iconLicenses -Force
# Include applicable upstream texts for every locked Cargo dependency of the Windows build.
$metadata = (& $cargo metadata --format-version 1 --locked --offline --filter-platform $rustHost --manifest-path $manifest | ConvertFrom-Json)
if ($LASTEXITCODE -ne 0) { throw 'Could not collect Cargo dependency licenses.' }
foreach ($crate in $metadata.packages) {
    if ($crate.name -eq 'photo-desk') { continue }
    $crateRoot = Split-Path -Parent $crate.manifest_path
    $crateLicenses = @(Get-ChildItem -LiteralPath $crateRoot -File | Where-Object { $_.Name -match '^(LICENSE|LICENCE|COPYING|NOTICE)' })
    if ($crateLicenses.Count) {
        $destination = Join-Path $licenses ('rust-' + $crate.name + '-' + $crate.version)
        New-Item -ItemType Directory -Path $destination -Force | Out-Null
        $crateLicenses | Copy-Item -Destination $destination -Force
    }
}
$metadata.packages | Select-Object name, version, license, repository |
    ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $licenses 'cargo-dependencies.json') -Encoding utf8
if ($Package) {
    # Named with the version from Cargo.toml, e.g. photo-desk-2.1.0-windows-x64-portable.zip.
    $version = (Select-String -LiteralPath $manifest -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
    $archive = Join-Path (Split-Path -Parent $output) "photo-desk-$version-windows-x64-portable.zip"
    # Cargo archives use reproducible Unix-epoch timestamps; ZIP starts in 1980.
    # Normalize only the staged copies, preserving upstream source metadata.
    $zipMinimum = [datetime]'1980-01-02T00:00:00Z'
    $zipMaximum = [datetime]'2107-12-30T00:00:00Z'
    Get-ChildItem -LiteralPath $output -File -Recurse | ForEach-Object {
        if ($_.LastWriteTimeUtc -lt $zipMinimum) { $_.LastWriteTimeUtc = $zipMinimum }
        elseif ($_.LastWriteTimeUtc -gt $zipMaximum) { $_.LastWriteTimeUtc = $zipMaximum }
    }
    Compress-Archive -LiteralPath $output -DestinationPath $archive -Force -CompressionLevel Optimal
    Write-Output "Portable archive: $archive"
    # The installer has the same files in it.
    $compiler = @((Get-Command iscc.exe -ErrorAction SilentlyContinue).Source, "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe") |
        Where-Object { $_ -and (Test-Path -LiteralPath $_) } | Select-Object -First 1
    if ($compiler) {
        & $compiler /Q "/DVersion=$version" "/DSource=$output" "/DOutput=$(Split-Path -Parent $output)" (Join-Path $PSScriptRoot 'windows-installer.iss')
        if ($LASTEXITCODE -ne 0) { throw 'Could not make the installer.' }
        Write-Output "Installer: $(Join-Path (Split-Path -Parent $output) "photo-desk-$version-windows-x64-setup.exe")"
    }
    else { Write-Warning 'No installer was made: that needs Inno Setup 6 (https://jrsoftware.org/isinfo.php).' }
}
$built = Get-Item -LiteralPath (Join-Path $output 'Photo Desk.exe')
if ($output -eq [IO.Path]::GetFullPath((Join-Path $projectRoot 'dist\Photo Desk'))) {
    & (Join-Path $PSScriptRoot 'create-shortcut.ps1') -Executable $built.FullName
}
Write-Output ("Photo Desk: {0} ({1:N1} MB)" -f $built.FullName, ($built.Length / 1MB))
