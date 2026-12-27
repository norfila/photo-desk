# Installs Photo Desk with its installer, updates it, removes it, and checks what is
# left. For a computer without a Photo Desk of its own, as on GitHub.
param(
    [Parameter(Mandatory)][string]$Setup,
    [Parameter(Mandatory)][string]$Pictures
)
$ErrorActionPreference = 'Stop'
$program = Join-Path $env:LOCALAPPDATA 'Programs\Photo Desk\Photo Desk.exe'
$settings = Join-Path $env:LOCALAPPDATA 'Photo Desk'
$command = 'HKCU:\Software\Classes\PhotoViewer.Image\shell\open\command'
$entries = @('HKCU:\Software\Classes\PhotoViewer.Image', 'HKCU:\Software\Photo viewer\Capabilities',
    'HKCU:\Software\Classes\SystemFileAssociations\.jpg\shell\PhotoViewer.NewWindow')
$menu = Join-Path ([Environment]::GetFolderPath('Programs')) 'Photo Desk.lnk'
if ((Test-Path $program) -or (Test-Path $settings) -or (Test-Path $entries[0])) { throw 'There is a Photo Desk on this computer already.' }

function Check([bool]$Right, [string]$What) {
    if (-not $Right) { throw "Not so: $What" }
    Write-Output "ok: $What"
}
function Install {
    $run = Start-Process -Wait -PassThru -FilePath $Setup -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART'
    Check ($run.ExitCode -eq 0) 'the installer ends without an error'
    Check (Test-Path $program) 'the program is there'
    Check (Test-Path $menu) 'it is in the start menu'
    Check ((Get-Item $command).GetValue('') -eq "`"$program`" `"%1`"") 'Explorer offers this copy for photos'
}
$Setup = (Resolve-Path $Setup).Path
# What a user already has: settings, and an entry that opens the copy from the zip.
New-Item -ItemType Directory $settings | Out-Null
Set-Content (Join-Path $settings 'kept.txt') 'settings'
New-Item -Force $command | Out-Null
Set-Item $command '"C:\Windows\explorer.exe" "%1"'
Install
python (Join-Path $PSScriptRoot 'try-app.py') $program $Pictures --no-window
if ($LASTEXITCODE) { throw 'The installed program does not work.' }

# A newer version over it.
$old = Join-Path (Split-Path $program) 'codecs\old.dll'
$language = Join-Path (Split-Path $program) 'lang\own.toml'
Set-Content $old 'old'
Set-Content $language ''
Install
Check (-not (Test-Path $old)) 'libraries of the version before are gone'
Check (Test-Path $language) 'a language of the user stays'
Remove-Item $language

# The uninstaller goes on in a copy of itself, so its end is not the end of the work.
Start-Process -Wait (Join-Path (Split-Path $program) 'unins000.exe') -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART'
for ($i = 0; $i -lt 60 -and (Test-Path (Split-Path $program)); $i++) { Start-Sleep 1 }
Check (-not (Test-Path (Split-Path $program))) 'the program is gone'
Check (-not (Test-Path $menu)) 'it is no longer in the start menu'
foreach ($entry in $entries) { Check (-not (Test-Path $entry)) "$entry is gone" }
Check (-not ((Get-Item 'HKCU:\Software\RegisteredApplications' -ErrorAction SilentlyContinue).Property -contains 'Photo viewer')) 'it is no longer among the default apps'
Check (Test-Path (Join-Path $settings 'kept.txt')) 'the settings are still there'
