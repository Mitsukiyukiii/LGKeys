# Helpers shared by the packaging and test scripts.
# The LGKeys mark on a dark tile: a TV with radio waves on both sides.
# Shapes sit on the same 32 by 32 grid as src/win/logo.rs.
Add-Type -AssemblyName System.Drawing
function Write-Logo([int] $Size, [string] $Path) {
    $bitmap = New-Object Drawing.Bitmap $Size, $Size
    $g = [Drawing.Graphics]::FromImage($bitmap)
    $g.SmoothingMode = 'AntiAlias'
    $g.PixelOffsetMode = 'HighQuality'
    $g.ScaleTransform($Size / 32, $Size / 32)
    $color = { param($hex) [Drawing.ColorTranslator]::FromHtml($hex) }
    $block = {
        param($hex, [single]$x, [single]$y, [single]$w, [single]$h, [single]$r)
        $brush = New-Object Drawing.SolidBrush (& $color $hex)
        if ($r) {
            $shape = New-Object Drawing.Drawing2D.GraphicsPath
            [single]$d = 2 * $r
            $shape.AddArc($x, $y, $d, $d, 180, 90)
            $shape.AddArc([single]($x + $w - $d), $y, $d, $d, 270, 90)
            $shape.AddArc([single]($x + $w - $d), [single]($y + $h - $d), $d, $d, 0, 90)
            $shape.AddArc($x, [single]($y + $h - $d), $d, $d, 90, 90)
            $shape.CloseFigure()
            $g.FillPath($brush, $shape)
        } else { $g.FillRectangle($brush, $x, $y, $w, $h) }
    }
    # A wave on the left and its mirror image. $x is the center of the left circle.
    $waves = {
        param($hex, [single]$x, [single]$y, [single]$r, [single]$half)
        $pen = New-Object Drawing.Pen (& $color $hex), 2.6
        $pen.StartCap = $pen.EndCap = 'Round'
        [single]$d = 2 * $r
        $g.DrawArc($pen, [single]($x - $r), [single]($y - $r), $d, $d, [single](180 - $half), [single](2 * $half))
        $g.DrawArc($pen, [single](32 - $x - $r), [single]($y - $r), $d, $d, [single](-$half), [single](2 * $half))
    }
    & $block '#0e0f10' 0 0 32 32 5
    $g.TranslateTransform(2.5, 2.5)
    $g.ScaleTransform(0.844, 0.844)
    if ($Size -lt 64) {
        # One wave each side stays clear at small sizes.
        & $block '#f1f1ef' 7 8 18 13 1.5
        & $block '#f1f1ef' 11 23 10 2.5 0
        & $waves '#b9bcc0' 14.758 14.5 13 30
    } else {
        $g.TranslateTransform(16, 16)
        $g.ScaleTransform(0.88, 0.88)
        $g.TranslateTransform(-16, -15.5)
        & $block '#f1f1ef' 8.5 9 15 12 1.5
        & $block '#f1f1ef' 12 23 8 2 0
        & $waves '#b9bcc0' 13.594 15 9 30
        & $waves '#85898e' 14.689 15 15 32.23
    }
    $bitmap.Save($Path, [Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bitmap.Dispose()
}

# An icon file holding PNG images, which Windows Vista and later can read.
function Write-LogoIcon([string] $Path) {
    $sizes = 16, 32, 48, 256
    $images = foreach ($size in $sizes) {
        $png = [IO.Path]::GetTempFileName()
        Write-Logo $size $png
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

# Ship the notices for adapted code, the font and every crate linked into the app.
function Copy-Licenses([string] $Destination) {
    $root = Split-Path $PSScriptRoot -Parent
    Copy-Item (Join-Path $root 'LICENSE') (Join-Path $Destination 'LGKeys.txt')
    Copy-Item (Join-Path $root 'third_party\LGTVCompanion\LICENSE') (Join-Path $Destination 'LGTVCompanion.txt')
    Copy-Item (Join-Path $root 'ui\fonts\OFL.txt') (Join-Path $Destination 'Archivo font.txt')
    $cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
    $tree = & cargo tree --manifest-path (Join-Path $root 'Cargo.toml') --locked --edges normal `
        --target x86_64-pc-windows-msvc --prefix none --format '{p}|{l}|{r}'
    if ($LASTEXITCODE) { throw 'cargo tree failed' }
    # Many crates share one license text, so list each text once.
    $texts = [ordered]@{}
    foreach ($line in ($tree -replace ' \(\*\)$' | Sort-Object -Unique)) {
        if ($line -notmatch '^(\S+) v([^\s|]+)[^|]*\|([^|]*)\|(.*)$') { throw "Unexpected line: $line" }
        $name, $version, $license, $home_ = $Matches[1..4]
        if ($name -eq 'LGKeys') { continue }
        $folder = Get-Item "$cargo\registry\src\*\$name-$version" | Select-Object -First 1
        if (-not $folder) { throw "No source found for $name $version" }
        $files = @(Get-ChildItem -LiteralPath $folder.FullName -Recurse -File -Depth 1 |
            Where-Object Name -Match '^(licen[sc]e|copying|notice|copyright)')
        $text = ($files | Sort-Object FullName | ForEach-Object { [IO.File]::ReadAllText($_.FullName).Trim() }) -join "`r`n`r`n"
        if (-not $text) { $text = "License: $license. This crate ships no license file. Source: $home_" }
        if (-not $texts.Contains($text)) { $texts[$text] = @() }
        $texts[$text] += "$name $version ($license)"
    }
    if ($texts.Count -lt 5) { throw 'Too few dependency notices' }
    $rule = '=' * 78
    $all = foreach ($text in $texts.Keys) { "$rule`r`n$($texts[$text] -join "`r`n")`r`n$rule`r`n`r`n$text`r`n" }
    [IO.File]::WriteAllText((Join-Path $Destination 'Rust crates.txt'), ($all -join "`r`n"))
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
