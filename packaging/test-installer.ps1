# Checks the portable copy, then install, upgrade, both folders and uninstall.
param([Parameter(Mandatory)] [string] $Dist, [string] $Pictures)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'test-common.ps1')
$shortcut = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\LGKeys.lnk'
$settings = Join-Path $env:APPDATA 'LGKeys'
$file = 'LGKeys settings.json'
$custom = Join-Path $env:USERPROFILE 'My apps\LGKeys here'
$mine = Join-Path $env:USERPROFILE 'My settings'
$entry = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{F7A4944C-8782-41A7-97B2-02B660D28CAD}_is1'
$tvs = Join-Path $env:LOCALAPPDATA 'LGKeys'

$portable = Join-Path $env:RUNNER_TEMP 'portable'
Expand-Archive (Get-Item "$Dist\*-portable-x64.zip").FullName $portable -Force
$version = (Get-Item "$portable\LGKeys.exe").VersionInfo.ProductVersion
$setupInfo = (Get-Item "$Dist\*-setup-x64.exe").VersionInfo
Assert ($version -match '^\d+\.\d+\.\d+$') 'Missing major.minor.patch on the portable app'
Assert ($setupInfo.ProductVersion.Trim() -eq $version) 'Setup and portable versions disagree'
$p = Start-Process "$portable\LGKeys.exe" -PassThru
Wait-Panel $true
Stop-Process -Id $p.Id
Wait-Panel $false
# It saved its settings, which would hide whether Setup writes any.
Remove-Item $settings -Recurse -ErrorAction SilentlyContinue

