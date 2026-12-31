# Checks the portable copy, then install, upgrade and uninstall.
param([Parameter(Mandatory)] [string] $Dist)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'common.ps1')
Initialize-TestMachine

function Assert([bool] $Condition, [string] $Message) { if (-not $Condition) { throw $Message } }
function Invoke-Quietly([string] $File, [string[]] $Options) {
    $p = Start-Process $File (@('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART') + $Options) -PassThru
    if (-not $p.WaitForExit(60000)) { throw "$File did not finish" }
    Assert ($p.ExitCode -eq 0) "$File exited with code $($p.ExitCode)"
}
function Get-SignInCommand {
    (Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run').LGKeys
}

$portable = Join-Path $env:RUNNER_TEMP 'portable'
Expand-Archive (Get-Item "$Dist\*-portable-x64.zip").FullName $portable -Force
$p = Start-Process "$portable\LGKeys.exe" -PassThru
Wait-Panel $true
Stop-Process -Id $p.Id
Wait-Panel $false

$setup = (Get-Item "$Dist\*-setup-x64.exe").FullName
$app = Join-Path $env:LOCALAPPDATA 'Programs\LGKeys'
$shortcut = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\LGKeys.lnk'
Invoke-Quietly $setup @('/TASKS=startup')
Assert (Test-Path "$app\LGKeys.exe") 'LGKeys.exe was not installed'
Assert (Test-Path $shortcut) 'The Start menu shortcut is missing'
Assert ((Get-SignInCommand) -eq "`"$app\LGKeys.exe`" --tray") "Wrong sign-in entry: $(Get-SignInCommand)"

# An upgrade must close the running copy.
Start-Process "$app\LGKeys.exe"
Wait-Panel $true
Invoke-Quietly $setup @()
Wait-Panel $false

# So must an uninstall, which also removes everything it added.
Start-Process "$app\LGKeys.exe"
Wait-Panel $true
Invoke-Quietly "$app\unins000.exe" @()
Wait-Panel $false
for ($i = 0; $i -lt 50 -and (Test-Path $app); $i++) { Start-Sleep -Milliseconds 200 }
Assert (-not (Test-Path $app)) 'The app folder is still there'
Assert (-not (Test-Path $shortcut)) 'The Start menu shortcut is still there'
Assert (-not (Get-SignInCommand)) 'The sign-in entry is still there'

# Leave a sign-in entry alone when it belongs to another copy.
Invoke-Quietly $setup @()
$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
Set-ItemProperty $run LGKeys '"C:\Other\LGKeys.exe" --tray'
Invoke-Quietly "$app\unins000.exe" @()
for ($i = 0; $i -lt 50 -and (Test-Path $app); $i++) { Start-Sleep -Milliseconds 200 }
Assert ((Get-SignInCommand) -eq '"C:\Other\LGKeys.exe" --tray') 'Another copy lost its sign-in entry'
Remove-ItemProperty $run LGKeys
Write-Output '::notice::Installer test passed: portable, install, upgrade and uninstall.'
