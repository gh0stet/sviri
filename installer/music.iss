; The Windows installer, made with Inno Setup 7. Normally built by the "App" workflow:
;
;   build.ps1 -Version 1.2.3 -Source <folder with music_app.exe> -Out <folder>
;
; It installs for one user and never asks for administrator rights. The same file updates: the app
; starts it with /UPDATE /SILENT and closes, and it opens the app again when it is done.
; The library, playlists, settings and paired phones are not in the program folder but in
; %LOCALAPPDATA%\Music App. Only the uninstaller touches them, and only if the user says so.

#define Name "Music"
#define Exe "music_app.exe"
; Finds the installed copy. Has to stay the same forever.
#define Id "E3B9B3C5-6C0D-4E0E-9B1D-6A7F2C54D8A1"
; The app holds this as long as it runs, see app/windows/runner/main.cpp.
#define AppIsOpen "io.github.gh0stet.music_app"

[Setup]
AppId={{{#Id}}
AppName={#Name}
AppVersion={#Version}
AppPublisher=gh0stet
AppPublisherURL=https://github.com/gh0stet/music-app-downloads
VersionInfoVersion={#Version}
PrivilegesRequired=lowest
DefaultDirName={autopf}\{#Name}
DisableProgramGroupPage=yes
; The installer itself is a 32-bit program, so that it can say on 32-bit Windows why it stops.
SetupArchitecture=x86
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
SetupMutex={#AppIsOpen}.setup
CloseApplications=yes
RestartApplications=no
SetupIconFile=..\app\windows\runner\resources\app_icon.ico
UninstallDisplayIcon={app}\{#Exe}
UninstallDisplayName={#Name}
WizardStyle=modern dynamic
Compression=lzma2/max
SolidCompression=yes
SetupLogging=yes
#ifdef Signed
SignTool=sign
#endif
OutputDir={#Output}
OutputBaseFilename=Music-Setup-{#Version}

[Messages]
WinVersionTooLowError={#Name} needs Windows 10 or 11 (64-bit). This computer has an older version of Windows.
OnlyOnTheseArchitectures={#Name} needs 64-bit Windows 10 or 11. This computer has a 32-bit Windows.

[Tasks]
Name: desktopicon; Description: "Add an icon to the desktop"; Flags: unchecked

[Files]
Source: "{#Source}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\{#Name}"; Filename: "{app}\{#Exe}"
Name: "{autodesktop}\{#Name}"; Filename: "{app}\{#Exe}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#Exe}"; Description: "Open {#Name}"; Flags: nowait postinstall skipifsilent
Filename: "{app}\{#Exe}"; Flags: nowait; Check: IsUpdate

[Code]
const
  FirewallRules =
    'SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\FirewallRules';

var
  Installed: Boolean;

{ Whether the app has started this installer. }
function IsUpdate: Boolean;
var
  I: Integer;
begin
  Result := False;
  for I := 1 to ParamCount do
    if CompareText(ParamStr(I), '/UPDATE') = 0 then
      Result := True;
end;

{ Something that Windows knows about the installed copy, or nothing if there is none. }
function InstalledValue(Name: String): String;
begin
  if not RegQueryStringValue(HKCU,
    'Software\Microsoft\Windows\CurrentVersion\Uninstall\{{#Id}}_is1', Name, Result) then
    Result := '';
end;

{ Waits until the app is closed. Returns False if the user gives up. }
function AppIsClosed(Patience: Integer): Boolean;
begin
  while (Patience > 0) and CheckForMutexes('{#AppIsOpen}') do begin
    Sleep(100);
    Patience := Patience - 100;
  end;
  Result := True;
  while Result and CheckForMutexes('{#AppIsOpen}') do
    Result := SuppressibleMsgBox('{#Name} is open. Close it, then choose OK to go on.',
      mbError, MB_OKCANCEL, IDCANCEL) = IDOK;
end;

function InitializeSetup: Boolean;
var
  Old, New: Int64;
begin
  { A library that a newer version has changed cannot be opened by an older one. }
  if StrToVersion(InstalledValue('DisplayVersion'), Old) and StrToVersion('{#Version}', New)
    and (ComparePackedVersion(Old, New) > 0) then begin
    SuppressibleMsgBox('A newer version of {#Name} is already installed: '
      + InstalledValue('DisplayVersion') + '. This installer has {#Version}.', mbError, MB_OK, IDOK);
    Result := False;
    Exit;
  end;
  { The app that has started an update needs a moment to close. }
  if IsUpdate then
    Result := AppIsClosed(30000)
  else
    Result := AppIsClosed(0);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    Installed := True;
end;

{ After an update that did not work, the user gets the old version back instead of nothing. }
procedure DeinitializeSetup;
var
  Dir: String;
  Code: Integer;
begin
  Dir := InstalledValue('InstallLocation');
  if IsUpdate and not Installed and (Dir <> '') then
    Exec(AddBackslash(Dir) + '{#Exe}', '', Dir, SW_SHOWNORMAL, ewNoWait, Code);
end;

function InitializeUninstall: Boolean;
begin
  Result := AppIsClosed(0);
end;

{ Windows Firewall has a rule for the app once the user has shared music with a phone. Every
  user may read the rules. }
function HasFirewallRule: Boolean;
var
  Names: TArrayOfString;
  Rule: String;
  I: Integer;
begin
  Result := False;
  if RegGetValueNames(HKLM, FirewallRules, Names) then
    for I := 0 to GetArrayLength(Names) - 1 do
      if RegQueryStringValue(HKLM, FirewallRules, Names[I], Rule)
        and (Pos(Lowercase('|App=' + ExpandConstant('{app}\{#Exe}') + '|'), Lowercase(Rule)) > 0) then
        Result := True;
end;

{ Only administrators may remove rules, so Windows asks. If the user says no, the rule stays. }
procedure RemoveFirewallRules;
var
  Code: Integer;
begin
  if (IsAdmin or not UninstallSilent) and HasFirewallRule then
    ShellExec('runas', ExpandConstant('{app}\{#Exe}'), '--forget-phones', '', SW_HIDE,
      ewWaitUntilTerminated, Code);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Data: String;
begin
  if CurUninstallStep = usUninstall then
    RemoveFirewallRules;
  Data := ExpandConstant('{localappdata}\Music App');
  if (CurUninstallStep = usPostUninstall) and not UninstallSilent and DirExists(Data) then
    if MsgBox('Do you also want to delete your playlists, ratings, play counts, settings and '
      + 'paired phones?' #13#10#13#10 'Your music files stay where they are either way. '
      + 'Choose No if you may install {#Name} again.',
      mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
      DelTree(Data, True, True, True);
end;
