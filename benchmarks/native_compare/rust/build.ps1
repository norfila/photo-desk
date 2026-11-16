param([switch]$Online)
$ErrorActionPreference = 'Stop'
$projectRoot = (Resolve-Path (Join-Path $PSScriptRoot '..\..\..')).Path
$taskTools = Join-Path $projectRoot '.benchmark-toolchains'
$env:CARGO_HOME = Join-Path $taskTools 'cargo-home'
$env:RUSTC = Join-Path $taskTools 'rust\bin\rustc.exe'
$env:PATH = (Join-Path $taskTools 'rust\bin') + ';' + $env:PATH
$env:RUSTFLAGS = ''
$buildArguments = @('build', '--release', '--locked', '--manifest-path',
    (Join-Path $PSScriptRoot 'Cargo.toml'), '--target-dir',
    (Join-Path $projectRoot 'benchmarks\native_compare\bin\rust-target'))
if ($Online) { $buildArguments = @('--config', 'net.offline=false') + $buildArguments }
else { $buildArguments += '--offline' }
& (Join-Path $taskTools 'rust\bin\cargo.exe') @buildArguments
exit $LASTEXITCODE
