; Installationsprogramm für Windows (Inno Setup). Installiert nur für den
; angemeldeten Benutzer, also ohne Administratorrechte.
#define AppVersion GetEnv("APP_VERSION")

[Setup]
AppId={{6D1F3E52-8C4A-4F7B-9E2D-3B5A7C1D9E40}
AppName=DriveReloaded
AppVersion={#AppVersion}
AppPublisher=DriveReloaded
DefaultDirName={localappdata}\Programs\DriveReloaded
DisableProgramGroupPage=yes
DisableDirPage=yes
PrivilegesRequired=lowest
OutputDir=..\..\..\target\release
OutputBaseFilename=DriveReloaded-Setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
UninstallDisplayName=DriveReloaded
CloseApplications=yes

[Languages]
Name: "de"; MessagesFile: "compiler:Languages\German.isl"

[Files]
Source: "..\..\..\target\release\drivereloaded-sync-app.exe"; DestDir: "{app}"; DestName: "DriveReloaded.exe"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\DriveReloaded"; Filename: "{app}\DriveReloaded.exe"

[Run]
Filename: "{app}\DriveReloaded.exe"; Description: "DriveReloaded starten"; Flags: nowait postinstall skipifsilent
; Nach einem automatischen Update (still) die App wieder starten.
Filename: "{app}\DriveReloaded.exe"; Flags: nowait runasoriginaluser; Check: WizardSilent

[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/IM DriveReloaded.exe /F"; Flags: runhidden; RunOnceId: "AppBeenden"

[Registry]
; Den Autostart-Eintrag legt die App selbst an; beim Deinstallieren entfernen.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "DriveReloaded"; Flags: uninsdeletevalue
