; Windows installer for Peeping. Run it through build-installer.ps1.
[Setup]
AppId={{7E0C6C0B-3B7B-4E55-9C3B-8A2F5B1D9E41}
AppName=Peeping
; Control Panel name without a version number; the version shows in the Version column.
AppVerName=Peeping
UninstallDisplayName=Peeping
AppVersion={#Version}
AppPublisher=illustricious
VersionInfoVersion={#Version}
; Per-user install: no administrator rights needed.
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\illustricious\Peeping
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
LicenseFile=..\LICENSE
OutputDir=..\dist
OutputBaseFilename=Peeping-Setup-{#Version}
SetupIconFile=..\assets\peeping.ico
UninstallDisplayIcon={app}\peeping.exe
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes

[Tasks]
Name: "desktopicon"; Description: "Create a desktop icon"

[Files]
Source: "..\target\release\peeping.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; DestName: "README.txt"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Peeping"; Filename: "{app}\peeping.exe"
Name: "{autodesktop}\Peeping"; Filename: "{app}\peeping.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\peeping.exe"; Description: "Launch Peeping"; Flags: nowait postinstall skipifsilent

; User data in %APPDATA%\illustricious\Peeping is intentionally kept on uninstall.
