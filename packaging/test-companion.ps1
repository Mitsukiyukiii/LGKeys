# Checks how Setup handles LGTV Companion. It installs the real app with winget,
# so it runs only on a disposable CI machine. Run it after test-installer.ps1.
param([Parameter(Mandatory)] [string] $Dist, [string] $Pictures)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'common.ps1')
Initialize-TestMachine
Add-Type -AssemblyName System.Windows.Forms, System.Drawing, UIAutomationClient, UIAutomationTypes

$setup = (Get-Item "$Dist\*-setup-x64.exe").FullName
$app = Join-Path $env:LOCALAPPDATA 'Programs\LGKeys'
$folder = Join-Path $env:ProgramFiles 'LGTV Companion'
$winget = Join-Path $env:LOCALAPPDATA 'Microsoft\WindowsApps\winget.exe'
$log = Join-Path $env:RUNNER_TEMP 'setup.log'
function Assert([bool] $Condition, [string] $Message) { if (-not $Condition) { throw $Message } }

function Install-Quietly([string[]] $Options) {
    $p = Start-Process $setup (@('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', "/LOG=`"$log`"") + $Options) -PassThru
    if (-not $p.WaitForExit(300000)) { throw 'Setup did not finish' }
    Assert ($p.ExitCode -eq 0) "Setup exited with code $($p.ExitCode)"
    Assert (Test-Path "$app\LGKeys.exe") 'LGKeys was not installed'
}
function Uninstall-LGKeys {
    $p = Start-Process "$app\unins000.exe" '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -PassThru
    if (-not $p.WaitForExit(60000)) { throw 'The uninstaller did not finish' }
    for ($i = 0; $i -lt 50 -and (Test-Path $app); $i++) { Start-Sleep -Milliseconds 200 }
    Assert (-not (Test-Path $app)) 'LGKeys is still there'
}
# Everything that would change if Setup touched an installed copy.
function Get-Companion {
    $service = Get-CimInstance Win32_Service -Filter "Name='LGTVsvc'"
    if (-not $service -and -not (Test-Path $folder)) { return 'none' }
    $version = (Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*' |
        Where-Object { $_.PSObject.Properties['DisplayName'] -and $_.DisplayName -eq 'LGTV Companion' }).DisplayVersion
    $files = (Get-ChildItem $folder -Recurse -File | Sort-Object FullName |
        ForEach-Object { "$($_.Name) $($_.Length) $($_.LastWriteTimeUtc.Ticks)" }) -join ';'
    "$version|$($service.State)|$($service.ProcessId)|$files"
}
function Show-Companion([string] $State) { ($State -split '\|')[0..1] -join ', ' }
function Remove-Companion {
    & $winget uninstall --id JPersson77.LGTVCompanion -e --source winget --disable-interactivity | Out-Host
    for ($i = 0; $i -lt 50 -and (Get-Companion) -ne 'none'; $i++) { Start-Sleep -Milliseconds 200 }
    Assert ((Get-Companion) -eq 'none') 'Could not remove LGTV Companion between tests'
}
function Save-Picture([string] $Name) {
    if (-not $Pictures) { return }
    $bounds = [Windows.Forms.Screen]::PrimaryScreen.Bounds
    $bitmap = New-Object Drawing.Bitmap $bounds.Width, $bounds.Height
    [Drawing.Graphics]::FromImage($bitmap).CopyFromScreen(0, 0, 0, 0, $bitmap.Size)
    $bitmap.Save((Join-Path (Resolve-Path $Pictures) "$Name.png"), [Drawing.Imaging.ImageFormat]::Png)
    $bitmap.Dispose()
}

# Clicks through the real wizard the way a person would.
function Use-Wizard([string] $Name, [bool] $Accept) {
    $automation = [Windows.Automation.AutomationElement]
    $byClass = New-Object Windows.Automation.PropertyCondition $automation::ClassNameProperty, 'TWizardForm'
    $isButton = New-Object Windows.Automation.PropertyCondition $automation::ClassNameProperty, 'TNewButton'
    $p = Start-Process $setup "/LOG=`"$log`"" -PassThru
    $asked = $false
    $seen = @()
    for ($i = 0; $i -lt 600 -and -not $p.HasExited; $i++) {
        Start-Sleep -Milliseconds 500
        try {
            $window = $automation::RootElement.FindFirst('Children', $byClass)
            if (-not $window) { continue }
            $text = ($window.FindAll('Descendants', [Windows.Automation.Condition]::TrueCondition) |
                Where-Object { -not $_.Current.IsOffscreen } | ForEach-Object { $_.Current.Name }) -join ' | '
            $next = $window.FindAll('Descendants', $isButton) | Where-Object {
                $_.Current.IsEnabled -and -not $_.Current.IsOffscreen -and $_.Current.Name -match '^&?(Next|Install|Finish)' } |
                Select-Object -First 1
            if (-not $next) { continue }
            if ($text -match 'needs this app to connect' -and -not $asked) {
                $asked = $true
                if (-not $Accept) {
                    $window.SetFocus()
                    [Windows.Forms.SendKeys]::SendWait('{DOWN}')
                    [Windows.Forms.SendKeys]::SendWait(' ')
                    Start-Sleep -Milliseconds 300
                }
                Save-Picture "setup-$Name-choice"
            }
            $label = $next.Current.Name
            $seen += $label
            if ($label -match 'Finish') { Save-Picture "setup-$Name-finished" }
            $next.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()
        } catch [Windows.Automation.ElementNotAvailableException] { continue }
    }
    Assert $p.HasExited "The wizard did not finish. Buttons used: $($seen -join ', '). Last page: $text"
    Assert ($p.ExitCode -eq 0) "Setup exited with code $($p.ExitCode)"
    Assert $asked 'The wizard never asked about LGTV Companion'
    Assert (Test-Path "$app\LGKeys.exe") 'LGKeys was not installed'
    # The last page opens LGKeys, and the download page when Companion is missing.
    Start-Sleep -Seconds 3
    Get-Process LGKeys, msedge -ErrorAction SilentlyContinue | Stop-Process -Force
    Start-Sleep -Seconds 1
}

Assert ((Get-Companion) -eq 'none') 'LGTV Companion is already on this machine'
Assert (Test-Path $winget) 'winget is not on this machine'

Install-Quietly @()
Assert ((Get-Companion) -eq 'none') 'A silent install added LGTV Companion without being asked'
Assert ((Get-Content $log -Raw) -match 'LGTV Companion is not installed\. Get it from https') 'The log does not point to the download page'
Uninstall-LGKeys
Write-Output 'PASS missing, silent: LGKeys installed, LGTV Companion left out'

Use-Wizard 'declined' $false
Assert ((Get-Companion) -eq 'none') 'Declining still installed LGTV Companion'
Assert ((Get-Content $log -Raw) -notmatch 'winget') 'Declining still ran winget'
Uninstall-LGKeys
Write-Output 'PASS declined in the wizard: LGKeys installed, winget not run'

# A package source that is switched off makes winget start and then fail.
& $winget source remove --name winget --disable-interactivity | Out-Host
Install-Quietly @('/INSTALLCOMPANION')
Assert ((Get-Companion) -eq 'none') 'LGTV Companion was installed without a package source'
$code = [regex]::Match((Get-Content $log -Raw), 'winget exited with code (-?\d+)').Groups[1].Value
Assert ($code -and $code -ne '0') "Expected winget to fail, got '$code'"
Uninstall-LGKeys
& $winget source reset --force --disable-interactivity | Out-Host
Write-Output "PASS winget failed (code $code): LGKeys still installed"

Rename-Item $winget 'winget.off'
try { Install-Quietly @('/INSTALLCOMPANION') }
finally { Rename-Item (Join-Path (Split-Path $winget) 'winget.off') 'winget.exe' }
Assert ((Get-Content $log -Raw) -match 'winget could not start') 'Expected winget to be missing'
Uninstall-LGKeys
Write-Output 'PASS winget missing: LGKeys still installed'

# An older copy must stay exactly as it is, service process included.
& $winget install --id JPersson77.LGTVCompanion -e --version 5.7.0 --source winget --disable-interactivity | Out-Host
Start-Sleep -Seconds 5
$before = Get-Companion
Assert ($before -like '5.7.0|Running|*') "LGTV Companion 5.7.0 did not install: $(Show-Companion $before)"
Install-Quietly @('/INSTALLCOMPANION')
Assert ((Get-Companion) -eq $before) "Setup changed the installed LGTV Companion: $(Show-Companion (Get-Companion))"
Assert ((Get-Content $log -Raw) -notmatch 'winget') 'Setup ran winget although LGTV Companion was there'
Uninstall-LGKeys
Assert ((Get-Companion) -eq $before) 'Uninstalling LGKeys changed LGTV Companion'
Write-Output "PASS already installed: $(Show-Companion $before) untouched by install and uninstall"
Remove-Companion

Install-Quietly @('/INSTALLCOMPANION')
$after = Get-Companion
Assert ($after -match '^\d+\.\d+\.\d+\|Running\|') "LGTV Companion is not running: $(Show-Companion $after)"
Write-Output "PASS missing, silent with /INSTALLCOMPANION: $(Show-Companion $after)"
Uninstall-LGKeys
Remove-Companion

Use-Wizard 'accepted' $true
$after = Get-Companion
Assert ($after -match '^\d+\.\d+\.\d+\|Running\|') "LGTV Companion is not running: $(Show-Companion $after)"
Uninstall-LGKeys
Assert ((Get-Companion) -ne 'none') 'Uninstalling LGKeys removed LGTV Companion'
Write-Output "PASS accepted in the wizard, then LGKeys uninstalled: $(Show-Companion $after) still there"
Remove-Companion
Write-Output '::notice::LGTV Companion setup test passed.'
