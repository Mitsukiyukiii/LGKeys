# Helpers for the installer tests: install, uninstall and use the real windows.
. (Join-Path $PSScriptRoot 'common.ps1')
Initialize-TestMachine
Add-Type -AssemblyName System.Windows.Forms, System.Drawing, UIAutomationClient, UIAutomationTypes
Add-Type -Namespace Smoke -Name Edit -MemberDefinition @"
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr SendMessageW(IntPtr window, uint message, IntPtr wp, string text);
"@

$setup = (Get-Item "$Dist\*-setup-x64.exe").FullName
$app = Join-Path $env:LOCALAPPDATA 'Programs\LGKeys'
$log = Join-Path $env:RUNNER_TEMP 'setup.log'
$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$own = 'HKCU:\Software\LGKeys'
$automation = [Windows.Automation.AutomationElement]
$everything = [Windows.Automation.Condition]::TrueCondition

function Assert([bool] $Condition, [string] $Message) { if (-not $Condition) { throw $Message } }
function Get-Value([string] $Key, [string] $Name) {
    if (Test-Path $Key) { (Get-Item $Key).GetValue($Name) }
}
function Invoke-Setup([string[]] $Options) {
    $p = Start-Process $setup (@('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', "/LOG=`"$log`"") + $Options) -PassThru
    if (-not $p.WaitForExit(300000)) { throw 'Setup did not finish' }
    $p.ExitCode
}
function Install-Quietly([string[]] $Options, [string] $Folder = $app) {
    $code = Invoke-Setup $Options
    Assert ($code -eq 0) "Setup exited with code $code"
    Assert (Test-Path "$Folder\LGKeys.exe") "LGKeys was not installed in $Folder"
}
function Wait-Gone([string] $Folder) {
    for ($i = 0; $i -lt 100 -and (Test-Path "$Folder\unins000.exe"); $i++) { Start-Sleep -Milliseconds 200 }
    Assert (-not (Test-Path "$Folder\LGKeys.exe")) "LGKeys is still in $Folder"
    Assert (-not (Test-Path "$Folder\unins000.exe")) "The uninstaller is still in $Folder"
}
function Uninstall-Quietly([string] $Folder = $app) {
    $p = Start-Process "$Folder\unins000.exe" '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -PassThru
    if (-not $p.WaitForExit(60000)) { throw 'The uninstaller did not finish' }
    Wait-Gone $Folder
}
function Save-Picture([string] $Name) {
    if (-not $Pictures) { return }
    $bounds = [Windows.Forms.Screen]::PrimaryScreen.Bounds
    $bitmap = New-Object Drawing.Bitmap $bounds.Width, $bounds.Height
    [Drawing.Graphics]::FromImage($bitmap).CopyFromScreen(0, 0, 0, 0, $bitmap.Size)
    $bitmap.Save((Join-Path (Resolve-Path $Pictures) "$Name.png"), [Drawing.Imaging.ImageFormat]::Png)
    $bitmap.Dispose()
}
function Get-Shown($Window) {
    @($Window.FindAll('Descendants', $everything) | Where-Object { -not $_.Current.IsOffscreen })
}
function Press-Button($Button) {
    $Button.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()
}
# Waits for a message box and returns it.
function Wait-Box([string] $Text) {
    $byClass = New-Object Windows.Automation.PropertyCondition $automation::ClassNameProperty, '#32770'
    for ($i = 0; $i -lt 60; $i++) {
        Start-Sleep -Milliseconds 500
        # An owned box sits below its owner in the tree.
        $tops = @($automation::RootElement.FindAll('Children', $everything))
        $boxes = foreach ($top in $tops) {
            if ($top.Current.ClassName -eq '#32770') { $top } else { $top.FindAll('Children', $byClass) }
        }
        foreach ($box in $boxes) {
            if (((Get-Shown $box) | ForEach-Object { $_.Current.Name }) -join ' ' -match $Text) { return $box }
        }
    }
    Save-Picture 'missing-box'
    throw "No message box says '$Text'"
}
function Answer-Box($Box, [string] $Answer) {
    $button = Get-Shown $Box | Where-Object { $_.Current.Name -replace '&' -eq $Answer } | Select-Object -First 1
    Assert ([bool]$button) "The box has no $Answer button"
    Press-Button $button
}

# Clicks through the real wizard the way a person would. Returns the page names and
# leaves the words on each page in $script:wizard. Setup must always exit with 0.
function Use-Wizard([string] $Name, [string] $Folder, [string] $Settings, [bool] $Companion = $true, [string] $Refused) {
    $byClass = New-Object Windows.Automation.PropertyCondition $automation::ClassNameProperty, 'TWizardForm'
    $p = Start-Process $setup "/LOG=`"$log`"" -PassThru
    $pages = @()
    $script:wizard = @()
    $last = ''
    $text = ''
    for ($i = 0; $i -lt 800 -and -not $p.HasExited; $i++) {
        Start-Sleep -Milliseconds 400
        try {
            $window = $automation::RootElement.FindFirst('Children', $byClass)
            if (-not $window) { continue }
            $shown = Get-Shown $window
            $text = ($shown | ForEach-Object { $_.Current.Name }) -join ' | '
            $next = $shown | Where-Object { $_.Current.IsEnabled -and $_.Current.ClassName -eq 'TNewButton' -and
                $_.Current.Name -match '^&?(Next|Install|Finish)' } | Select-Object -First 1
            if (-not $next -or $text -eq $last) { continue }
            $page = switch -Regex ($text) {
                'Where should LGKeys be installed' { 'folder'; break }
                'Where should LGKeys save' { 'settings'; break }
                'needs this app to connect' { 'companion'; break }
                'additional tasks' { 'tasks'; break }
                'Ready to Install' { 'ready'; break }
                default { if ($next.Current.Name -match 'Finish') { 'finished' } else { 'welcome' } }
            }
            $typed = if ($page -eq 'folder') { $Folder } elseif ($page -eq 'settings') { $Settings }
            if ($typed) {
                $edit = $shown | Where-Object { $_.Current.ClassName -match 'Edit' } | Select-Object -First 1
                if ($Refused -and $page -eq 'folder') {
                    [Smoke.Edit]::SendMessageW([IntPtr]$edit.Current.NativeWindowHandle, 12, [IntPtr]::Zero, $Refused) | Out-Null
                    Press-Button $next
                    $box = Wait-Box 'cannot write to this folder'
                    Save-Picture "$Name-refused"
                    Answer-Box $box 'OK'
                    Start-Sleep -Milliseconds 500
                }
                [Smoke.Edit]::SendMessageW([IntPtr]$edit.Current.NativeWindowHandle, 12, [IntPtr]::Zero, $typed) | Out-Null
            }
            if ($page -eq 'companion' -and -not $Companion) {
                $window.SetFocus()
                [Windows.Forms.SendKeys]::SendWait('{DOWN}')
                [Windows.Forms.SendKeys]::SendWait(' ')
            }
            Start-Sleep -Milliseconds 300
            $pages += $page
            $labels = ($shown | Where-Object { $_.Current.ClassName -eq 'TNewStaticText' } | ForEach-Object { $_.Current.Name }) -join ' / '
            $script:wizard += "$($pages.Count). $page [$($next.Current.Name)] $labels"
            Save-Picture "$Name-$($pages.Count)-$page"
            # The same page can come back unchanged, so remember what was on it.
            $last = $text
            Press-Button $next
        } catch [Windows.Automation.ElementNotAvailableException] { continue }
    }
    if (-not $p.HasExited) { Save-Picture "$Name-stuck" }
    Assert $p.HasExited "The wizard did not finish. Pages: $($pages -join ', '). Last page: $text"
    Assert ($p.ExitCode -eq 0) "Setup exited with code $($p.ExitCode)"
    # The last page opens LGKeys, and the download page when Companion is missing.
    Start-Sleep -Seconds 3
    Get-Process LGKeys, msedge -ErrorAction SilentlyContinue | Stop-Process -Force
    Start-Sleep -Seconds 1
    $pages
}

# Uninstalls the way Installed apps does, and answers the question about settings.
function Use-Uninstaller([string] $Name, [string] $Folder, [bool] $DeleteSettings) {
    Start-Process "$Folder\unins000.exe"
    $box = Wait-Box 'Remove LGKeys'
    Save-Picture "$Name-1-confirm"
    Answer-Box $box 'Yes'
    $box = Wait-Box 'Delete your saved LGKeys settings'
    Save-Picture "$Name-2-settings"
    if ($DeleteSettings) { Answer-Box $box 'Yes' }
    else {
        # Enter takes the default button, which must keep them.
        $box.SetFocus()
        [Windows.Forms.SendKeys]::SendWait('{ENTER}')
    }
    Answer-Box (Wait-Box 'successfully removed') 'OK'
    Wait-Gone $Folder
}

# Opens the installed app and returns the words in its window.
function Read-Panel([string] $Folder, [string] $Picture) {
    $p = Start-Process "$Folder\LGKeys.exe" -PassThru
    Wait-Panel $true
    Start-Sleep -Seconds 4
    Save-Picture $Picture
    $byPid = New-Object Windows.Automation.PropertyCondition $automation::ProcessIdProperty, $p.Id
    $words = foreach ($window in $automation::RootElement.FindAll('Children', $byPid)) {
        $window.FindAll('Descendants', $everything) | ForEach-Object { $_.Current.Name }
    }
    Stop-Process -Id $p.Id
    Wait-Panel $false
    $words -join ' | '
}
