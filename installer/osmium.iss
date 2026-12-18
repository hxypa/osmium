; Osmium by hxypa — Windows installer (Inno Setup 6).
; Built by GitHub Actions: iscc /DAppVersion=x.y.z installer\osmium.iss

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif

[Setup]
AppId={{6E1B7C2A-5B8F-4D0E-9A44-0D5F2C3B7A61}
AppName=Osmium
AppVersion={#AppVersion}
AppVerName=Osmium {#AppVersion}
AppPublisher=hxypa
AppPublisherURL=https://github.com/hxypa/osmium
AppSupportURL=https://github.com/hxypa/osmium/issues
AppUpdatesURL=https://github.com/hxypa/osmium/releases
AppCopyright=Copyright (c) 2026 hxypa
VersionInfoCompany=hxypa
VersionInfoDescription=Osmium setup
VersionInfoVersion={#AppVersion}
; Per-user install: no administrator prompt, and updates can install silently.
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
DefaultDirName={localappdata}\Programs\Osmium
DefaultGroupName=Osmium
DisableProgramGroupPage=yes
LicenseFile=..\LICENSE
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\Osmium.exe
UninstallDisplayName=Osmium
WizardStyle=modern
WizardSizePercent=110
Compression=lzma2/ultra64
SolidCompression=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\dist
OutputBaseFilename=Osmium-Setup-x64
CloseApplications=force
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Shortcuts:"
Name: "startup"; Description: "Start Osmium quietly when Windows starts"; GroupDescription: "Options:"; Flags: unchecked

[Files]
Source: "..\dist\Osmium\Osmium.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\Osmium\yt-dlp.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\Osmium\ffmpeg.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\Osmium\7z.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\Osmium\7z.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion

[Icons]
Name: "{group}\Osmium"; Filename: "{app}\Osmium.exe"
Name: "{group}\Uninstall Osmium"; Filename: "{uninstallexe}"
Name: "{userdesktop}\Osmium"; Filename: "{app}\Osmium.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Osmium"; ValueData: """{app}\Osmium.exe"" --minimized"; Tasks: startup; Flags: uninsdeletevalue

[Run]
; Normal install: offer to open Osmium at the end.
Filename: "{app}\Osmium.exe"; Description: "Open Osmium"; Flags: nowait postinstall skipifsilent
; Silent update from inside Osmium: start the new version again.
Filename: "{app}\Osmium.exe"; Parameters: "--after-update"; Flags: nowait; Check: ShouldRelaunch

[UninstallRun]
; Remove Osmium's own Explorer menu and link handlers before the files go.
Filename: "{app}\Osmium.exe"; Parameters: "--uninstall-cleanup"; Flags: waituntilterminated runhidden; RunOnceId: "OsmiumCleanup"

[Code]
function ShouldRelaunch: Boolean;
var
  i: Integer;
begin
  Result := False;
  for i := 1 to ParamCount do
    if CompareText(ParamStr(i), '/RELAUNCH') = 0 then Result := True;
end;

// Close a running Osmium first, so its files can be replaced.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
begin
  Exec(ExpandConstant('{cmd}'), '/C taskkill /IM Osmium.exe /F', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Sleep(800);
  Result := '';
end;

function InitializeUninstall(): Boolean;
var
  Code: Integer;
begin
  Exec(ExpandConstant('{cmd}'), '/C taskkill /IM Osmium.exe /F', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Result := True;
end;

// Ask whether to also remove settings and download history.
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
    if MsgBox('Also remove your Osmium settings and download history?', mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
      DelTree(ExpandConstant('{userappdata}\Osmium'), True, True, True);
end;
