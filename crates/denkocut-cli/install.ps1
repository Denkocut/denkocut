# Installs the DenkoCut app and the denkocut CLI with FFmpeg and whisper for this Windows user, no admin needed:
#   irm https://denkocut.com/install.ps1 | iex
# Run through iex, so it throws rather than exits: exit would close the person's window.

& {
    $ErrorActionPreference = "Stop"
    $ProgressPreference = "SilentlyContinue"
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

    $release = "https://github.com/denkocut/denkocut/releases/latest/download"
    $name = "denkocut-windows-x64.zip"
    # Beside the app's own folder, so installing or removing the app leaves it alone.
    $dir = Join-Path $env:LOCALAPPDATA "DenkoCut\cli"

    $temp = Join-Path ([IO.Path]::GetTempPath()) "denkocut-install-$([Guid]::NewGuid())"
    New-Item -ItemType Directory $temp | Out-Null
    try {
        Write-Host "Downloading the DenkoCut app..."
        $latest = Invoke-RestMethod "https://api.github.com/repos/denkocut/denkocut/releases/latest" -UseBasicParsing
        $asset = $latest.assets | Where-Object { $_.name -like "*_x64-setup.exe" } | Select-Object -First 1
        if (-not $asset) { throw "The latest release has no Windows installer yet. Try again in a few minutes." }
        $setup = Join-Path $temp $asset.name
        Invoke-WebRequest $asset.browser_download_url -OutFile $setup -UseBasicParsing
        if ($asset.digest -and $asset.digest -ne "sha256:$((Get-FileHash $setup -Algorithm SHA256).Hash.ToLower())") {
            throw "The app's download didn't match its checksum. Try again."
        }
        Write-Host "Installing the app..."
        $run = Start-Process $setup -ArgumentList "/S" -Wait -PassThru
        if ($run.ExitCode -ne 0) { throw "The app's installer stopped with code $($run.ExitCode). Close DenkoCut if it's open and run this again." }

        Write-Host "Downloading the denkocut CLI..."
        $zip = Join-Path $temp $name
        Invoke-WebRequest "$release/$name" -OutFile $zip -UseBasicParsing
        # Saved, not read from .Content: Windows PowerShell gives release assets' content as bytes.
        Invoke-WebRequest "$release/$name.sha256" -OutFile "$zip.sha256" -UseBasicParsing
        $expected = ((Get-Content "$zip.sha256" -Raw) -split "\s+")[0]
        $actual = (Get-FileHash $zip -Algorithm SHA256).Hash
        if ($actual -ne $expected) { throw "The download didn't match its checksum. Try again." }

        if (Test-Path $dir) {
            try { Remove-Item $dir -Recurse -Force }
            catch { throw "Couldn't replace $dir. Close anything using denkocut (Claude Code, the DenkoCut app) and run this again." }
        }
        Expand-Archive $zip -DestinationPath $dir
    }
    finally {
        Remove-Item $temp -Recurse -Force -ErrorAction SilentlyContinue
    }

    # Read unexpanded, so entries like %USERPROFILE%\bin stay as they were.
    $key = Get-Item "HKCU:\Environment"
    $path = $key.GetValue("Path", "", "DoNotExpandEnvironmentNames")
    if (($path -split ";") -notcontains $dir) {
        Set-ItemProperty "HKCU:\Environment" -Name Path -Type ExpandString -Value ((@($path -split ";" | Where-Object { $_ }) + $dir) -join ";")
        # Setting any user variable this way tells open programs that the environment changed.
        [Environment]::SetEnvironmentVariable("DENKOCUT_INSTALLING", "1", "User")
        [Environment]::SetEnvironmentVariable("DENKOCUT_INSTALLING", $null, "User")
    }
    if (($env:Path -split ";") -notcontains $dir) { $env:Path = "$env:Path;$dir" }

    Write-Host ""
    Write-Host "DenkoCut is installed. Open it from the Start menu."
    Write-Host "The denkocut CLI is in $dir"
    Write-Host ""
    Write-Host "Download the speech model (574 MB):  denkocut transcription --download whisper"
    Write-Host "Connect Claude Code:                 claude mcp add denkocut -- denkocut mcp"
    Write-Host "Check everything is found:           denkocut doctor"
    Write-Host ""
    Write-Host "Terminals opened before now need restarting to find denkocut."
}
