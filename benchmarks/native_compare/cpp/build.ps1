$ErrorActionPreference = 'Stop'
$projectRoot = [System.IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..\..\..'))
$zig = Join-Path $projectRoot '.benchmark-toolchains\zig-x86_64-windows-0.17.1\zig.exe'
$source = Join-Path $PSScriptRoot 'main.cpp'
$output = Join-Path $PSScriptRoot 'cpp_wic.exe'
$env:ZIG_GLOBAL_CACHE_DIR = Join-Path $projectRoot '.benchmark-toolchains\zig-cache'
$env:ZIG_LOCAL_CACHE_DIR = Join-Path $projectRoot '.benchmark-toolchains\zig-local-cache'
& $zig c++ $source -O3 -std=c++17 -target x86_64-windows-gnu -lole32 -lwindowscodecs -lshell32 -luuid -o $output
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
