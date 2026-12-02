$ErrorActionPreference = 'Stop'

Write-Host 'Checking required project files...'
$required = @(
    'Cargo.toml', 'build.rs', 'README.md',
    'ui/main.slint', 'src/main.rs', 'src/scheduler.rs',
    'src/platform/windows.rs', 'assets/tray.png'
)
foreach ($path in $required) {
    if (!(Test-Path (Join-Path $PSScriptRoot "..\$path"))) {
        throw "Missing required project file: $path"
    }
}

Write-Host 'Checking Rust toolchain...'
rustc --version
cargo --version

Write-Host 'Checking Rust formatting...'
cargo fmt --all -- --check
if ($LASTEXITCODE -ne 0) { throw 'cargo fmt check failed.' }

Write-Host 'Running scheduler tests and Slint build checks...'
cargo test
if ($LASTEXITCODE -ne 0) { throw 'cargo test failed.' }

Write-Host 'Source checks completed.'
