; Makes ServerSmithy-Setup.exe with Inno Setup 6 (free, https://jrsoftware.org/isinfo.php)
;   ISCC /DAppVersion=4.0.0 installer\server-smithy.iss

#ifndef AppVersion
  #define AppVersion "4.0.0"
#endif

[Setup]
AppId={{5E7C1C0E-6A0B-4B8D-9C1F-7D5A2B3E4F60}
AppName=Server Smithy
AppVersion={#AppVersion}
AppVerName=Server Smithy {#AppVersion}
AppPublisher=Server Smithy
AppPublisherURL=https://github.com/noahhuston87-rgb/Server-smithy
AppSupportURL=https://github.com/noahhuston87-rgb/Server-smithy/issues
VersionInfoVersion={#AppVersion}
DefaultDirName={localappdata}\Programs\Server Smithy
DisableProgramGroupPage=yes
DisableDirPage=auto
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir=..
OutputBaseFilename=ServerSmithy-Setup
SetupIconFile=..\assets\anvil.ico
UninstallDisplayIcon={app}\Server Smithy.exe
UninstallDisplayName=Server Smithy
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
CloseApplications=no

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Put an icon on the desktop"

[Files]
Source: "..\target\release\server-smithy.exe"; DestDir: "{app}"; DestName: "Server Smithy.exe"; Flags: ignoreversion
Source: "..\README.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\THIRD-PARTY.txt"; DestDir: "{app}"; Flags: ignoreversion

[InstallDelete]
; Left over from the installer of version 3
Type: files; Name: "{app}\uninstall.cmd"
Type: files; Name: "{app}\anvil.ico"

[Icons]
Name: "{userprograms}\Server Smithy"; Filename: "{app}\Server Smithy.exe"
Name: "{userdesktop}\Server Smithy"; Filename: "{app}\Server Smithy.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Uninstall\ServerSmithy"; Flags: deletekey dontcreatekey

[Run]
Filename: "{app}\Server Smithy.exe"; Description: "Open Server Smithy"; Flags: nowait postinstall skipifsilent

[Code]
{ A running copy saves and stops its servers before its program is replaced or removed. }
function CloseRunning(): Boolean;
var
  R: Integer;
begin
  Result := True;
  if FileExists(ExpandConstant('{app}\Server Smithy.exe')) then
    if Exec(ExpandConstant('{app}\Server Smithy.exe'), '--quit', '', SW_HIDE, ewWaitUntilTerminated, R) then
      Result := (R = 0);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if not CloseRunning() then
    Result := 'Server Smithy is still stopping its servers. Close it and run this installer again.';
end;

function InitializeUninstall(): Boolean;
begin
  CloseRunning();
  RegDeleteValue(HKEY_CURRENT_USER, 'Software\Microsoft\Windows\CurrentVersion\Run', 'ServerSmithy');
  Result := True;
end;
