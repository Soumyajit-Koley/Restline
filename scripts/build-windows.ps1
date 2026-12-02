$ErrorActionPreference = 'Stop'

$rustVersion = rustc --version
if ($LASTEXITCODE -ne 0) {
    throw 'Rust is not installed. Install Rust 1.95 or newer before building.'
}
if ($rustVersion -notmatch 'rustc 1\.(\d+)') {
    throw "Unable to parse rustc version: $rustVersion"
}
$minor = [int]$Matches[1]
if ($minor -lt 95) {
    throw "Restline uses Slint 1.19 and requires Rust 1.95 or newer. Found: $rustVersion"
}

rustup target add x86_64-pc-windows-msvc
if ($LASTEXITCODE -ne 0) { throw 'Could not install the Windows x64 target.' }

$env:SLINT_STYLE = 'fluent-dark'
cargo build --release --target x86_64-pc-windows-msvc
if ($LASTEXITCODE -ne 0) { throw 'Release build failed. Review the Cargo/Slint diagnostics above.' }

Write-Host "Build complete: target\x86_64-pc-windows-msvc\release\restline.exe"
