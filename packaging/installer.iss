; Per-user installer. It needs no administrator access. LGTV Companion does, so its
; own package asks for that, and only after the person chose to add it.
; /DIR="path" and /SETTINGSDIR="path" choose the two folders. A silent install adds
; LGTV Companion only with /INSTALLCOMPANION.
; Built by build-installer.ps1, which passes Version, Stage and OutDir.
#define CompanionUrl "https://github.com/JPersson77/LGTVCompanion/releases/latest"

[Setup]
AppId={{F7A4944C-8782-41A7-97B2-02B660D28CAD}
AppName=LGKeys
AppVersion={#Version}
VersionInfoVersion={#Version}.0
VersionInfoTextVersion={#Version}
VersionInfoProductTextVersion={#Version}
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
WelcomeLabel2=[name/ver] is a pre-release for testing. It lets you adjust your LG TV's brightness with a slider or keyboard shortcuts.%n%nYou can pair your TV directly in LGKeys. LGTV Companion is optional.
ConfirmUninstall=Remove %1?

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
Filename: "{#CompanionUrl}"; Description: "Open the LGTV Companion download page"; Flags: shellexec nowait postinstall skipifsilent; Check: CompanionFailed

[Code]
const
  PanelClass = 'LGKeys.BrightnessPanel';
  QuitMessage = $8005; { QUIT in src/win/mod.rs }
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';
  OwnKey = 'Software\LGKeys';
  SettingsValue = 'SettingsFolder'; { Read by LGKeys, like the file name. }
  SettingsFile = 'LGKeys settings.json';
  DamagedFile = 'LGKeys settings (damaged).json'; { A copy LGKeys keeps. }
  TVsFolder = '{localappdata}\LGKeys'; { Also in src/win/mod.rs. }

var
  SettingsPage: TWizardPage;
  SettingsEdit: TNewEdit;
  CompanionPage: TInputOptionWizardPage;
  OldSettings: String;
  MoveSignIn, CompanionTried: Boolean;

function CompanionMissing: Boolean;
begin
  Result := not FileExists(ExpandConstant('{commonpf64}\LGTV Companion\LGTVcli.exe')) and
    not RegKeyExists(HKLM64, 'SYSTEM\CurrentControlSet\Services\LGTVsvc');
end;

function CompanionFailed: Boolean;
begin
  Result := CompanionTried and CompanionMissing;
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
  Result := RemoveBackslashUnlessRoot(SettingsEdit.Text);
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

function InitializeSetup: Boolean;
var
  Folder: String;
begin
  Folder := ExpandConstant('{param:SETTINGSDIR}');
  Result := (Folder = '') or IsAbsolute(Folder);
  if not Result then
    SuppressibleMsgBox('/SETTINGSDIR needs a full path.', mbError, MB_OK, IDOK);
end;

procedure BrowseSettings(Sender: TObject);
var
  Folder: String;
begin
  Folder := SettingsEdit.Text;
  if BrowseForFolder('Choose a folder for the LGKeys settings.', Folder, True) then
    SettingsEdit.Text := Folder;
end;

{ Setup's own folder page refuses a saved folder on a drive that is away. }
procedure CreateSettingsPage;
var
  Words: TNewStaticText;
  Browse: TNewButton;
begin
  SettingsPage := CreateCustomPage(wpSelectDir, 'Choose Settings Folder', 'Where should LGKeys save its settings?');
  Words := TNewStaticText.Create(SettingsPage);
  Words.Parent := SettingsPage.Surface;
  Words.Caption := 'The file is called "' + SettingsFile + '".';
  Browse := TNewButton.Create(SettingsPage);
  Browse.Parent := SettingsPage.Surface;
  Browse.Caption := WizardForm.DirBrowseButton.Caption;
  Browse.Width := WizardForm.DirBrowseButton.Width;
  Browse.Height := WizardForm.DirBrowseButton.Height;
  Browse.Left := SettingsPage.SurfaceWidth - Browse.Width;
  Browse.Top := Words.Top + Words.Height + ScaleY(12);
  Browse.OnClick := @BrowseSettings;
  SettingsEdit := TNewEdit.Create(SettingsPage);
  SettingsEdit.Parent := SettingsPage.Surface;
  SettingsEdit.Width := Browse.Left - ScaleX(10);
  SettingsEdit.Top := Browse.Top + (Browse.Height - SettingsEdit.Height) div 2;
  SettingsEdit.Text := ExpandConstant('{param:SETTINGSDIR|' + OldSettings + '}');
end;

procedure InitializeWizard;
begin
  OldSettings := SavedSettingsFolder;
  CreateSettingsPage;
  CompanionPage := CreateInputOptionPage(wpSelectTasks, 'LGTV Companion (Optional)',
    'LGKeys works without it.',
    'A separate app by Jörgen Persson. It turns your TV on and off with your PC, and lets LGKeys control older TVs.' + #13#10#13#10 +
    'Windows will ask for administrator approval.',
    False, False);
  CompanionPage.Add('Install LGTV Companion');
end;

function ShouldSkipPage(PageID: Integer): Boolean;
begin
  Result := (PageID = CompanionPage.ID) and not CompanionMissing;
end;

function CompanionWanted: Boolean;
var
  I: Integer;
begin
  Result := not WizardSilent and CompanionPage.Values[0];
  if WizardSilent then
    for I := 1 to ParamCount do
      if CompareText(ParamStr(I), '/INSTALLCOMPANION') = 0 then
        Result := True;
  Result := Result and CompanionMissing;
end;

{ LGKeys is already in place here, and whatever happens below, Setup exits with 0. }
procedure InstallCompanion;
var
  Code, Show: Integer;
begin
  CompanionTried := True;
  WizardForm.StatusLabel.Caption := 'Installing LGTV Companion...';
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
  if CompanionMissing then
    Log('LGTV Companion was not installed. Get it from {#CompanionUrl}');
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  if (CurPageID = wpFinished) and CompanionFailed then
    WizardForm.FinishedLabel.Caption := 'LGKeys is installed. LGTV Companion could not be installed.';
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    SaveSettingsFolder;
  if (CurStep = ssPostInstall) and MoveSignIn then
    RegWriteStringValue(HKCU, RunKey, 'LGKeys', ExpandConstant('"{app}\LGKeys.exe" --tray'));
  if (CurStep = ssPostInstall) and CompanionWanted then
    InstallCompanion;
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
  if not IsAbsolute(Folder) then
  begin
    SuppressibleMsgBox('Enter a full path, such as C:\LGKeys.', mbError, MB_OK, IDOK);
    Result := False;
    Exit;
  end;
  Result := CanWriteTo(Folder);
  if Result then
    Exit;
  if (CurPageID = SettingsPage.ID) and (CompareText(Folder, OldSettings) = 0) and RegValueExists(HKCU, OwnKey, SettingsValue) then
    Result := WizardSilent or (MsgBox('LGKeys cannot reach your settings folder now. Keep using it?' + #13#10#13#10 + Folder, mbConfirmation, MB_YESNO) = IDYES)
  else
    SuppressibleMsgBox('LGKeys cannot write to this folder without administrator rights. Choose another one.' + #13#10#13#10 + Folder, mbError, MB_OK, IDOK);
end;

function UpdateReadyMemo(Space, NewLine, MemoUserInfoInfo, MemoDirInfo, MemoTypeInfo, MemoComponentsInfo,
  MemoGroupInfo, MemoTasksInfo: String): String;
begin
  Result := MemoDirInfo + NewLine + NewLine + 'Settings folder:' + NewLine + Space + ChosenSettingsFolder;
  if MemoTasksInfo <> '' then
    Result := Result + NewLine + NewLine + MemoTasksInfo;
  if CompanionWanted then
    Result := Result + NewLine + NewLine + 'Also install:' + NewLine + Space + 'LGTV Companion';
end;

{ A copy in another folder would stay behind without an entry in Installed apps. }
function RemoveCopyElsewhere: String;
var
  Key, Folder, Uninstaller, Command: String;
  Code, I: Integer;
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
  { The uninstaller deletes itself a moment after it ends. }
  for I := 1 to 50 do
    if FileExists(Uninstaller) then
      Sleep(100);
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

{ The TVs paired by LGKeys, and copies it kept of a file it could not read. }
procedure DeleteTVs;
var
  Folder: String;
  Found: TFindRec;
begin
  Folder := ExpandConstant(TVsFolder);
  DeleteFile(Folder + '\TVs.json');
  if FindFirst(Folder + '\TVs.old*.json', Found) then
  begin
    repeat
      DeleteFile(Folder + '\' + Found.Name);
    until not FindNext(Found);
    FindClose(Found);
  end;
  RemoveDir(Folder);
end;

{ Deletes only what LGKeys made. The folders may hold other files of the person's. }
procedure DeleteSettings;
var
  Folder: String;
begin
  Folder := SavedSettingsFolder;
  if IsAbsolute(Folder) then
  begin
    DeleteFile(AddBackslash(Folder) + SettingsFile);
    DeleteFile(AddBackslash(Folder) + DamagedFile);
    RemoveDir(Folder); { Does nothing unless it is empty. }
  end;
  DeleteTVs;
  RegDeleteKeyIncludingSubkeys(HKCU, OwnKey);
end;

{ Remove the sign-in entry only when it starts this copy. Settings stay unless the
  person says otherwise. }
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
    if MsgBox('Delete your LGKeys settings and saved TVs too?', mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
      DeleteSettings;
end;
