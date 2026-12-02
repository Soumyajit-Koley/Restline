$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$exe = Join-Path $root 'target\x86_64-pc-windows-msvc\release\restline.exe'
if (!(Test-Path $exe)) {
    throw "Release executable not found: $exe. Run scripts\build-windows.ps1 first."
}

$dist = Join-Path $root 'dist'
$stage = Join-Path $dist 'Restline-Portable'
New-Item -ItemType Directory -Force -Path $stage | Out-Null
Copy-Item $exe (Join-Path $stage 'restline.exe') -Force
Copy-Item (Join-Path $root 'README.md') (Join-Path $stage 'README.txt') -Force
$zip = Join-Path $dist 'Restline-Portable.zip'
if (Test-Path $zip) { Remove-Item $zip -Force }
Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip -CompressionLevel Optimal
Write-Host "Portable package created: $zip"
