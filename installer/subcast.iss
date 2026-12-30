; Makes SubCast-Setup.exe with Inno Setup 6. See "Windows installer" in the README.
#ifndef Exe
  #define Exe "..\target\release\subcast.exe"
#endif
#ifndef Version
  #error Pass the version, as in /DVersion=0.1.3
#endif

[Setup]
; Never change this: it is how a newer installer finds the older version.
AppId={{D3A30AAD-44D7-44F0-A544-4D2AB7CF35AC}
AppName=SubCast
AppVersion={#Version}
AppVerName=SubCast {#Version}
AppPublisher=GarmonBz
AppPublisherURL=https://github.com/GarmonBz/SubCast
AppUpdatesURL=https://github.com/GarmonBz/SubCast/releases
VersionInfoVersion={#Version}
; For this user only, so that Windows does not ask for an administrator.
PrivilegesRequired=lowest
DefaultDirName={autopf}\SubCast
DisableProgramGroupPage=yes
DisableDirPage=auto
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
WizardStyle=modern
SetupIconFile=..\assets\windows\icon.ico
UninstallDisplayIcon={app}\SubCast.exe
UninstallDisplayName=SubCast
OutputBaseFilename=SubCast-Setup
Compression=lzma2/max
SolidCompression=yes
; An update asks to close SubCast if it is open.
AppMutex=SubCastIsOpen
CloseApplications=yes
RestartApplications=no
; Has Windows look at the icon again when the program file is a new one.
ChangesAssociations=yes

[Tasks]
Name: desktopicon; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "{#Exe}"; DestDir: "{app}"; DestName: "SubCast.exe"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\SubCast"; Filename: "{app}\SubCast.exe"
Name: "{autodesktop}\SubCast"; Filename: "{app}\SubCast.exe"; Tasks: desktopicon

[Registry]
; SubCast writes this for its notifications.
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\GarmonBz.SubCast"; Flags: dontcreatekey uninsdeletekey

[Run]
Filename: "{app}\SubCast.exe"; Description: "{cm:LaunchProgram,SubCast}"; Flags: nowait postinstall skipifsilent
; SubCast updates itself with /SILENT /relaunch=yes.
Filename: "{app}\SubCast.exe"; Flags: nowait; Check: IsUpdate

; Settings, downloads and the listening history are not the installer's, so removing SubCast leaves them.

[Code]
function IsUpdate: Boolean;
begin
  Result := WizardSilent and (ExpandConstant('{param:relaunch|no}') = 'yes');
end;
