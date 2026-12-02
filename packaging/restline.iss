#define AppName "Restline"
#define AppVersion "0.1.0"
#define AppExe "restline.exe"

[Setup]
AppId={{5A64D9A1-6D43-4CB3-8C5F-A53C7B8DDA16}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher=Restline
DefaultDirName={localappdata}\Programs\Restline
DefaultGroupName=Restline
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64
ArchitecturesInstallIn64BitMode=x64
OutputDir=..\dist
OutputBaseFilename=Restline-Setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
SetupIconFile=..\assets\restline.ico
UninstallDisplayIcon={app}\{#AppExe}

[Files]
Source: "..\target\x86_64-pc-windows-msvc\release\{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; DestName: "README.txt"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\Restline"; Filename: "{app}\{#AppExe}"
Name: "{userdesktop}\Restline"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Additional shortcuts:"; Flags: unchecked

[Run]
Filename: "{app}\{#AppExe}"; Description: "Launch Restline"; Flags: postinstall nowait skipifsilent

[UninstallDelete]
Type: filesandordirs; Name: "{app}"
