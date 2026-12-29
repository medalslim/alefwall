; The installer, Alefwall-Setup.exe. For Inno Setup 7.1.1. Not built or tried so far.
; First run build.cmd and tools/licences.py, then: ISCC tools\installer.iss
;
; It needs administrator approval, uses no network and adds no firewall rule. It adds our
; two services, which start with Windows (one watches, the other blocks what was chosen), and
; the icon near the clock.

#define Programs "..\dist\for-program-files"
#define Version GetStringFileInfo(AddBackslash(SourcePath) + Programs + "\alefwall.exe", "ProductVersion")

[Setup]
; Never change this: Windows finds the installed copy by it.
AppId={{6C1F0B0E-3D0B-4E0C-9C55-6D7C1F6E2A41}
AppName=Alefwall
AppVersion={#Version}
AppPublisher=Alefwall
AppPublisherURL=https://github.com/medalslim/alefwall
VersionInfoVersion={#Version}
VersionInfoDescription=Alefwall Setup
OutputDir=..\dist
OutputBaseFilename=Alefwall-Setup
SetupIconFile=..\crates\app\ui\icon.ico
UninstallDisplayIcon={app}\alefwall.exe
UninstallDisplayName=Alefwall
LicenseFile=..\LICENSE
WizardStyle=modern dark
SetupArchitecture=x64
ArchitecturesAllowed=x64os
ArchitecturesInstallIn64BitMode=x64os
; Windows 11.
MinVersion=10.0.22000
PrivilegesRequired=admin
; Always the same protected folder, because Windows runs our service from it.
DefaultDirName={commonpf64}\Alefwall
DisableDirPage=yes
UsePreviousAppDir=no
DisableProgramGroupPage=yes
; Asks the person to close Alefwall, and never ends it.
AppMutex=Alefwall
CloseApplications=no
RestartApplications=no
AlwaysRestart=no

[Files]
; Also replaces a copy that Add-Alefwall.cmd put there. Files that aren't ours stay.
Source: "{#Programs}\alefwall.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Programs}\alefwall-counter.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Programs}\alefwall-guard.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Programs}\alefwall-service.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Programs}\alefwall-tray.exe"; DestDir: "{app}"; Flags: ignoreversion
; Our programs know each other by this list.
Source: "{#Programs}\sha256.txt"; DestDir: "{app}"; Flags: ignoreversion
; These two go last, and only once the reset has worked. See [Code].
Source: "{#Programs}\alefwall-recovery.exe"; DestDir: "{app}"; Flags: ignoreversion uninsneveruninstall
Source: "{#Programs}\Reset-Alefwall.cmd"; DestDir: "{app}"; Flags: ignoreversion uninsneveruninstall
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "..\dist\LIBRARIES.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{commonprograms}\Alefwall"; Filename: "{app}\alefwall.exe"

[Run]
Filename: "{app}\alefwall-service.exe"; Parameters: "--install"; StatusMsg: "Starting the Alefwall services..."; Flags: runhidden waituntilterminated
Filename: "{app}\alefwall-guard.exe"; Parameters: "--install"; StatusMsg: "Starting the Alefwall services..."; Flags: runhidden waituntilterminated
; The first time it is also set to start with Windows. Its menu can turn that off.
Filename: "{app}\alefwall-tray.exe"; Parameters: "{code:TrayWords}"; Flags: nowait skipifsilent runasoriginaluser
; Through Explorer, so that it never runs as administrator, however Setup was started.
Filename: "{win}\explorer.exe"; Parameters: """{app}\alefwall.exe"""; Description: "Open Alefwall"; Flags: postinstall nowait skipifsilent runasoriginaluser

[Code]
const
  Names = 'history.txt|history.recent|history.days|history.hours|history.hours-new|history.ways|history.ways-new|history.places|history.places-new|history.new|history.recent-new|history.days-new|history.damaged|history.days-damaged|history.before|history.before-days|history.before-recent|history.before-new|makers.txt|makers.new|fine.txt|fine.new|groups.txt|groups.new|settings.txt|settings.new|settings-damaged.txt|window.txt|window.new|skips.txt|skips.new|log.txt|log-older.txt|opening|vpn';

var
  RulesGone, HadTray, DeleteAll: Boolean;

function Succeeds(const Path, Parameters: String): Boolean;
var
  Code: Integer;
begin
  Result := Exec(Path, Parameters, '', SW_HIDE, ewWaitUntilTerminated, Code) and (Code = 0);
end;

function TrayWords(Unused: String): String;
begin
  if HadTray then Result := '' else Result := '--first-time';
end;

{ Our icon and our services end before their files are replaced. Nothing else is stopped. }
function StopOurs(const Words: String): Boolean;
begin
  if FileExists(ExpandConstant('{app}\alefwall-tray.exe')) then
    Succeeds(ExpandConstant('{app}\alefwall-tray.exe'), '--quit');
  { The guard first, so that nothing is blocked any more. }
  Result := not FileExists(ExpandConstant('{app}\alefwall-guard.exe')) or
    Succeeds(ExpandConstant('{app}\alefwall-guard.exe'), '--remove');
  if Result then
    Result := not FileExists(ExpandConstant('{app}\alefwall-service.exe')) or
      Succeeds(ExpandConstant('{app}\alefwall-service.exe'), Words);
  Sleep(1000);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  HadTray := FileExists(ExpandConstant('{app}\alefwall-tray.exe'));
  if StopOurs('--remove') then Result := '' else Result := 'The Alefwall services could not be stopped. Nothing was changed. Try again.';
end;

function FileAttributes(Name: String): Cardinal;
external 'GetFileAttributesW@kernel32.dll stdcall';

{ A folder that is a link leads somewhere else, and nothing there is ours. Not there counts too. }
function IsRealFolder(const Folder: String): Boolean;
var
  About: Cardinal;
begin
  About := FileAttributes(Folder);
  Result := (About <> $FFFFFFFF) and ((About and $10) <> 0) and ((About and $400) = 0);
end;

{ Only the files Alefwall makes, by name, and the folder if nothing else is in it. }
procedure DeleteData(const Folder: String);
var
  Rest, Name: String;
  Bar: Integer;
begin
  if not IsRealFolder(Folder) then
    exit;
  Rest := Names + '|';
  repeat
    Bar := Pos('|', Rest);
    Name := Copy(Rest, 1, Bar - 1);
    Delete(Rest, 1, Bar);
    DeleteFile(Folder + '\' + Name);
  until Rest = '';
  RemoveDir(Folder);
end;

procedure AskAboutData;
var
  Folder: String;
begin
  { The person who approved this, which can be somebody else. So the question names the folder. }
  Folder := ExpandConstant('{localappdata}\Alefwall');
  DeleteAll := False;
  if UninstallSilent then
    exit;
  if MsgBox('Delete history and settings too?' + #13#10#13#10 + Folder + #13#10 +
    'and the history of everybody who used Alefwall on this PC.' + #13#10#13#10 +
    'This can''t be undone. If you choose No, they stay for the next time you install Alefwall.',
    mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
    DeleteAll := True;
end;

{ Only our own program knows which rules it turned off, so this comes before it is removed. }
procedure AskAboutDevices;
var
  Tool: String;
begin
  Tool := ExpandConstant('{app}\alefwall-guard.exe');
  { It ends with another number if there are none. }
  if not FileExists(Tool) or not Succeeds(Tool, '--stopped-devices') then
    exit;
  if not UninstallSilent then
    if MsgBox('You stopped other devices connecting to some apps. Allow it again?' + #13#10#13#10 +
      'If you choose No, their rules stay off in Windows Firewall, and you can turn them on there.',
      mbConfirmation, MB_YESNO) <> IDYES then
      exit;
  if not Succeeds(Tool, '--allow-all-devices') and not UninstallSilent then
    MsgBox('Some of these rules are still off. To turn them on, open Windows Firewall.', mbInformation, MB_OK);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  case CurUninstallStep of
    usUninstall:
      begin
        AskAboutData;
        AskAboutDevices;
        if DeleteAll then StopOurs('--remove --with-history') else StopOurs('--remove');
        { Then our firewall rules, if there are any, while everything needed for it is there. }
        RulesGone := Succeeds(ExpandConstant('{app}\alefwall-recovery.exe'), '--remove');
        { A counting session that was left behind, by its exact name. Usually there is none. }
        Succeeds(ExpandConstant('{sys}\logman.exe'), 'stop "Alefwall data counter" -ets');
        Succeeds(ExpandConstant('{sys}\logman.exe'), 'stop "Alefwall watcher" -ets');
      end;
    usPostUninstall:
      begin
        if RulesGone then
        begin
          DeleteFile(ExpandConstant('{app}\alefwall-recovery.exe'));
          DeleteFile(ExpandConstant('{app}\Reset-Alefwall.cmd'));
          RemoveDir(ExpandConstant('{app}'));
        end
        else if not UninstallSilent then
          MsgBox('Alefwall is removed, but its emergency reset didn''t finish. The reset is still here:' + #13#10#13#10 +
            ExpandConstant('{app}\Reset-Alefwall.cmd') + #13#10#13#10 +
            'Start it, then delete the folder.', mbInformation, MB_OK);
        if DeleteAll then DeleteData(ExpandConstant('{localappdata}\Alefwall'));
      end;
  end;
end;
