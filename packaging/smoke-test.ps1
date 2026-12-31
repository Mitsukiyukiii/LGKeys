# Installs a throwaway-signed copy of the package and checks that it opens.
# It trusts a temporary certificate, so it runs only on a disposable CI machine.
param([Parameter(Mandatory)] [string] $Msix, [string] $Publisher = 'CN=LGKeys-Test')
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true') { throw 'Run this only in GitHub Actions.' }

$copy = Join-Path $env:RUNNER_TEMP 'smoke.msix'
Copy-Item $Msix $copy -Force
$cert = New-SelfSignedCertificate -Type Custom -Subject $Publisher -KeyUsage DigitalSignature `
    -CertStoreLocation Cert:\CurrentUser\My `
    -TextExtension @('2.5.29.37={text}1.3.6.1.5.5.7.3.3', '2.5.29.19={text}')
$cer = Join-Path $env:RUNNER_TEMP 'smoke.cer'
Export-Certificate -Cert $cert -FilePath $cer | Out-Null
Import-Certificate -FilePath $cer -CertStoreLocation Cert:\LocalMachine\TrustedPeople | Out-Null
$signtool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\signtool.exe" |
    Sort-Object { [version]$_.Directory.Parent.Name } | Select-Object -Last 1
& $signtool.FullName sign /fd SHA256 /sha1 $cert.Thumbprint $copy
if ($LASTEXITCODE) { throw 'signtool failed' }

# LGKeys opens its panel only when Companion's config exists. No TV is involved.
$config = Join-Path $env:ProgramData 'LGTV Companion\config.json'
New-Item -ItemType Directory -Force (Split-Path $config) | Out-Null
[IO.File]::WriteAllText($config, '{}')

Add-AppxPackage $copy
$package = Get-AppxPackage | Where-Object Publisher -EQ $Publisher
if (-not $package) { throw 'Package did not install' }
Start-Process "shell:AppsFolder\$($package.PackageFamilyName)!App"

Add-Type -Namespace Smoke -Name User32 -MemberDefinition @"
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowW(string cls, string title);
"@
$window = [IntPtr]::Zero
for ($i = 0; $i -lt 40 -and $window -eq [IntPtr]::Zero; $i++) {
    Start-Sleep -Milliseconds 500
    $window = [Smoke.User32]::FindWindowW('LGKeys.BrightnessPanel', $null)
}
$process = Get-Process LGKeys -ErrorAction SilentlyContinue
if ($window -eq [IntPtr]::Zero) { throw "No panel appeared. Running: $([bool]$process)" }
if ($process.Path -notlike "$($package.InstallLocation)\*") { throw "Unexpected path: $($process.Path)" }
Write-Output "::notice::Smoke test passed: the installed package opened its panel."
Stop-Process -Id $process.Id
Remove-AppxPackage $package.PackageFullName
