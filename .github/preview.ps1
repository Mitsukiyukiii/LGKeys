# Temporary: opens the real app without a TV, uses it through UI Automation
# (what screen readers use), takes pictures and measures it.
$ErrorActionPreference = 'Continue'
. ./packaging/common.ps1
Initialize-TestMachine
Add-Type -AssemblyName System.Drawing, UIAutomationClient, UIAutomationTypes
Get-ChildItem target/screens/*.bmp -ErrorAction SilentlyContinue | ForEach-Object {
    $b = [Drawing.Image]::FromFile($_.FullName)
    $b.Save("$pwd\ci-out\$($_.BaseName).png", [Drawing.Imaging.ImageFormat]::Png); $b.Dispose()
}
$exe = Get-Item target/release/LGKeys.exe
"size: $([math]::Round($exe.Length / 1MB, 2)) MB"
function Shot($name) {
    $r = [Windows.Forms.Screen]::PrimaryScreen.Bounds
    $b = New-Object Drawing.Bitmap $r.Width, $r.Height
    [Drawing.Graphics]::FromImage($b).CopyFromScreen(0, 0, 0, 0, $b.Size)
    $b.Save("$pwd\ci-out\$name.png", [Drawing.Imaging.ImageFormat]::Png)
}
Add-Type -AssemblyName System.Windows.Forms
function Memory($when) {
    $p.Refresh()
    "$when`: private $([math]::Round($p.PrivateMemorySize64 / 1MB, 1)) MB, working set $([math]::Round($p.WorkingSet64 / 1MB, 1)) MB, cpu $([math]::Round($p.TotalProcessorTime.TotalSeconds, 2)) s"
}
# Tray only first.
$p = Start-Process $exe.FullName '--tray' -PassThru
Start-Sleep 4
Memory 'tray only'
Start-Process $exe.FullName -Wait   # a second copy asks the first to open
Start-Sleep 12
"alive after open: $(-not $p.HasExited)"
Memory 'open'
Shot 'real-simple'
$root = [Windows.Automation.AutomationElement]::RootElement
$byPid = New-Object Windows.Automation.PropertyCondition ([Windows.Automation.AutomationElement]::ProcessIdProperty), $p.Id
function Tree($title) {
    "--- $title"
    foreach ($w in $root.FindAll('Children', $byPid)) {
        "window '$($w.Current.Name)' $($w.Current.BoundingRectangle)"
        foreach ($e in $w.FindAll('Descendants', [Windows.Automation.Condition]::TrueCondition)) {
            "  $($e.Current.ControlType.ProgrammaticName -replace 'ControlType\.') '$($e.Current.Name)' focus=$($e.Current.IsKeyboardFocusable) $($e.Current.BoundingRectangle)"
        }
    }
}
function Press($name) {
    $c = New-Object Windows.Automation.PropertyCondition ([Windows.Automation.AutomationElement]::NameProperty), $name
    $e = $root.FindFirst('Children', $byPid).FindAll('Descendants', $c) | Where-Object { $_.Current.ControlType -ne [Windows.Automation.ControlType]::Text } | Select-Object -First 1
    if (-not $e) { return "press ${name}: not found" }
    foreach ($id in [Windows.Automation.InvokePattern]::Pattern, [Windows.Automation.TogglePattern]::Pattern, [Windows.Automation.SelectionItemPattern]::Pattern) {
        $o = $null
        if ($e.TryGetCurrentPattern($id, [ref]$o)) {
            if ($o -is [Windows.Automation.InvokePattern]) { $o.Invoke() }
            elseif ($o -is [Windows.Automation.TogglePattern]) { $o.Toggle() } else { $o.Select() }
            Start-Sleep 1
            return "press ${name}: ok"
        }
    }
    "press ${name}: no pattern. type $($e.Current.ControlType.ProgrammaticName), patterns: $(($e.GetSupportedPatterns() | ForEach-Object ProgrammaticName) -join ', ')"
}
$store = "$env:APPDATA\LGKeys\LGKeys settings.json"
function Look { (Get-Content $store -Raw -ErrorAction SilentlyContinue | ConvertFrom-Json).appearance }
Tree 'simple'
Press 'Settings'; Shot 'real-settings'; Tree 'settings'
Press 'Light'; Shot 'real-light'
"light saved: $(Look)"
$run = { (Get-ItemProperty HKCU:\Software\Microsoft\Windows\CurrentVersion\Run -ErrorAction SilentlyContinue).LGKeys }
Press 'Start when I sign in'; "run key: $(& $run)"
Press 'Start when I sign in'; "run key: $(& $run)"
Press 'TV connection'; Shot 'real-tv'
Press 'Switch TV, Choose a TV'; Shot 'real-dropdown'; [Windows.Forms.SendKeys]::SendWait('{ESC}'); Start-Sleep 1; Shot 'real-dropdown-closed'
Press 'Disconnect'; Shot 'real-disconnected'; Press 'Reconnect'; Shot 'real-reconnecting'
Press 'Advanced'; Shot 'real-advanced'; Press 'Settings'
Press 'Settings'; Shot 'real-closed-settings'
[Windows.Forms.SendKeys]::SendWait('{RIGHT}{RIGHT}'); Start-Sleep -Milliseconds 60; Shot 'real-arrow'
[Windows.Forms.SendKeys]::SendWait('{TAB}{TAB}'); Start-Sleep 1; Shot 'real-tab'
[Windows.Forms.SendKeys]::SendWait('{TAB 10} '); Start-Sleep 1; Shot 'real-key-settings'
[Windows.Forms.SendKeys]::SendWait(' '); Start-Sleep 1; Shot 'real-key-closed'
[Windows.Forms.SendKeys]::SendWait('{ESC}'); Start-Sleep 1
"alive after Esc: $(-not $p.HasExited)"; "windows after Esc: $(($root.FindAll('Children', $byPid) | ForEach-Object { $_.Current.ClassName }) -join ', ')"
Memory 'hidden again'
$before = $p.TotalProcessorTime.TotalSeconds; Start-Sleep 10; $p.Refresh()
"cpu over 10 s hidden: $([math]::Round($p.TotalProcessorTime.TotalSeconds - $before, 3)) s"
Start-Process $exe.FullName -Wait; Start-Sleep 2; Shot 'real-reopened'
Press 'Settings'; Press 'App'; Press 'Exit'; Start-Sleep 2
"exited: $($p.HasExited) code $($p.ExitCode)"
if (-not $p.HasExited) { Stop-Process -Id $p.Id }
$p = Start-Process $exe.FullName -PassThru; Start-Sleep 4
$byPid = New-Object Windows.Automation.PropertyCondition ([Windows.Automation.AutomationElement]::ProcessIdProperty), $p.Id
Press 'Settings'; Shot 'real-restarted-light'
Press 'Snap slider to 10s'; "snap saved: $((Get-ItemProperty HKCU:\Software\LGKeys).SnapSlider)"; Press 'Dark'; "dark saved: $(Look)"; Shot 'real-dark'
Press 'System'; "system saved as: $(Look)"; Shot 'real-system'
Stop-Process -Id $p.Id

# Hotkeys: change, refuse, cancel, save, export, import, reset.
'--- hotkeys'
# An appearance saved by 0.3.0 should carry over.
Remove-Item (Split-Path $store) -Recurse -ErrorAction SilentlyContinue
New-Item HKCU:\Software\LGKeys -Force | Out-Null
Set-ItemProperty HKCU:\Software\LGKeys LightAppearance 1 -Type DWord
$p = Start-Process $exe.FullName -PassThru; Start-Sleep 4
$byPid = New-Object Windows.Automation.PropertyCondition ([Windows.Automation.AutomationElement]::ProcessIdProperty), $p.Id
function Keys($keys, $wait = 1) { [Windows.Forms.SendKeys]::SendWait($keys); Start-Sleep $wait }
function Saved($what) {
    $text = Get-Content $store -Raw -Encoding UTF8 -ErrorAction SilentlyContinue
    if (-not $text) { return "${what}: nothing saved" }
    "${what}: $(($text | ConvertFrom-Json).appearance) " + ((($text | ConvertFrom-Json).profiles[0].hotkeys | ForEach-Object { "$($_.set)$(if ($_.lower) { "-$($_.lower)" })$(if ($_.raise) { "+$($_.raise)" })=$($_.keys)" }) -join ' ')
}
function Notes {
    $w = $root.FindFirst('Children', $byPid)
    'text: ' + (($w.FindAll('Descendants', [Windows.Automation.Condition]::TrueCondition) | Where-Object { $_.Current.Name -match 'hotkey|key|used|settings|file|import|export|Add' } | ForEach-Object { $_.Current.Name } | Select-Object -Unique) -join ' | ')
}
Press 'Settings'; Press 'Hotkeys'; Shot 'hk-start'; Tree 'hotkeys'
Press 'Brightness 30, Ctrl Alt 3'; Press 'Raise by 5'; Saved 'amount 35'
Press 'Change keys'; Shot 'hk-listening'; Keys 'a'; Notes; Keys '^c'; Notes
Keys '^%k'; Saved 'keys K'; Shot 'hk-changed'
Press 'Change keys'; Keys '^%4'; Notes; Shot 'hk-taken'; Saved 'after a taken key'
Press 'Change keys'; Keys '{ESC}'; "still open after Esc: $($null -ne $root.FindFirst('Children', $byPid))"
Press 'Change keys'; Press 'App'; Start-Sleep 1; Shot 'hk-left-tab'; Press 'Hotkeys'
Keys '^%k' 0; Start-Sleep -Milliseconds 100; Shot 'hk-used'
Press 'Brightness up, Ctrl Alt +'; Press 'Change keys'; Keys '{F15}'; Saved 'up F15'; Shot 'hk-up'
$file = Join-Path $env:TEMP 'lgkeys-export.json'; Remove-Item $file -ErrorAction SilentlyContinue
Press 'Export'; Start-Sleep 3; Shot 'hk-export'; Keys "$($file -replace '([~+^%(){}\[\]])', '{$1}'){ENTER}" 3
"exported: $(Test-Path $file)"; Get-Content $file -ErrorAction SilentlyContinue
Press 'Reset all'; Start-Sleep 1; Shot 'hk-reset'; Keys '{ENTER}'; Saved 'reset'
Press 'Import'; Start-Sleep 3; Keys "$($file -replace '([~+^%(){}\[\]])', '{$1}'){ENTER}" 3; Saved 'imported'; Shot 'hk-imported'
'{"app":"Other"}' | Set-Content $file
Press 'Import'; Start-Sleep 3; Keys "$($file -replace '([~+^%(){}\[\]])', '{$1}'){ENTER}" 3; Saved 'after a bad file'; Notes; Shot 'hk-bad-file'
Press 'App'; Press 'Exit'; Start-Sleep 2; "exited: $($p.HasExited)"
if (-not $p.HasExited) { Stop-Process -Id $p.Id }
$p = Start-Process $exe.FullName -PassThru; Start-Sleep 4
$byPid = New-Object Windows.Automation.PropertyCondition ([Windows.Automation.AutomationElement]::ProcessIdProperty), $p.Id
Shot 'hk-restarted'; Press 'Settings'; Press 'Hotkeys'; Press 'Reset brightness'; Saved 'restarted'
Stop-Process -Id $p.Id

'--- a chosen folder'
$folder = Join-Path $env:TEMP 'My LGKeys'; New-Item -ItemType Directory -Force $folder | Out-Null
Set-ItemProperty HKCU:\Software\LGKeys SettingsFolder $folder
$store = "$folder\LGKeys settings.json"
function Open { $script:p = Start-Process $exe.FullName -PassThru; Start-Sleep 4; $script:byPid = New-Object Windows.Automation.PropertyCondition ([Windows.Automation.AutomationElement]::ProcessIdProperty), $p.Id }
Open; Press 'Settings'; Press 'Hotkeys'; Press 'Raise by 5'; Saved 'chosen folder'; Stop-Process -Id $p.Id; Start-Sleep 1
Rename-Item $folder 'My LGKeys away'; Open; Shot 'hk-folder-gone'; Notes
Press 'Raise by 5'; Notes; "folder made again: $(Test-Path $folder)"
Rename-Item "$folder away" 'My LGKeys'; Press 'Raise by 5'; Notes; Shot 'hk-folder-back'; Saved 'folder back'
Stop-Process -Id $p.Id
