# Runs install.ps1 the way people will, against a local server instead of GitHub.
param([Parameter(Mandatory)] [string] $Setup)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'common.ps1')
Initialize-TestMachine

function Assert([bool] $Condition, [string] $Message) { if (-not $Condition) { throw $Message } }

$site = (New-Item -ItemType Directory -Force (Join-Path $env:RUNNER_TEMP 'install-site')).FullName
Copy-Item $Setup "$site\setup.exe"
$hash = (Get-FileHash "$site\setup.exe").Hash
$base = 'http://localhost:8123'
$source = [IO.File]::ReadAllText((Join-Path (Split-Path $PSScriptRoot -Parent) 'install.ps1'))

# Each page is the real script with only the address and hash replaced.
function Write-Page([string] $Name, [string] $File, [string] $Sha256) {
    $text = [regex]::Replace($source, '(?m)^    \$url = .*$', "    `$url = '$base/$File'")
    $text = [regex]::Replace($text, '(?m)^    \$sha256 = .*$', "    `$sha256 = '$Sha256'")
    Assert ($text -ne $source) 'install.ps1 was not changed for the test'
    [IO.File]::WriteAllText("$site\$Name", $text)
}
Write-Page 'good.ps1' 'setup.exe' $hash
Write-Page 'changed.ps1' 'setup.exe' ('0' * 64)
Write-Page 'missing.ps1' 'none.exe' $hash
Write-Page 'unreleased.ps1' 'setup.exe' ''

$server = Start-Job -ArgumentList $site {
    param($site)
    $listener = New-Object Net.HttpListener
    $listener.Prefixes.Add('http://localhost:8123/')
    $listener.Start()
    while ($true) {
        $context = $listener.GetContext()
        $file = Join-Path $site $context.Request.Url.AbsolutePath.TrimStart('/')
        if (Test-Path $file -PathType Leaf) {
            $bytes = [IO.File]::ReadAllBytes($file)
            $context.Response.ContentType = if ($file -like '*.ps1') { 'text/plain; charset=utf-8' } else { 'application/octet-stream' }
            $context.Response.OutputStream.Write($bytes, 0, $bytes.Length)
        } else { $context.Response.StatusCode = 404 }
        $context.Response.Close()
    }
}
for ($i = 0; $i -lt 50; $i++) {
    try { Invoke-WebRequest "$base/good.ps1" -UseBasicParsing | Out-Null; break } catch { Start-Sleep -Milliseconds 200 }
}

function Invoke-OneLiner([string] $Shell, [string] $Page) {
    $ErrorActionPreference = 'Continue'
    $output = & $Shell -NoProfile -Command "irm $base/$Page | iex" 2>&1 | Out-String
    $left = @(Get-ChildItem ([IO.Path]::GetTempPath()) -Filter 'LGKeys-install-*').Count
    Assert ($left -eq 0) "$Page left its download behind"
    @{ Code = $LASTEXITCODE; Output = $output -replace '\s+', ' ' }
}

$app = Join-Path $env:LOCALAPPDATA 'Programs\LGKeys'
try {
    $refusals = @{ 'changed.ps1' = 'does not match'; 'missing.ps1' = '404'; 'unreleased.ps1' = 'not been released' }
    foreach ($shell in 'powershell', 'pwsh') {
        foreach ($page in $refusals.Keys) {
            $run = Invoke-OneLiner $shell $page
            Assert ($run.Code -ne 0 -and $run.Output -match $refusals[$page]) "$shell $page gave $($run.Code): $($run.Output)"
            Assert (-not (Test-Path $app)) "$shell $page installed LGKeys"
        }
    }

    # The second run upgrades the copy that the first one left open.
    foreach ($shell in 'powershell', 'pwsh') {
        $before = @(Get-Process LGKeys -ErrorAction SilentlyContinue).Id
        $run = Invoke-OneLiner $shell 'good.ps1'
        Assert ($run.Code -eq 0) "$shell install gave $($run.Code): $($run.Output)"
        Wait-Panel $true
        $now = @(Get-Process LGKeys)
        Assert ($now.Count -eq 1 -and $now[0].Id -notin $before) "$shell did not restart LGKeys"
        Assert ($now[0].Path -eq "$app\LGKeys.exe") "Wrong copy is open: $($now[0].Path)"
    }

    $p = Start-Process "$app\unins000.exe" '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -PassThru
    if (-not $p.WaitForExit(60000)) { throw 'The uninstaller did not finish' }
    for ($i = 0; $i -lt 50 -and (Test-Path $app); $i++) { Start-Sleep -Milliseconds 200 }
    Assert (-not (Test-Path $app)) 'The app folder is still there'
}
finally { Stop-Job $server; Remove-Job $server -Force }
Write-Output "::notice::One-line install test passed for $hash."
