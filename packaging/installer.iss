; Per-user installer. It needs no administrator access. LGTV Companion does, so
; its own package asks for that, and only after the person chose to install it.
; A silent install adds LGTV Companion only with /INSTALLCOMPANION.
; /DIR="path" and /SETTINGSDIR="path" choose the two folders.; Built by build-installer.ps1, which passes Version, Stage and OutDir.
#define CompanionUrl "https://github.com/JPersson77/LGTVCompanion/releases/latest"

[Setup]
AppId={{F7A4944C-8782-41A7-97B2-02B660D28CAD}
AppName=LGKeys
AppVersion={#Version}
AppPublisher=Mitsukiyukiii
AppPublisherURL=https://github.com/Mitsukiyukiii/LGKeys
DefaultDirName={autopf}\LGKeys
DisableProgramGroupPage=yes
; Always offer the folder, also when updating.
DisableDirPage=no
DisableWelcomePage=no
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.19041
OutputDir={#OutDir}
OutputBaseFilename=LGKeys-{#Version}-setup-x64
SetupIconFile={#Stage}\LGKeys.ico
UninstallDisplayName=LGKeys
UninstallDisplayIcon={app}\LGKeys.ico
WizardStyle=modern
; CloseLGKeys below handles a running copy.
CloseApplications=no

[Messages]
WelcomeLabel2=This will install [name/ver] on your computer.%n%nLGKeys is a personal project and is not ready for release. Things will break or change.%n%nIt connects to your TV through LGTV Companion, a separate app by Jörgen Persson. If you do not have it, Setup can install it too.
ConfirmUninstall=Remove %1?%n%nLGTV Companion and its TV pairing stay. You can remove it separately under Installed apps in Windows Settings.

[Tasks]
Name: startup; Description: "Start LGKeys when I sign in"; Flags: unchecked

[Files]
Source: "{#Stage}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{autoprograms}\LGKeys"; Filename: "{app}\LGKeys.exe"; IconFilename: "{app}\LGKeys.ico"

[Registry]
; The same value that Options > Start at sign-in writes.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "LGKeys"; ValueData: """{app}\LGKeys.exe"" --tray"; Tasks: startup

[Run]
Filename: "{app}\LGKeys.exe"; Description: "Open LGKeys"; Flags: nowait postinstall skipifsilent
Filename: "{#CompanionUrl}"; Description: "Open the LGTV Companion download page"; Flags: shellexec nowait postinstall skipifsilent; Check: CompanionMissing

[Code]
const
  PanelClass = 'LGKeys.BrightnessPanel';
  QuitMessage = $8005; { QUIT in src/win/mod.rs }
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';
  OwnKey = 'Software\LGKeys';
  SettingsValue = 'SettingsFolder'; { Read by LGKeys, like the file name. }
  SettingsFile = 'LGKeys settings.json';

var
  CompanionPage: TInputOptionWizardPage;
  SettingsPage: TInputDirWizardPage;
  OldSettings: String;
  MoveSignIn, CompanionFailed: Boolean;

function CompanionMissing: Boolean;
begin
  Result := not FileExists(ExpandConstant('{commonpf64}\LGTV Companion\LGTVcli.exe')) and
    not RegKeyExists(HKLM64, 'SYSTEM\CurrentControlSet\Services\LGTVsvc');
end;

function IsAbsolute(Folder: String): Boolean;
begin
  Result := (Folder <> '') and (CompareText(ExpandFileName(Folder), Folder) = 0);
end;

{ A saved folder counts even while it cannot be reached, such as on an unplugged drive.
  LGKeys then waits for it, so only a missing value means the default. }
function SavedSettingsFolder: String;
begin
  if not RegQueryStringValue(HKCU, OwnKey, SettingsValue, Result) then
    Result := ExpandConstant('{userappdata}\LGKeys');
  Result := RemoveBackslashUnlessRoot(Result);
end;

function ChosenSettingsFolder: String;
begin
  Result := RemoveBackslashUnlessRoot(SettingsPage.Values[0]);
end;

{ Never overwrites a settings file or removes the old one. }
procedure SaveSettingsFolder;
var
  Folder: String;
begin
  Folder := ChosenSettingsFolder;
  if not ForceDirectories(Folder) then
    Log('The settings folder is not available now: ' + Folder);
  if CompareText(Folder, OldSettings) <> 0 then
    if FileExists(AddBackslash(OldSettings) + SettingsFile) then
      if not CopyFile(AddBackslash(OldSettings) + SettingsFile, AddBackslash(Folder) + SettingsFile, True) then
        Log('Kept the settings file that is already in ' + Folder);
  RegWriteStringValue(HKCU, OwnKey, SettingsValue, Folder);
end;

procedure InitializeWizard;
begin
  OldSettings := SavedSettingsFolder;
  SettingsPage := CreateInputDirPage(wpSelectDir, 'Choose Settings Folder',
    'Where should LGKeys save your settings?',
    'LGKeys keeps its settings in this folder as "' + SettingsFile + '". To use another folder, click Browse.',
    False, 'LGKeys');
  SettingsPage.Add('');
  SettingsPage.Values[0] := ExpandConstant('{param:SETTINGSDIR|' + OldSettings + '}');
  CompanionPage := CreateInputOptionPage(wpSelectTasks, 'LGTV Companion',
    'LGKeys needs this app to connect to your TV, and it is not on this PC yet.',
    'LGTV Companion is a free, separate app by Jörgen Persson. It pairs with your TV and keeps the connection details.' + #13#10#13#10 +
    'Installing it needs administrator approval and adds a background service to Windows. LGKeys itself needs neither.',
    True, False);
  CompanionPage.Add('Install LGTV Companion, using its official winget package');
  CompanionPage.Add('Not now, I will install it myself');
  CompanionPage.SelectedValueIndex := 0;
end;

function ShouldSkipPage(PageID: Integer): Boolean;
begin
  Result := (PageID = CompanionPage.ID) and not CompanionMissing;
end;

function CompanionWanted: Boolean;
var
  I: Integer;
begin
  if not WizardSilent then
    Result := CompanionPage.SelectedValueIndex = 0
  else
  begin
    Result := False;
    for I := 1 to ParamCount do
      if CompareText(ParamStr(I), '/INSTALLCOMPANION') = 0 then
        Result := True;
  end;
end;

procedure InstallCompanion;
var
  Code, Show: Integer;
begin
  WizardForm.StatusLabel.Caption := 'Installing LGTV Companion. Windows will ask for approval.';
  { Windows shows its approval prompt in front only for a visible program. }
  if WizardSilent then
    Show := SW_HIDE
  else
    Show := SW_SHOWNORMAL;
  if Exec(ExpandConstant('{localappdata}\Microsoft\WindowsApps\winget.exe'),
    'install --id JPersson77.LGTVCompanion -e --source winget --disable-interactivity',
    '', Show, ewWaitUntilTerminated, Code) then
    Log(Format('winget exited with code %d.', [Code]))
  else
    Log('winget could not start: ' + SysErrorMessage(Code));
end;

{ LGKeys is already in place here, so nothing below can undo it. }
procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    SaveSettingsFolder;
  if (CurStep = ssPostInstall) and MoveSignIn then
    RegWriteStringValue(HKCU, RunKey, 'LGKeys', ExpandConstant('"{app}\LGKeys.exe" --tray'));
  if (CurStep = ssPostInstall) and CompanionMissing then
  begin
    if CompanionWanted then
    begin
      InstallCompanion;
      CompanionFailed := CompanionMissing;
    end;
    if CompanionMissing then
      Log('LGTV Companion is not installed. Get it from {#CompanionUrl}');
  end;
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  if CurPageID = wpFinished then
    if CompanionFailed then
      WizardForm.FinishedLabel.Caption := 'LGKeys is installed, but LGTV Companion could not be installed. ' +
        'LGKeys cannot control your TV without it. You can get it from its download page and pair your TV there.'
    else if CompanionMissing then
      WizardForm.FinishedLabel.Caption := 'LGKeys is installed, but LGTV Companion is not. ' +
        'LGKeys cannot control your TV until you install LGTV Companion and pair your TV there.'
    else
      WizardForm.FinishedLabel.Caption := 'LGKeys is installed. ' +
        'If your TV is not paired yet, open LGTV Companion and add it there first.';
end;

function CloseLGKeys: Boolean;
var
  I: Integer;
begin
  if FindWindowByClassName(PanelClass) <> 0 then
  begin
    PostMessage(FindWindowByClassName(PanelClass), QuitMessage, 0, 0);
    for I := 1 to 50 do
      if FindWindowByClassName(PanelClass) <> 0 then
        Sleep(100);
    Sleep(500); { Let the process release its file. }
  end;
  Result := FindWindowByClassName(PanelClass) = 0;
end;

{ Tries the folder itself, because its permissions may differ from its parent's. }
function CanWriteTo(Folder: String): Boolean;
var
  Existing, Probe: String;
begin
  Existing := Folder;
  while not DirExists(Existing) and (ExtractFileDir(Existing) <> Existing) do
    Existing := ExtractFileDir(Existing);
  Result := IsAbsolute(Folder) and ForceDirectories(Folder);
  if Result then
  begin
    Probe := GenerateUniqueName(Folder, '.tmp');
    Result := SaveStringToFile(Probe, '', False);
    DeleteFile(Probe);
  end;
  { Leave no empty folders behind. }
  while CompareText(Folder, Existing) <> 0 do
  begin
    RemoveDir(Folder);
    Folder := ExtractFileDir(Folder);
  end;
end;

function NextButtonClick(CurPageID: Integer): Boolean;
var
  Folder: String;
begin
  Result := True;
  if CurPageID = wpSelectDir then
    Folder := RemoveBackslashUnlessRoot(WizardDirValue)
  else if CurPageID = SettingsPage.ID then
    Folder := ChosenSettingsFolder
  else
    Exit;
  Result := CanWriteTo(Folder);
  if Result then
    Exit;
  if (CurPageID = SettingsPage.ID) and (CompareText(Folder, OldSettings) = 0) and RegValueExists(HKCU, OwnKey, SettingsValue) then
    Result := WizardSilent or (MsgBox('LGKeys cannot reach the folder that holds your settings now:' + #13#10#13#10 +
      Folder + #13#10#13#10 + 'Keep using it anyway? Choose No to pick another folder.', mbConfirmation, MB_YESNO) = IDYES)
  else
    SuppressibleMsgBox('LGKeys runs without administrator rights, and it cannot write to this folder:' + #13#10#13#10 +
      Folder + #13#10#13#10 + 'Choose another folder, such as one in your user folder.', mbError, MB_OK, IDOK);
end;

function UpdateReadyMemo(Space, NewLine, MemoUserInfoInfo, MemoDirInfo, MemoTypeInfo, MemoComponentsInfo,
  MemoGroupInfo, MemoTasksInfo: String): String;
begin
  Result := MemoDirInfo + NewLine + NewLine + 'Settings folder:' + NewLine + Space + ChosenSettingsFolder;
  if CompanionMissing then
  begin
    Result := Result + NewLine + NewLine + 'LGTV Companion:' + NewLine + Space;
    if CompanionWanted then
      Result := Result + 'Install with winget (asks for administrator approval)'
    else
      Result := Result + 'Do not install';
  end;
  if MemoTasksInfo <> '' then
    Result := Result + NewLine + NewLine + MemoTasksInfo;
end;

{ A copy in another folder would stay behind without an entry in Installed apps. }
function RemoveCopyElsewhere: String;
var
  Key, Folder, Uninstaller, Command: String;
  Code: Integer;
begin
  Result := '';
  Key := 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{F7A4944C-8782-41A7-97B2-02B660D28CAD}_is1';
  if not RegQueryStringValue(HKCU, Key, 'InstallLocation', Folder) or
    not RegQueryStringValue(HKCU, Key, 'UninstallString', Uninstaller) then
    Exit;
  Folder := RemoveBackslashUnlessRoot(Folder);
  Uninstaller := RemoveQuotes(Uninstaller);
  if (CompareText(Folder, RemoveBackslashUnlessRoot(WizardDirValue)) = 0) or not FileExists(Uninstaller) then
    Exit;
  if RegQueryStringValue(HKCU, RunKey, 'LGKeys', Command) then
    MoveSignIn := CompareText(Command, '"' + Folder + '\LGKeys.exe" --tray') = 0;
  if not Exec(Uninstaller, '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART', '', SW_HIDE, ewWaitUntilTerminated, Code) or (Code <> 0) then
    Result := 'The copy of LGKeys in ' + Folder + ' could not be removed. Remove it in Windows Settings, then try again.';
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  if not CloseLGKeys then
    Result := 'LGKeys is still running. Right-click its tray icon, choose Exit LGKeys, then try again.'
  else
    Result := RemoveCopyElsewhere;
end;

function InitializeUninstall: Boolean;
begin
  Result := CloseLGKeys;
  if not Result then
    SuppressibleMsgBox('LGKeys is still running. Right-click its tray icon, choose Exit LGKeys, then try again.',
      mbError, MB_OK, IDOK);
end;

{ Deletes only what LGKeys made. The folder may hold other files of the person's. }
procedure DeleteSettings;
var
  Folder: String;
begin
  Folder := SavedSettingsFolder;
  if IsAbsolute(Folder) then
  begin
    DeleteFile(AddBackslash(Folder) + SettingsFile);
    RemoveDir(Folder); { Does nothing unless it is empty. }
  end;
  RegDeleteKeyIncludingSubkeys(HKCU, OwnKey);
end;

{ Remove the sign-in entry only when it starts this copy. Settings stay unless the
  person says otherwise, and LGTV Companion is left alone. }
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Command: String;
begin
  if CurUninstallStep <> usUninstall then
    Exit;
  if RegQueryStringValue(HKCU, RunKey, 'LGKeys', Command) then
    if CompareText(Command, ExpandConstant('"{app}\LGKeys.exe" --tray')) = 0 then
      RegDeleteValue(HKCU, RunKey, 'LGKeys');
  if not UninstallSilent then
    if MsgBox('Delete your saved LGKeys settings too?' + #13#10#13#10 +
      'Choose No to keep them for the next time you install LGKeys.', mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
      DeleteSettings;
end;
