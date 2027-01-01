# Installs LGKeys for the current user. No administrator access is needed.
#   irm https://raw.githubusercontent.com/Mitsukiyukiii/LGKeys/main/install.ps1 | iex
# It downloads the installer from GitHub Releases, checks its SHA-256 and opens it.
# To install with the default choices and no wizard, run $env:LGKEYS_SILENT = 1 first.
# Uninstall from Settings > Apps > Installed apps.
& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue' # The progress bar slows downloads in PowerShell 5.1.

    # Set both when publishing a release. The hash is of the uploaded setup file.
    $version = '0.3.0'
    $sha256 = ''
    $url = "https://github.com/Mitsukiyukiii/LGKeys/releases/download/v$version/LGKeys-$version-setup-x64.exe"

    if (-not $sha256) { throw "LGKeys $version has not been released yet." }
    if ([Environment]::OSVersion.Version.Build -lt 19041 -or -not [Environment]::Is64BitOperatingSystem) {
        throw 'LGKeys needs 64-bit Windows 10 version 2004 or later.'
    }

    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    $folder = Join-Path ([IO.Path]::GetTempPath()) "LGKeys-install-$([guid]::NewGuid())"
    New-Item -ItemType Directory $folder | Out-Null
    try {
        $setup = Join-Path $folder "LGKeys-$version-setup-x64.exe"
        Write-Host "Downloading LGKeys $version..."
        Invoke-WebRequest $url -OutFile $setup -UseBasicParsing
        if ((Get-FileHash $setup -Algorithm SHA256).Hash -ne $sha256) {
            throw 'The download does not match the expected SHA-256, so it was not run.'
        }

        $options = @{ FilePath = $setup; PassThru = $true }
        if ($env:LGKEYS_SILENT) { $options.ArgumentList = "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART" }
        else { Write-Host "Opening the LGKeys setup wizard..." }
        try { $process = Start-Process @options }
        catch {
            throw "Windows did not run the installer: $($_.Exception.Message) LGKeys is not signed, so Smart App Control blocks it where that is on."
        }
        $process.WaitForExit()
        if ($process.ExitCode -in 2, 5) { Write-Host "Setup was cancelled."; return }
        if ($process.ExitCode) { throw "The installer stopped with code $($process.ExitCode). If LGKeys is open, exit it and try again." }
    }
    finally { Remove-Item $folder -Recurse -Force -ErrorAction SilentlyContinue }
    if (-not $env:LGKEYS_SILENT) { Write-Host "Setup finished."; return } # The wizard offers to open LGKeys.

    $key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{F7A4944C-8782-41A7-97B2-02B660D28CAD}_is1'
    $app = Join-Path (Get-ItemProperty $key).InstallLocation 'LGKeys.exe'
    if (-not (Test-Path (Join-Path $env:ProgramData 'LGTV Companion\config.json'))) {
        Write-Warning 'LGKeys needs LGTV Companion, with your TV paired as Device1: https://github.com/JPersson77/LGTVCompanion'
    }
    Start-Process $app
    Write-Host "LGKeys $version is installed and open. You can also start it from the Start menu."
}
