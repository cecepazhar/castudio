# Bundle an ffmpeg build with the CAStudio installer.
#
#   .\scripts\bundle-ffmpeg.ps1 -Ffmpeg "C:\path\to\ffmpeg.exe"
#   cd crates\castudio-app; cargo tauri build --config tauri.ffmpeg.json
#
# CAStudio looks for ffmpeg next to its executable or in its ffmpeg\ resource folder before the PATH
# (castudio_core::convert::bundled_ffmpeg). Pick the build yourself: ffmpeg is LGPL or GPL depending on how it was
# built (libx264 makes it GPL). Ship its licence text with it; this script copies LICENSE* files found next to it.
param(
    [Parameter(Mandatory = $true)][string]$Ffmpeg
)
$ErrorActionPreference = "Stop"
if (-not (Test-Path $Ffmpeg -PathType Leaf)) { throw "ffmpeg not found: $Ffmpeg" }
$version = & $Ffmpeg -hide_banner -version | Select-Object -First 1
$dest = Join-Path $PSScriptRoot "..\crates\castudio-app\resources\ffmpeg"
New-Item -ItemType Directory -Force $dest | Out-Null
Copy-Item $Ffmpeg (Join-Path $dest "ffmpeg.exe") -Force
$src = Split-Path $Ffmpeg -Parent
Get-ChildItem -Path $src, (Split-Path $src -Parent) -Filter "LICENSE*" -File -ErrorAction SilentlyContinue | Copy-Item -Destination $dest -Force
Set-Content -Path (Join-Path $dest "VERSION.txt") -Value $version -Encoding utf8
Write-Host "Bundled: $version"
Write-Host "Now build with: cd crates\castudio-app; cargo tauri build --config tauri.ffmpeg.json"
