$ErrorActionPreference = "Stop"

$RepoDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$InstallDir = Join-Path $env:LOCALAPPDATA "Programs\horizon-mine"
New-Item -ItemType Directory -Force -Path "$InstallDir\bin" | Out-Null

Copy-Item "$RepoDir\bin\horizon-mine" "$InstallDir\bin\horizon-mine" -Force
Copy-Item "$RepoDir\bin\horizon-mine-tk" "$InstallDir\bin\horizon-mine-tk" -Force

@"
@echo off
python "%~dp0bin\horizon-mine" %*
"@ | Set-Content "$InstallDir\horizon-mine.cmd" -Encoding ASCII

$UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
if ($UserPath -notlike "*$InstallDir*") {
    [Environment]::SetEnvironmentVariable("Path", "$UserPath;$InstallDir", "User")
}

$HorizonDir = Join-Path $env:APPDATA "horizon"
$Extras = Join-Path $HorizonDir "horizon-extras.txt"
if (Test-Path $Extras) {
    (Get-Content $Extras) -replace '^noAi:true$', 'noAi:false' -replace '^agentControl:false$', 'agentControl:true' | Set-Content $Extras
}
$Options = Join-Path $HorizonDir "options.txt"
if (Test-Path $Options) {
    (Get-Content $Options) -replace '^pauseOnLostFocus:true$', 'pauseOnLostFocus:false' | Set-Content $Options
}

Write-Host "Installed horizon-mine to $InstallDir"
Write-Host "Run 'horizon-mine' in a new terminal to open the GUI, or 'horizon-mine --listen' for in-game !mine commands."
