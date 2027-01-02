# Exercise the release commands without touching the checkout's version.
$ErrorActionPreference = 'Stop'
$sample = Join-Path ([IO.Path]::GetTempPath()) ("LGKeys-version-" + [guid]::NewGuid())
$tools = New-Item -ItemType Directory -Path (Join-Path $sample 'packaging') -Force
Copy-Item (Join-Path $PSScriptRoot 'bump-version.ps1') $tools.FullName
$bump = Join-Path $tools.FullName 'bump-version.ps1'
$manifest = Join-Path $sample 'Cargo.toml'
$lock = Join-Path $sample 'Cargo.lock'

try {
    $other = "[[package]]" + [Environment]::NewLine + 'name = "other"' + [Environment]::NewLine + 'version = "0.9.9"'
    foreach ($case in @(@('patch', '0.9.10'), @('minor', '0.10.0'), @('major', '1.0.0'))) {
        $initial = 'name = "LGKeys"' + [Environment]::NewLine + 'version = "0.9.9"'
        $target = $initial.Replace('0.9.9', $case[1])
        [IO.File]::WriteAllText($manifest, $initial)
        [IO.File]::WriteAllText($lock, $other + [Environment]::NewLine + $initial)
        & $bump -Part $case[0] -WhatIf
        if ([IO.File]::ReadAllText($manifest) -ne $initial) { throw 'Preview modified the manifest' }
        & $bump -Part $case[0]
        if ([IO.File]::ReadAllText($manifest) -ne $target -or
            [IO.File]::ReadAllText($lock) -ne ($other + [Environment]::NewLine + $target)) {
            throw "Unexpected $($case[0]) version change"
        }
    }
    [IO.File]::WriteAllText($manifest, $initial)
    $rejected = $false
    try { & $bump patch } catch { $rejected = $_.Exception.Message -like '*disagree*' }
    if (-not $rejected -or [IO.File]::ReadAllText($manifest) -ne $initial) {
        throw 'Mismatched versions must be rejected before editing'
    }
} finally {
    Remove-Item -LiteralPath $sample -Recurse -Force
}
