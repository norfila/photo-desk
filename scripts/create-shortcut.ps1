param(
    [string]$Executable = '',
    [string]$ShortcutPath = ''
)
$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
if (-not $Executable) { $Executable = Join-Path $projectRoot 'dist\Photo viewer\Photo viewer.exe' }
if (-not $ShortcutPath) { $ShortcutPath = Join-Path $projectRoot 'Photo viewer.lnk' }
$Executable = (Resolve-Path -LiteralPath $Executable).Path
$ShortcutPath = [IO.Path]::GetFullPath($ShortcutPath)

# A shortcut directly to a GUI binary never starts cmd, PowerShell, or Python.
$bytes = [IO.File]::ReadAllBytes($Executable)
$peOffset = [BitConverter]::ToInt32($bytes, 0x3c)
if ([BitConverter]::ToUInt16($bytes, $peOffset + 4 + 20 + 68) -ne 2) {
    throw 'The shortcut target must be a Windows GUI executable.'
}
$shell = New-Object -ComObject WScript.Shell
$link = $shell.CreateShortcut($ShortcutPath)
$link.TargetPath = $Executable
$link.Arguments = ''
$link.WorkingDirectory = Split-Path -Parent $Executable
$link.IconLocation = $Executable + ',0'
$link.WindowStyle = 1
$link.Description = 'Photo viewer, native Rust image viewer'
$link.Save()
Write-Output "Native application shortcut: $ShortcutPath"
