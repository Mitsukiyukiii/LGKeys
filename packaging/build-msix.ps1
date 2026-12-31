# Builds an unsigned MSIX. The Microsoft Store signs it after certification.
param(
    [Parameter(Mandatory)] [string] $Exe,
    [Parameter(Mandatory)] [string] $Version,
    [string] $IdentityName = 'LGKeys.Test',
    [string] $Publisher = 'CN=LGKeys-Test',
    [string] $PublisherDisplayName = 'LGKeys Test',
    [string] $DisplayName = 'LGKeys Test',
    [string] $OutDir = 'dist'
)
$ErrorActionPreference = 'Stop'
# Store rules: the first part cannot be 0 and the fourth must be 0.
if ($Version -notmatch '^[1-9]\d*\.\d+\.\d+\.0$') { throw "Invalid Store version: $Version" }

$root = Split-Path $PSScriptRoot -Parent
$stage = Join-Path $OutDir 'stage'
if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
$assets = New-Item -ItemType Directory -Force (Join-Path $stage 'Assets')
$licenses = New-Item -ItemType Directory -Force (Join-Path $stage 'Licenses')
Copy-Item $Exe (Join-Path $stage 'LGKeys.exe')

$xml = [IO.File]::ReadAllText((Join-Path $PSScriptRoot 'AppxManifest.xml'))
$values = @{ IdentityName = $IdentityName; Publisher = $Publisher; Version = $Version
    DisplayName = $DisplayName; PublisherDisplayName = $PublisherDisplayName }
foreach ($key in $values.Keys) {
    $xml = $xml.Replace("{$key}", [Security.SecurityElement]::Escape($values[$key]))
}
[IO.File]::WriteAllText((Join-Path (Resolve-Path $stage) 'AppxManifest.xml'), $xml)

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
Write-Sun 50 (Join-Path $assets.FullName 'StoreLogo.png')
Write-Sun 44 (Join-Path $assets.FullName 'Square44x44Logo.png')
Write-Sun 150 (Join-Path $assets.FullName 'Square150x150Logo.png')
Write-Sun 300 (Join-Path (Resolve-Path $OutDir) 'StoreListingLogo-300.png')

# Ship the notices for adapted code and linked crates.
Copy-Item (Join-Path $root 'third_party\LGTVCompanion\LICENSE') (Join-Path $licenses.FullName 'LGTVCompanion.txt')
$cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
$lock = [IO.File]::ReadAllText((Join-Path $root 'Cargo.lock'))
foreach ($m in [regex]::Matches($lock, 'name = "(json|windows[\w-]*)"\r?\nversion = "([^"]+)"')) {
    $crate = "$($m.Groups[1].Value)-$($m.Groups[2].Value)"
    $files = @(Get-ChildItem "$cargo\registry\src\*\$crate\*" -File | Where-Object Name -Match '^licen[sc]e')
    if (-not $files) { throw "No license file found for $crate" }
    foreach ($f in $files) { Copy-Item $f.FullName (Join-Path $licenses.FullName "$crate-$($f.Name).txt") }
}

$makeappx = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\makeappx.exe" |
    Sort-Object { [version]$_.Directory.Parent.Name } | Select-Object -Last 1
if (-not $makeappx) { throw 'makeappx.exe not found. Install the Windows SDK.' }
$msix = Join-Path (Resolve-Path $OutDir) "LGKeys-$Version-x64.msix"
& $makeappx.FullName pack /o /d $stage /p $msix
if ($LASTEXITCODE) { throw "makeappx failed with exit code $LASTEXITCODE" }
Write-Output $msix
