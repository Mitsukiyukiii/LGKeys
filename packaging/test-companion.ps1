# Checks the optional LGTV Companion step in Setup. It installs the real app with
# winget, so it runs only on a disposable CI machine.
param([Parameter(Mandatory)] [string] $Dist, [string] $Pictures)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'test-common.ps1')
$folder = Join-Path $env:ProgramFiles 'LGTV Companion'
$config = Join-Path $env:ProgramData 'LGTV Companion\config.json'
$winget = Join-Path $env:LOCALAPPDATA 'Microsoft\WindowsApps\winget.exe'

# Everything that would change if Setup touched an installed copy.
function Get-Companion {
    $service = Get-CimInstance Win32_Service -Filter "Name='LGTVsvc'"
    if (-not $service -and -not (Test-Path $folder)) { return 'none' }
    $version = Get-ChildItem 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall' |
        Where-Object { $_.GetValue('DisplayName') -eq 'LGTV Companion' } | ForEach-Object { $_.GetValue('DisplayVersion') }
    $files = (Get-ChildItem $folder -Recurse -File | Sort-Object FullName |
        ForEach-Object { "$($_.Name) $($_.Length) $($_.LastWriteTimeUtc.Ticks)" }) -join ';'
    "$version|$($service.State)|$($service.ProcessId)|$files"
}
function Show-Companion([string] $State) { ($State -split '\|')[0..1] -join ', ' }
function Remove-Companion {
    & $winget uninstall --id JPersson77.LGTVCompanion -e --source winget --disable-interactivity | Out-Host
    for ($i = 0; $i -lt 50 -and (Get-Companion) -ne 'none'; $i++) { Start-Sleep -Milliseconds 200 }
    Assert ((Get-Companion) -eq 'none') 'Could not remove LGTV Companion'
}

Assert ((Get-Companion) -eq 'none') 'LGTV Companion is already on this machine'
Assert (Test-Path $winget) 'winget is not on this machine'
# Leftovers of an earlier test must not count here.
Remove-Item $own -Recurse -ErrorAction SilentlyContinue

Install-Quietly @("/DIR=`"$app`"")
Assert ((Get-Companion) -eq 'none') 'A silent install added LGTV Companion without being asked'
Uninstall-Quietly
Write-Output 'PASS silent: LGKeys installed, Companion left out'

$pages = Use-Wizard 'without'
Assert ($pages -contains 'companion') 'The wizard did not offer LGTV Companion'
Assert ((Get-Companion) -eq 'none') 'The default still installed LGTV Companion'
Assert ((Get-Content $log -Raw) -notmatch 'winget (exited|could)') 'The default still ran winget'
Uninstall-Quietly
Write-Output 'PASS wizard as it comes: LGKeys installed, exit code 0, winget not run'
Write-Output $wizard

# Without its package source winget starts and then fails.
& $winget source remove --name winget --disable-interactivity | Out-Host
Install-Quietly @('/INSTALLCOMPANION')
Assert ((Get-Companion) -eq 'none') 'LGTV Companion was installed without a package source'
$code = [regex]::Match((Get-Content $log -Raw), 'winget exited with code (-?\d+)').Groups[1].Value
Assert ($code -and $code -ne '0') "Expected winget to fail, got '$code'"
Uninstall-Quietly
Use-Wizard 'failed' -Companion | Out-Null
Assert ($wizard[-1] -match 'LGTV Companion could not be installed') "The last page does not mention the failure: $($wizard[-1])"
Uninstall-Quietly
& $winget source reset --force --disable-interactivity | Out-Host
Write-Output "PASS winget failed (code $code): LGKeys still installed, exit code 0"

Rename-Item $winget 'winget.off'
try { Install-Quietly @('/INSTALLCOMPANION') }
finally { Rename-Item (Join-Path (Split-Path $winget) 'winget.off') 'winget.exe' }
Assert ((Get-Content $log -Raw) -match 'winget could not start') 'Expected winget to be missing'
Uninstall-Quietly
Write-Output 'PASS winget missing: LGKeys still installed'

# An older copy must stay exactly as it is, service process included.
& $winget install --id JPersson77.LGTVCompanion -e --version 5.7.0 --source winget --disable-interactivity | Out-Host
Start-Sleep -Seconds 5
$before = Get-Companion
Assert ($before -like '5.7.0|Running|*') "LGTV Companion 5.7.0 did not install: $(Show-Companion $before)"
Install-Quietly @('/INSTALLCOMPANION')
Assert ((Get-Companion) -eq $before) "Setup changed the installed LGTV Companion: $(Show-Companion (Get-Companion))"
Assert ((Get-Content $log -Raw) -notmatch 'winget (exited|could)') 'Setup ran winget although LGTV Companion was there'
$pages = Use-Wizard 'present'
Assert ($pages -notcontains 'companion') 'The wizard offered LGTV Companion although it was there'
Assert ((Get-Companion) -eq $before) 'The wizard changed the installed LGTV Companion'
Write-Output $wizard
# Stands in for a saved pairing. The service reads it only when it starts.
[IO.File]::WriteAllText($config, '{"LGTV Companion":{"Version":3}}')
Uninstall-Quietly
Assert ((Get-Companion) -eq $before) 'Uninstalling LGKeys changed LGTV Companion'
Assert ((Get-Content $config -Raw) -eq '{"LGTV Companion":{"Version":3}}') 'Uninstalling LGKeys changed the Companion settings'
Write-Output "PASS already installed: $(Show-Companion $before) untouched by installing and uninstalling LGKeys"
Remove-Companion

Install-Quietly @('/INSTALLCOMPANION')
$after = Get-Companion
Assert ($after -match '^\d+\.\d+\.\d+\|Running\|') "LGTV Companion is not running: $(Show-Companion $after)"
Write-Output "PASS missing, silent with /INSTALLCOMPANION: $(Show-Companion $after)"
Remove-Companion
Assert (Test-Path "$app\LGKeys.exe") 'Removing LGTV Companion removed LGKeys'
Start-Process "$app\LGKeys.exe"
Wait-Panel $true
Uninstall-Quietly
Write-Output 'PASS Companion removed first: LGKeys still opens'

Use-Wizard 'with' -Companion | Out-Null
$after = Get-Companion
Assert ($after -match '^\d+\.\d+\.\d+\|Running\|') "LGTV Companion is not running: $(Show-Companion $after)"
Uninstall-Quietly
Assert ((Get-Companion) -ne 'none') 'Uninstalling LGKeys removed LGTV Companion'
Write-Output "PASS chosen in the wizard, then LGKeys removed: $(Show-Companion $after) still there"
Remove-Companion
Write-Output '::notice::LGTV Companion setup test passed.'
