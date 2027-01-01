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
    Assert ($text.Contains("`$url = '$base/$File'")) 'Expected a local download URL'
    Assert ($text.Contains("`$sha256 = '$Sha256'")) 'Expected the test hash'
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
if ($i -eq 50) {
    Stop-Job $server
    Remove-Job $server -Force
    throw 'The local installer test server did not start'
}

function Invoke-OneLiner([string] $Shell, [string] $Page) {
    $ErrorActionPreference = 'Continue'
    $output = & $Shell -NoProfile -Command "irm $base/$Page | iex" 2>&1 | Out-String
    $left = @(Get-ChildItem ([IO.Path]::GetTempPath()) -Filter 'LGKeys-install-*').Count
    Assert ($left -eq 0) "$Page left its download behind"
    @{ Code = $LASTEXITCODE; Output = $output -replace '\s+', ' ' }
}

Add-Type -Namespace Wizard -Name Native -MemberDefinition @"
public delegate bool EnumProc(IntPtr h, IntPtr l);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowW(string cls, string title);
[DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr h, EnumProc p, IntPtr l);
[DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassNameW(IntPtr h, System.Text.StringBuilder s, int n);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr SendMessageW(IntPtr h, uint m, IntPtr w, System.Text.StringBuilder s);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr SendMessageW(IntPtr h, uint m, IntPtr w, string s);
[DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
public static IntPtr Child(IntPtr parent, string cls, string text) {
    IntPtr found = IntPtr.Zero;
    EnumChildWindows(parent, (h, l) => {
        if (!IsWindowVisible(h)) return true;
        var name = new System.Text.StringBuilder(256); GetClassNameW(h, name, 256);
        var value = new System.Text.StringBuilder(512); SendMessageW(h, 0x0D, (IntPtr)512, value);
        if (name.ToString().IndexOf(cls) < 0) return true;
        if (text != null && !value.ToString().Replace("&", "").StartsWith(text)) return true;
        found = h; return false;
    }, IntPtr.Zero);
    return found;
}
"@

# Waits for a visible control in the wizard, or in another dialog, and returns it.
function Wait-Control([string] $Class, [string] $Text, [string] $Window = 'TWizardForm') {
    for ($i = 0; $i -lt 100; $i++) {
        $parent = [Wizard.Native]::FindWindowW($Window, [NullString]::Value)
        if ($parent -ne [IntPtr]::Zero) {
            $wanted = if ($Text) { $Text } else { [NullString]::Value }
            $control = [Wizard.Native]::Child($parent, $Class, $wanted)
            if ($control -ne [IntPtr]::Zero) { return $control }
        }
        Start-Sleep -Milliseconds 200
    }
    throw "The wizard did not show $Class '$Text'"
}
function Push-Button([string] $Text, [string] $Window = 'TWizardForm') {
    $button = Wait-Control 'Button' $Text $Window
    [void][Wizard.Native]::PostMessageW($button, 0xF5, [IntPtr]::Zero, [IntPtr]::Zero) # BM_CLICK
    Start-Sleep -Milliseconds 700
}
function Start-Wizard([string] $Shell) {
    $script:log = Join-Path $env:RUNNER_TEMP "wizard-$([guid]::NewGuid()).txt"
    $p = Start-Process $Shell '-NoProfile', '-Command', "`"irm $base/good.ps1 | iex`"" -PassThru -RedirectStandardOutput $script:log
    $null = $p.Handle # Keeps the exit code readable.
    $p
}
function Wait-Wizard($Process, [string] $Expected) {
    if (-not $Process.WaitForExit(60000)) { throw 'The one-liner did not finish' }
    $text = [IO.File]::ReadAllText($script:log)
    Assert ($Process.ExitCode -eq 0 -and $text -match $Expected) "Wizard run gave $($Process.ExitCode): $text"
    Assert (-not (Get-ChildItem ([IO.Path]::GetTempPath()) -Filter 'LGKeys-install-*')) 'The wizard run left its download behind'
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

    # Cancelling the wizard installs nothing.
    $env:LGKEYS_SILENT = $null
    $p = Start-Wizard 'powershell'
    Push-Button 'Next'
    Push-Button 'Cancel'
    Push-Button 'Yes' '#32770'
    Wait-Wizard $p 'cancelled'
    Assert (-not (Test-Path $app)) 'A cancelled wizard installed LGKeys'

    # Zero must still open the wizard. Only 1 requests silent setup.
    $env:LGKEYS_SILENT = '0'
    $app = Join-Path $env:RUNNER_TEMP 'Chosen folder\LGKeys'
    $p = Start-Wizard 'pwsh'
    Push-Button 'Next' # Welcome
    [void][Wizard.Native]::SendMessageW((Wait-Control 'Edit'), 0x0C, [IntPtr]::Zero, $app) # WM_SETTEXT
    Push-Button 'Next' # App folder
    Push-Button 'Next' # Settings folder
    Push-Button 'Next' # Tasks
    Push-Button 'Next' # Leave LGTV Companion unchecked
    Push-Button 'Install'
    Push-Button 'Finish'
    Wait-Wizard $p 'Setup finished'
    Wait-Panel $true
    Assert ((Get-Process LGKeys).Path -eq "$app\LGKeys.exe") "Wrong folder: $((Get-Process LGKeys).Path)"

    # Silent runs upgrade the open copy where it is.
    $env:LGKEYS_SILENT = 1
    foreach ($shell in 'powershell', 'pwsh') {
        $before = @(Get-Process LGKeys).Id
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