Install-Quietly @('/TASKS=startup')
Assert (Test-Path $shortcut) 'The Start menu shortcut is missing'
Assert ((Get-Value $run LGKeys) -eq "`"$app\LGKeys.exe`" --tray") "Wrong sign-in entry: $(Get-Value $run LGKeys)"
Assert ((Get-Value $entry DisplayName) -eq 'LGKeys') 'LGKeys has no entry in Installed apps'
Assert ((Get-Value $entry DisplayVersion) -eq $version) 'Installed apps shows a different version'
Assert ((Get-Item "$app\LGKeys.exe").VersionInfo.FileVersion -eq $version) 'Installed file version differs'
Assert ((Get-Value $own SettingsFolder) -eq $settings) "Wrong default settings folder: $(Get-Value $own SettingsFolder)"
Assert (Test-Path $settings) 'Setup did not create the default settings folder'
Assert (-not (Test-Path "$settings\$file")) 'Setup wrote a settings file'
Write-Output 'PASS default install'

# An upgrade must close the running copy.
Start-Process "$app\LGKeys.exe"
Wait-Panel $true
Install-Quietly @()
Wait-Panel $false

# So must an uninstall, which also removes everything it added except settings.
Start-Process "$app\LGKeys.exe"
Wait-Panel $true
[IO.File]::WriteAllText("$settings\$file", 'first')
New-Item -ItemType Directory $tvs -Force | Out-Null
[IO.File]::WriteAllText("$tvs\TVs.json", 'paired')
[IO.File]::WriteAllText("$tvs\TVs.old1.json", 'damaged')
Uninstall-Quietly
Wait-Panel $false
Assert (-not (Test-Path $app)) 'The app folder is still there'
Assert (-not (Test-Path $shortcut)) 'The Start menu shortcut is still there'
Assert (-not (Get-Value $run LGKeys)) 'The sign-in entry is still there'
Assert (-not (Test-Path $entry)) 'The Installed apps entry is still there'
Assert ((Get-Content "$settings\$file" -Raw) -eq 'first') 'A silent uninstall did not keep the settings'
Assert ((Get-Content "$tvs\TVs.json" -Raw) -eq 'paired') 'A silent uninstall did not keep the saved TVs'
Write-Output 'PASS upgrade, and silent uninstall that keeps settings'

# Leave a sign-in entry alone when it belongs to another copy.
Install-Quietly @()
Set-ItemProperty $run LGKeys '"C:\Other\LGKeys.exe" --tray'
Uninstall-Quietly
Assert ((Get-Value $run LGKeys) -eq '"C:\Other\LGKeys.exe" --tray') 'Another copy lost its sign-in entry'
Remove-ItemProperty $run LGKeys

# Choose both folders, after one that cannot be written to.
$locked = Join-Path $env:RUNNER_TEMP 'locked'
New-Item -ItemType Directory $locked | Out-Null
icacls $locked /deny "$env:USERNAME`:(OI)(CI)(W,AD,WD)" | Out-Null
New-Item -ItemType Directory $mine | Out-Null
[IO.File]::WriteAllText("$mine\diary.txt", 'mine')
$pages = Use-Wizard 'custom' $custom $mine "$locked\LGKeys"
Assert ($wizard[0] -match 'LGKeys version \d') "The first page lacks the version: $($wizard[0])"
Assert (($pages -join ' ') -eq 'welcome folder settings tasks companion ready finished') "Unexpected pages: $($pages -join ', ')"
Assert (Test-Path "$custom\LGKeys.exe") 'LGKeys is not in the chosen folder'
Assert (-not (Test-Path $app)) 'LGKeys is also in the default folder'
Assert ((Get-Value $own SettingsFolder) -eq $mine) 'The chosen settings folder was not saved'
Assert ((Get-Content "$mine\$file" -Raw) -eq 'first') 'The settings were not copied to the new folder'
Assert ((Get-Content "$settings\$file" -Raw) -eq 'first') 'The old settings file is gone'
Write-Output "PASS wizard with both folders chosen, and a folder it cannot write to refused"
Write-Output $wizard

foreach ($option in "/DIR=`"$locked\LGKeys`"", "/SETTINGSDIR=`"$locked\LGKeys`"", '/SETTINGSDIR=relative') {
    $code = Invoke-Setup @($option)
    Assert ($code -ne 0) "Setup accepted $option"
}
Assert ((Get-Value $own SettingsFolder) -eq $mine) 'A refused install changed the settings folder'
Write-Output "PASS silent install refuses folders it cannot use, last with exit code $code"

[IO.File]::WriteAllText("$mine\$file", 'second')
Install-Quietly @() $custom
Assert ((Get-Value $own SettingsFolder) -eq $mine) 'An upgrade forgot the settings folder'
Assert ((Get-Content "$mine\$file" -Raw) -eq 'second') 'An upgrade changed the settings'
# Going back must not overwrite the file that is already there.
Install-Quietly @("/SETTINGSDIR=`"$settings`"") $custom
Assert ((Get-Content "$settings\$file" -Raw) -eq 'first') 'Setup overwrote a settings file'
Install-Quietly @("/SETTINGSDIR=`"$mine`"") $custom

# A folder that is away for now, such as on an unplugged drive, stays chosen.
Set-ItemProperty $own SettingsFolder 'Q:\Away\LGKeys'
Install-Quietly @() $custom
Assert ((Get-Value $own SettingsFolder) -eq 'Q:\Away\LGKeys') 'Setup replaced a settings folder it could not reach'
$new = Join-Path $mine 'new\LGKeys'
Install-Quietly @("/SETTINGSDIR=`"$new`"") $custom
Assert (Test-Path $new) 'A silent install did not create the chosen settings folder'
Install-Quietly @("/SETTINGSDIR=`"$mine`"") $custom
Write-Output 'PASS upgrade keeps both folders, even one it cannot reach, and never overwrites settings'

# Moving the app takes its sign-in entry along and leaves no second copy.
Set-ItemProperty $run LGKeys "`"$custom\LGKeys.exe`" --tray"
Install-Quietly @("/DIR=`"$app`"")
for ($i = 0; $i -lt 50 -and (Test-Path $custom); $i++) { Start-Sleep -Milliseconds 200 }
Assert (-not (Test-Path $custom)) "The old copy is still there: $((Get-ChildItem $custom -Force -ErrorAction SilentlyContinue).Name)"
Assert ((Get-Value $run LGKeys) -eq "`"$app\LGKeys.exe`" --tray") 'The sign-in entry did not move'
Assert ((Get-Value $own SettingsFolder) -eq $mine) 'Moving the app lost the settings folder'
Write-Output 'PASS moving to another program folder'

Use-Uninstaller 'uninstall-keep' $app $false
Assert ((Get-Content "$mine\$file" -Raw) -eq 'second') 'The settings were deleted without a yes'
Assert ((Get-Value $own SettingsFolder) -eq $mine) 'The settings folder was forgotten'
Assert ((Get-Content "$tvs\TVs.json" -Raw) -eq 'paired') 'The saved TVs were deleted without a yes'
Write-Output 'PASS interactive uninstall keeps settings by default'

Install-Quietly @()
[IO.File]::WriteAllText("$mine\LGKeys settings (damaged).json", 'old')
[IO.File]::WriteAllText("$tvs\notes.txt", 'mine')
Use-Uninstaller 'uninstall-delete' $app $true
Assert (-not (Test-Path "$mine\$file")) 'The settings file is still there'
Assert (-not (Test-Path "$mine\LGKeys settings (damaged).json")) 'The damaged copy is still there'
Assert ((Get-Content "$mine\diary.txt" -Raw) -eq 'mine') 'An unrelated file was deleted'
Assert (((Get-ChildItem $tvs).Name -join ' ') -eq 'notes.txt') "Left in the folder of saved TVs: $((Get-ChildItem $tvs).Name)"
Assert (-not (Test-Path $own)) 'The registry settings are still there'
Assert (Test-Path "$settings\$file") 'A settings file in another folder was deleted'
Write-Output 'PASS interactive uninstall deletes only the settings file and saved TVs'

# Empty folders go too.
Remove-Item "$tvs\notes.txt"
Install-Quietly @()
Use-Uninstaller 'uninstall-empty' $app $true
Assert (-not (Test-Path $settings)) 'The empty settings folder is still there'
Assert (-not (Test-Path $tvs)) 'The empty folder of saved TVs is still there'
icacls $locked /remove:d $env:USERNAME | Out-Null
Remove-Item $mine, $locked -Recurse -Force
Write-Output '::notice::Installer test passed: portable, install, upgrade, folders and uninstall.'
