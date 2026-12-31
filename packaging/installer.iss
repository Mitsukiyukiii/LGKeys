; Per-user installer. It needs no administrator access.
; Built by build-installer.ps1, which passes Version, Stage and OutDir.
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
WelcomeLabel2=This will install [name/ver] on your computer.%n%nLGKeys requires LGTV Companion, with your TV already paired as Device1.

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

[Code]
const
  PanelClass = 'LGKeys.BrightnessPanel';
  QuitMessage = $8005; { QUIT in src/win/mod.rs }
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';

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
