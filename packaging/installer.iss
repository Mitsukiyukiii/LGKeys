; Per-user installer. It needs no administrator access. LGTV Companion does, so
; its own package asks for that, and only after the person chose to install it.
; A silent install adds LGTV Companion only with /INSTALLCOMPANION.
; Built by build-installer.ps1, which passes Version, Stage and OutDir.
#define CompanionUrl "https://github.com/JPersson77/LGTVCompanion/releases/latest"

[Setup]
AppId={{F7A4944C-8782-41A7-97B2-02B660D28CAD}
AppName=LGKeys
AppVersion={#Version}
AppPublisher=Mitsukiyukiii
AppPublisherURL=https://github.com/Mitsukiyukiii/LGKeys
DefaultDirName={autopf}\LGKeys
DisableProgramGroupPage=yes
DisableWelcomePage=no
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.19041
OutputDir={#OutDir}
OutputBaseFilename=LGKeys-{#Version}-setup-x64
SetupIconFile={#Stage}\LGKeys.ico
UninstallDisplayIcon={app}\LGKeys.ico
WizardStyle=modern
; CloseLGKeys below handles a running copy.
CloseApplications=no

[Messages]
WelcomeLabel2=This will install [name/ver] on your computer.%n%nLGKeys is a personal project and is not ready for release. Things will break or change.%n%nIt connects to your TV through LGTV Companion, a separate app by Jörgen Persson. If you do not have it, Setup can install it too.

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

var
  CompanionPage: TInputOptionWizardPage;

function CompanionMissing: Boolean;
begin
  Result := not FileExists(ExpandConstant('{commonpf64}\LGTV Companion\LGTVcli.exe')) and
    not RegKeyExists(HKLM64, 'SYSTEM\CurrentControlSet\Services\LGTVsvc');
end;

procedure InitializeWizard;
begin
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
  if (CurStep = ssPostInstall) and CompanionMissing then
  begin
    if CompanionWanted then
      InstallCompanion;
    if CompanionMissing then
      Log('LGTV Companion is not installed. Get it from {#CompanionUrl}');
  end;
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  if CurPageID = wpFinished then
    if CompanionMissing then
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

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if not CloseLGKeys then
    Result := 'LGKeys is still running. Right-click its tray icon, choose Exit LGKeys, then try again.';
end;

function InitializeUninstall: Boolean;
begin
  Result := CloseLGKeys;
  if not Result then
    SuppressibleMsgBox('LGKeys is still running. Right-click its tray icon, choose Exit LGKeys, then try again.',
      mbError, MB_OK, IDOK);
end;

{ Remove the sign-in entry only when it starts this copy. }
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Command: String;
begin
  if CurUninstallStep = usUninstall then
    if RegQueryStringValue(HKCU, RunKey, 'LGKeys', Command) then
      if CompareText(Command, ExpandConstant('"{app}\LGKeys.exe" --tray')) = 0 then
        RegDeleteValue(HKCU, RunKey, 'LGKeys');
end;
