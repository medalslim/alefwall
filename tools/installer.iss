; The installer, Alefwall-Setup.exe. For Inno Setup 7.1.1. Not built or tried so far.
; First run build.cmd and tools/licences.py, then: ISCC tools\installer.iss
;
; It needs administrator approval, uses no network, adds no service and no firewall rule,
; and doesn't start with Windows. A service and a tray program would go into [Files], and be
; stopped by name in PrepareToInstall and before the reset in CurUninstallStepChanged.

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
; Always the same protected folder, because counting starts a program from it as administrator.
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
; These two go last, and only once the reset has worked. See [Code].
Source: "{#Programs}\alefwall-recovery.exe"; DestDir: "{app}"; Flags: ignoreversion uninsneveruninstall
Source: "{#Programs}\Reset-Alefwall.cmd"; DestDir: "{app}"; Flags: ignoreversion uninsneveruninstall
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "..\dist\LIBRARIES.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{commonprograms}\Alefwall"; Filename: "{app}\alefwall.exe"

[Run]
; Through Explorer, so that it never runs as administrator, however Setup was started.
Filename: "{win}\explorer.exe"; Parameters: """{app}\alefwall.exe"""; Description: "Open Alefwall"; Flags: postinstall nowait skipifsilent runasoriginaluser

[Code]
const
  Names = 'history.txt|history.recent|history.days|groups.txt|settings.txt|settings.new|settings-damaged.txt|window.txt|window.new|log.txt|log-older.txt|opening';

var
  RulesGone: Boolean;

function Succeeds(const Path, Parameters: String): Boolean;
var
  Code: Integer;
begin
  Result := Exec(Path, Parameters, '', SW_HIDE, ewWaitUntilTerminated, Code) and (Code = 0);
end;

{ Only the files Alefwall makes, by name, and the folder if nothing else is in it. }
procedure DeleteData(const Folder: String);
var
  Rest, Name: String;
  Bar: Integer;
begin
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
  if UninstallSilent or not DirExists(Folder) then
    exit;
  if MsgBox('Delete your history and settings too?' + #13#10#13#10 + Folder + #13#10#13#10 +
    'This can''t be undone. If you choose No, they stay for the next time you install Alefwall.',
    mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
    DeleteData(Folder);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  case CurUninstallStep of
    usUninstall:
      begin
        { First our firewall rules, if there are any, while everything needed for it is there. }
        RulesGone := Succeeds(ExpandConstant('{app}\alefwall-recovery.exe'), '--remove');
        { A counting session that was left behind, by its exact name. Usually there is none. }
        Succeeds(ExpandConstant('{sys}\logman.exe'), 'stop "Alefwall data counter" -ets');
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
        AskAboutData;
      end;
  end;
end;
