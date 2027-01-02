# Change only the app version. install.ps1 stays pinned to its published download.
[CmdletBinding(SupportsShouldProcess)]
param([Parameter(Mandatory, Position=0)][ValidateSet('major','minor','patch')][string] $Part)
$ErrorActionPreference = 'Stop'

$root = Split-Path $PSScriptRoot -Parent
$manifest = Join-Path $root 'Cargo.toml'
$lock = Join-Path $root 'Cargo.lock'
$toml = [IO.File]::ReadAllText($manifest)
$locked = [IO.File]::ReadAllText($lock)

# Require a single matching package in both files. Never update dependency versions.
$entry = [regex]'(?m)^name = "LGKeys"\r?\nversion = "(\d+\.\d+\.\d+)"(?=\r?$)'
if ($entry.Matches($toml).Count -ne 1 -or $entry.Matches($locked).Count -ne 1) {
    throw 'Expected one LGKeys package in Cargo.toml and Cargo.lock.'
}
$current = $entry.Match($toml).Groups[1].Value
if ($entry.Match($locked).Groups[1].Value -ne $current) {
    throw 'Cargo.toml and Cargo.lock disagree on the LGKeys version.'
}
$v = [version]$current
$next = switch ($Part) {
    'major' { "$($v.Major + 1).0.0" }
    'minor' { "$($v.Major).$($v.Minor + 1).0" }
    'patch' { "$($v.Major).$($v.Minor).$($v.Build + 1)" }
}
if ($next.Split('.') | Where-Object { [int]$_ -gt 65535 }) {
    throw 'Each Windows version component must fit in 16 bits.'
}

if ($PSCmdlet.ShouldProcess('Cargo.toml and Cargo.lock', "Change LGKeys from $current to $next")) {
    $replace = { param($m) $m.Value.Replace($current, $next) }
    [IO.File]::WriteAllText($manifest, $entry.Replace($toml, $replace))
    try {
        [IO.File]::WriteAllText($lock, $entry.Replace($locked, $replace))
    } catch {
        [IO.File]::WriteAllText($manifest, $toml)
        throw
    }
    Write-Output "LGKeys $current -> $next"
}
