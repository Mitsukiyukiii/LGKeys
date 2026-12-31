# Builds the portable zip and the installer. Neither is signed.
param([Parameter(Mandatory)] [string] $Exe, [string] $OutDir = 'dist')
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'common.ps1')

$cargoToml = [IO.File]::ReadAllText((Join-Path (Split-Path $PSScriptRoot -Parent) 'Cargo.toml'))
$version = [regex]::Match($cargoToml, '(?m)^version = "([^"]+)"').Groups[1].Value
if (-not $version) { throw 'No version in Cargo.toml' }

$out = (New-Item -ItemType Directory -Force $OutDir).FullName
$stage = Join-Path $out 'installer-stage'
if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
New-Item -ItemType Directory -Force (Join-Path $stage 'Licenses') | Out-Null
Copy-Item $Exe (Join-Path $stage 'LGKeys.exe')
Copy-Licenses (Join-Path $stage 'Licenses')
Compress-Archive "$stage\*" (Join-Path $out "LGKeys-$version-portable-x64.zip") -Force
Write-LogoIcon (Join-Path $stage 'LGKeys.ico')

$iscc = Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 6\ISCC.exe'
if (-not (Test-Path $iscc)) { throw 'Inno Setup 6 not found.' }
& $iscc /Qp "/DVersion=$version" "/DStage=$stage" "/DOutDir=$out" (Join-Path $PSScriptRoot 'installer.iss')
if ($LASTEXITCODE) { throw "Inno Setup failed with exit code $LASTEXITCODE" }
