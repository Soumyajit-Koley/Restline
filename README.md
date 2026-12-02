# Restline [![Restline for Windows 11 x64](https://github.com/Soumyajit-Koley/breakIt/actions/workflows/build-windows.yml/badge.svg)](https://github.com/Soumyajit-Koley/breakIt/actions/workflows/build-windows.yml)

A lightweight Windows 11 eye-break reminder built with Rust and Slint.

**Working name:** Restline. The product name can be changed later.

## Current build scope

This repository is the first MVP foundation. It includes:

- A deep-black, minimal Slint dashboard with top navigation tabs.
- A configurable short-break interval and duration (defaults: 20 minutes / 20 seconds).
- A configurable long-break interval and duration (defaults: 60 minutes / 5 minutes).
- Long-break priority when both break types become due in the same scheduler tick.
- Separate short- and long-break message lists, editable as one message per line.
- Random message selection from the non-empty lines in the relevant list.
- Independently configurable Skip and Postpone controls for short and long breaks, with separate postponement durations.
- A full-screen black break window with a centered message, countdown, and subtle progress line.
- A one-second scheduler tick, rather than a busy loop.
- Optional Windows idle detection using `GetLastInputInfo`, sampled once per second only when enabled.
- Session-only completed/skipped/time counters.
- A close confirmation that lets the user hide the dashboard or exit.
- A system-tray menu, tray left-click-to-open behavior, and single-instance guard.
- A manual break action that opens the break overlay even when the scheduler was not started by a timed reminder.

## Data policy

There is no database, no SQLite, no ORM, no configuration file, and no usage-history file. Schedule values, message edits, and session counters remain in memory and reset when Restline exits. There is no telemetry, account, cloud synchronization, advertising SDK, or application-initiated network access in this MVP.

This means custom messages and changed settings are not retained between launches in this first build. This is intentional until a persistence format is explicitly selected.

## Not yet implemented

These items were part of the product discovery and are planned for subsequent increments, but are **not represented as completed functionality** in this MVP:

- Native Windows toast notifications and configurable warning lead times.
- Multi-monitor break overlays (the current overlay opens full-screen on the primary display).
- Full-screen application detection and executable allow/defer lists.
- Active-hours / weekly schedules.
- Windows lock, sleep, and resume policy controls.
- Battery-aware behavior and Windows power notifications.
- Windows startup registration.
- Native sound playback and custom audio selection.
- Application update checks and signed-update installation.
- Configurable always-on-top behavior for the break overlay.
- Per-user installer and uninstall workflow verification on Windows.
- A richer first-run setup experience.
- Alternative postponement strategies (the MVP delays the current break and preserves the original future schedule).

The tray actions, dashboard, and core scheduler are the first vertical slice. Please treat this as an MVP source project, not a feature-complete Safe Eyes replacement.

## Requirements to build

The end-user executable is intended not to require Rust or a separate runtime to be installed. Building the source does require:

- Windows 11 x64.
- Rust 1.95 or newer (Slint 1.19 requirement).
- Visual Studio Build Tools with the MSVC C++ workload and Windows SDK.
- Inno Setup 6 only if creating the installer.

## Run from source

Open PowerShell in this folder:

```powershell
cargo run
```

## Release build

```powershell
.\scripts\build-windows.ps1
```

The release executable is written to:

```text
target\x86_64-pc-windows-msvc\release\restline.exe
```

## Create portable ZIP

After building:

```powershell
.\scripts\package-portable.ps1
```

This creates `dist\Restline-Portable.zip` containing the executable. Since this MVP stores no data on disk, there is no adjacent data folder yet.

## Create installer

1. Build the release executable.
2. Install Inno Setup 6.
3. Open `packaging\restline.iss` in Inno Setup Compiler.
4. Compile the script.

The installer is configured for per-user installation under the current user's Local AppData profile and does not request elevation.

## Security notes

- No admin rights are requested by the application.
- No embedded browser or scripting runtime is used.
- No arbitrary shell command is launched by the application.
- Idle detection uses the Windows API `GetLastInputInfo`; it does not install a keyboard hook or record keystrokes.
- The application does not try to block Ctrl+Alt+Delete or other Windows security interfaces.
- The release profile enables LTO, size optimization, stripping, and a single codegen unit. The build selects Slint’s software renderer to avoid a GPU-renderer dependency and keep the runtime stack lean.

The source package has not been compiled in this environment because Rust/Cargo are unavailable here. The Cargo manifest is pinned to Slint 1.19.x (`~1.19.1`) so dependency updates do not silently move to a later minor release. Build and test it on Windows 11 before relying on it. In particular, verify Slint UI compilation, tray behavior, window-manager behavior, and break-screen focus on the target machine.

## Project layout

```text
restline/
├── Cargo.toml
├── build.rs
├── src/
│   ├── main.rs
│   ├── scheduler.rs
│   └── platform/
│       ├── mod.rs
│       └── windows.rs
├── ui/
│   └── main.slint
├── assets/
│   ├── tray.png
│   └── restline.ico
├── packaging/
│   └── restline.iss
└── scripts/
    ├── build-windows.ps1
    ├── package-portable.ps1
    └── check-source.ps1
```
