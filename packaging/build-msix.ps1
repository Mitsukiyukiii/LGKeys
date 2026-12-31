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

. (Join-Path $PSScriptRoot 'common.ps1')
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

Write-Logo 50 (Join-Path $assets.FullName 'StoreLogo.png')
Write-Logo 44 (Join-Path $assets.FullName 'Square44x44Logo.png')
Write-Logo 150 (Join-Path $assets.FullName 'Square150x150Logo.png')
Write-Logo 300 (Join-Path (Resolve-Path $OutDir) 'StoreListingLogo-300.png')

Copy-Licenses $licenses.FullName

$makeappx = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\makeappx.exe" |
    Sort-Object { [version]$_.Directory.Parent.Name } | Select-Object -Last 1
if (-not $makeappx) { throw 'makeappx.exe not found. Install the Windows SDK.' }
$msix = Join-Path (Resolve-Path $OutDir) "LGKeys-$Version-x64.msix"
& $makeappx.FullName pack /o /d $stage /p $msix
if ($LASTEXITCODE) { throw "makeappx failed with exit code $LASTEXITCODE" }
Write-Output $msix
