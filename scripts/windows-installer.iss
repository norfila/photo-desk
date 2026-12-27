;  The installer for Windows, made by build-rust.ps1 -Package with Inno Setup 6.
;  It installs for one user, without an administrator, and leaves the settings
;  and the default apps alone.

#ifndef Version
  #error Run build-rust.ps1 -Package, which names the version and the folders.
#endif

[Setup]
AppId={{69FAD672-0F14-4331-AD62-87AC6546B044}
AppName=Photo Desk
AppVersion={#Version}
AppVerName=Photo Desk {#Version}
AppPublisher=norfila
AppPublisherURL=https://github.com/norfila/photo-desk
AppSupportURL=https://github.com/norfila/photo-desk/issues
AppUpdatesURL=https://github.com/norfila/photo-desk/releases
VersionInfoVersion={#Version}
MinVersion=10.0
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=lowest
DefaultDirName={autopf}\Photo Desk
DisableProgramGroupPage=yes
UninstallDisplayIcon={app}\Photo Desk.exe
SetupIconFile=..\assets\photo-desk.ico
WizardStyle=modern dynamic
Compression=lzma2/max
SolidCompression=yes
CloseApplications=yes
RestartApplications=no
OutputDir={#Output}
OutputBaseFilename=photo-desk-{#Version}-windows-x64-setup

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "de"; MessagesFile: "compiler:Languages\German.isl"

[CustomMessages]
en.OpenWith=Offer Photo Desk for photos under "Open with" in Explorer
de.OpenWith=Photo Desk im Explorer unter „Öffnen mit“ für Fotos anbieten

[Tasks]
Name: "openwith"; Description: "{cm:OpenWith}"
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

; Libraries and license texts of the version before. Languages somebody added to "lang" stay.
[InstallDelete]
Type: filesandordirs; Name: "{app}\codecs"
Type: filesandordirs; Name: "{app}\licenses"

[Files]
Source: "{#Source}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{autoprograms}\Photo Desk"; Filename: "{app}\Photo Desk.exe"
Name: "{autodesktop}\Photo Desk"; Filename: "{app}\Photo Desk.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\Photo Desk.exe"; Parameters: "--register-only"; Tasks: openwith
Filename: "{app}\Photo Desk.exe"; Description: "{cm:LaunchProgram,Photo Desk}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{app}\Photo Desk.exe"; Parameters: "--unregister"; RunOnceId: "OpenWith"
