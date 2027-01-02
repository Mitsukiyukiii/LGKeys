# Builds the portable zip and the installer. Neither is signed.
param([Parameter(Mandatory)] [string] $Exe, [string] $OutDir = 'dist')
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'common.ps1')

$manifest = Join-Path (Split-Path $PSScriptRoot -Parent) 'Cargo.toml'
$metadata = cargo metadata --locked --no-deps --format-version 1 --manifest-path $manifest | ConvertFrom-Json
if ($LASTEXITCODE) { throw 'Cannot read the LGKeys package version' }
$version = ($metadata.packages | Where-Object name -eq 'LGKeys').version
if (-not $version) { throw 'No LGKeys version in Cargo.toml' }
$info = (Get-Item -LiteralPath $Exe).VersionInfo
if ($info.ProductVersion -ne $version -or $info.FileVersion -ne $version -or $info.ProductName -ne 'LGKeys') {
    throw "Expected LGKeys $version. Rebuild the executable before packaging."
}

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
