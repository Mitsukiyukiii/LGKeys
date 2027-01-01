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
Tree 'simple'
Press 'Settings'; Shot 'real-settings'; Tree 'settings'
Press 'Light'; Shot 'real-light'
"light saved: $((Get-ItemProperty HKCU:\Software\LGKeys -ErrorAction SilentlyContinue).LightAppearance)"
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
Press 'Snap slider to 10s'; "snap saved: $((Get-ItemProperty HKCU:\Software\LGKeys).SnapSlider)"; Press 'Dark'; "dark saved: $((Get-ItemProperty HKCU:\Software\LGKeys).LightAppearance)"; Shot 'real-dark'
Press 'System'; "system saved as: [$((Get-ItemProperty HKCU:\Software\LGKeys).LightAppearance)]"; Shot 'real-system'
Stop-Process -Id $p.Id
