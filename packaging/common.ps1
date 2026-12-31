# Helpers shared by the packaging and test scripts.
# The same sun as the tray icon, drawn larger.
Add-Type -AssemblyName System.Drawing
function Write-Sun([int] $Size, [string] $Path) {
    $bitmap = New-Object Drawing.Bitmap $Size, $Size
    $g = [Drawing.Graphics]::FromImage($bitmap)
    $g.SmoothingMode = 'AntiAlias'
    $gold = [Drawing.Color]::FromArgb(255, 195, 77)
    $brush = New-Object Drawing.SolidBrush $gold
    $pen = New-Object Drawing.Pen $gold, ([single]($Size * 0.07))
    $pen.StartCap = $pen.EndCap = 'Round'
    $c = $Size / 2; $r = $Size * 0.21
    $g.FillEllipse($brush, [single]($c - $r), [single]($c - $r), [single](2 * $r), [single](2 * $r))
    for ($i = 0; $i -lt 8; $i++) {
        $x = [Math]::Cos($i * [Math]::PI / 4); $y = [Math]::Sin($i * [Math]::PI / 4)
        $g.DrawLine($pen, [single]($c + $x * $Size * 0.31), [single]($c + $y * $Size * 0.31),
            [single]($c + $x * $Size * 0.41), [single]($c + $y * $Size * 0.41))
    }
    $bitmap.Save($Path, [Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bitmap.Dispose()
}

# An icon file holding PNG images, which Windows Vista and later can read.
function Write-SunIcon([string] $Path) {
    $sizes = 16, 32, 48, 256
    $images = foreach ($size in $sizes) {
        $png = [IO.Path]::GetTempFileName()
        Write-Sun $size $png
        , [IO.File]::ReadAllBytes($png)
        Remove-Item $png
    }
    $out = New-Object IO.BinaryWriter ([IO.File]::Create($Path))
    $out.Write([uint16]0); $out.Write([uint16]1); $out.Write([uint16]$sizes.Count)
    $offset = 6 + 16 * $sizes.Count
    for ($i = 0; $i -lt $sizes.Count; $i++) {
        $side = [byte]($sizes[$i] % 256) # 0 means 256
        $out.Write($side); $out.Write($side); $out.Write([byte]0); $out.Write([byte]0)
        $out.Write([uint16]1); $out.Write([uint16]32)
        $out.Write([uint32]$images[$i].Length); $out.Write([uint32]$offset)
        $offset += $images[$i].Length
    }
    foreach ($image in $images) { $out.Write([byte[]]$image) }
    $out.Close()
}

# Ship the notices for adapted code and linked crates.
function Copy-Licenses([string] $Destination) {
    $root = Split-Path $PSScriptRoot -Parent
    Copy-Item (Join-Path $root 'LICENSE') (Join-Path $Destination 'LGKeys.txt')
    Copy-Item (Join-Path $root 'third_party\LGTVCompanion\LICENSE') (Join-Path $Destination 'LGTVCompanion.txt')
    $cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
    $lock = [IO.File]::ReadAllText((Join-Path $root 'Cargo.lock'))
    foreach ($m in [regex]::Matches($lock, 'name = "(json|windows[\w-]*)"\r?\nversion = "([^"]+)"')) {
        $crate = "$($m.Groups[1].Value)-$($m.Groups[2].Value)"
        $files = @(Get-ChildItem "$cargo\registry\src\*\$crate\*" -File | Where-Object Name -Match '^licen[sc]e')
        if (-not $files) { throw "No license file found for $crate" }
        foreach ($f in $files) { Copy-Item $f.FullName (Join-Path $Destination "$crate-$($f.Name).txt") }
    }
}

# LGKeys opens its panel only when Companion's config exists. No TV is involved.
# Tests write that file, so they run only on a disposable CI machine.
function Initialize-TestMachine {
    if ($env:GITHUB_ACTIONS -ne 'true') { throw 'Run this only in GitHub Actions.' }
    $config = Join-Path $env:ProgramData 'LGTV Companion\config.json'
    New-Item -ItemType Directory -Force (Split-Path $config) | Out-Null
    [IO.File]::WriteAllText($config, '{}')
    Add-Type -Namespace Smoke -Name User32 -MemberDefinition @"
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowW(string cls, string title);
"@
}

function Wait-Panel([bool] $Open) {
    for ($i = 0; $i -lt 100; $i++) {
        $found = [Smoke.User32]::FindWindowW('LGKeys.BrightnessPanel', [NullString]::Value) -ne [IntPtr]::Zero
        if ($found -eq $Open) { return }
        Start-Sleep -Milliseconds 200
    }
    $running = [bool](Get-Process LGKeys -ErrorAction SilentlyContinue)
    throw "Expected panel open: $Open. LGKeys running: $running"
}
