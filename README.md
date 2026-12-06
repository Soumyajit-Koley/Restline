# Restline [![Restline for Windows 11 x64](https://github.com/Soumyajit-Koley/breakIt/actions/workflows/build-windows.yml/badge.svg)](https://github.com/Soumyajit-Koley/breakIt/actions/workflows/build-windows.yml)

**A lightweight, minimal, and customizable eye-wellness application for Windows 11.** Built with **Rust and Slint**, Restline aims to provide an efficient, privacy-focused alternative to heavyweight productivity and break-reminder applications.



## Installation

### Windows Compatibility

| Requirement | Specification |
| --- | --- |
| Operating System | Windows 11 |
| Architecture | x64 |
| Application | Restline |
| Interface | Slint |
| Core Language | Rust |
| Renderer | Slint Software Renderer |

### Download and Install

Release packages and installation instructions will be provided through the project's GitHub Releases page as builds become available.

**GitHub Releases:**\
[https://github.com/Soumyajit-Koley/Restline/releases](https://github.com/Soumyajit-Koley/Restline/releases)

Available distribution formats are intended to include:

- **Portable ZIP:** Run Restline without a traditional installation process.

Microsoft Store distribution is a separate release target and will be announced when an appropriately packaged and approved Store version becomes available.

### Portable Version

1. Download the portable ZIP package from GitHub Releases.
2. Extract the archive to your preferred location.
3. Run `restline.exe`.
4. Restline will start without requiring a separate Rust installation or runtime.

---

## Build from Source

Developers can build Restline locally using the Rust toolchain and the required Windows development components.

### Prerequisites

Make sure the following tools are installed:

| Dependency | Requirement |
| --- | --- |
| Operating System | Windows 11 x64 |
| Rust | 1.95 or newer |
| Cargo | Included with Rust |
| Visual Studio Build Tools | MSVC C++ workload |
| Windows SDK | Required for Windows development |
| Inno Setup | Version 6 (optional, for installer creation) |

### 1. Clone the Repository

Open PowerShell or Windows Terminal:

```powershell
git clone https://github.com/Soumyajit-Koley/Restline.git
```

Navigate to the project directory:

```powershell
cd Restline
```

### 2. Run the Application

To compile and launch Restline in development mode:

```powershell
cargo run
```

### 3. Build the Release Executable

Run the provided Windows build script:

```powershell
.\scripts\build-windows.ps1
```

The release executable will be generated at:

```text
target\x86_64-pc-windows-msvc\release\restline.exe
```

### 4. Create a Portable ZIP

After successfully building the release executable, run:

```powershell
.\scripts\package-portable.ps1
```

The resulting package will be available at:

```text
dist\Restline-Portable.zip
```

The portable package currently contains the application executable without an accompanying data directory.

### 5. Create a Windows Installer

Restline includes an Inno Setup configuration for generating a traditional Windows installer.

Steps:

1. Build the release executable.
2. Install Inno Setup 6.
3. Open `packaging\restline.iss` using Inno Setup Compiler.
4. Compile the installer script.
5. Test the generated installer on a clean Windows 11 environment.

The installer is configured for per-user installation under the current user's Local AppData profile and does not request administrator privileges.

---

## Technology Stack

Restline uses a lightweight native application stack.

| Technology | Purpose |
| --- | --- |
| Rust | Core application logic and scheduling |
| Slint | Declarative user interface |
| Windows API | Native Windows integration and idle detection |
| Cargo | Dependency management and builds |
| Inno Setup | Windows installer generation |

---

## Project Structure

```text
breakIt/
│
├── Cargo.toml
├── build.rs
│
├── src/
│   ├── main.rs
│   ├── scheduler.rs
│   │
│   └── platform/
│       ├── mod.rs
│       └── windows.rs
│
├── ui/
│   └── main.slint
│
├── assets/
│   ├── tray.png
│   └── restline.ico
│
├── packaging/
│   └── restline.iss
│
└── scripts/
    ├── build-windows.ps1
    ├── package-portable.ps1
    └── check-source.ps1
```



<!-- ## Current Development Status

Restline is currently in its initial MVP development stage.

The core application foundation includes the dashboard, configurable break scheduler, break overlays, message management, system tray integration, and session-level counters.

The following capabilities are planned for future development:

- [ ] Native Windows toast notifications.
- [ ] Configurable reminder warning times.
- [ ] Multi-monitor break overlays.
- [ ] Full-screen application detection.
- [ ] Executable allow and defer lists.
- [ ] Active-hours and weekly scheduling.
- [ ] Windows lock, sleep, and resume handling.
- [ ] Battery-aware scheduling and power notifications.
- [ ] Windows startup integration.
- [ ] Native sound playback and custom audio selection.
- [ ] Configurable always-on-top break overlays.
- [ ] Improved first-run setup experience.
- [ ] Alternative postponement strategies.
- [ ] Persistent settings and message preferences.
- [ ] Application update mechanism.
- [ ] Signed application updates.
- [ ] Microsoft Store distribution and packaging.

These items represent planned development work, not currently available functionality.

--- -->

## Privacy and Data Protection

**Privacy is a core design principle of Restline.**

Restline follows a local-first approach and avoids unnecessary data collection.

The current MVP does not include:

- User accounts or authentication.
- Telemetry or analytics.
- Cloud synchronization.
- Advertising or tracking SDKs.
- Database integration, including SQLite.
- Configuration or usage-history files.
- Application-initiated network requests.

### Local Data Handling

Restline currently keeps its settings and application state in memory.

This includes:

- Break intervals and durations.
- Custom break messages.
- Session statistics and counters.
- Current scheduler state.

All these values reset when the application exits. Changes are not currently retained between launches.

### User Activity Detection

When enabled, Restline uses the Windows `GetLastInputInfo` API to determine the duration of user inactivity.

This functionality:

- Does not install a keyboard hook.
- Does not record keystrokes.
- Does not capture user input.
- Does not transmit activity information.

Idle detection is optional and is sampled once per second when enabled.

## Security Considerations

Restline is designed to operate with minimal system privileges.

Current security-related design decisions include:

- No administrator privileges required by the application.
- No embedded browser or scripting runtime.
- No arbitrary shell command execution.
- No keyboard hooks or keystroke logging.
- No attempts to interfere with Windows security interfaces.
- No application-initiated network communication.
- Local-only session state.
- Rust-based application logic with memory-safety guarantees.

The release build is configured with Link-Time Optimization (LTO), size optimization, symbol stripping, and a single code-generation unit.

The Slint software renderer is selected to reduce reliance on additional GPU-rendering dependencies.

These measures are design choices, not a substitute for security testing and release validation.


## Contributing

Contributions, bug reports, and suggestions are welcome.

If you discover a bug or have an idea that could improve Restline:

1. Check the existing GitHub issues.
2. Open an issue describing the problem or suggestion.
3. Include relevant system information and reproduction steps where applicable.
4. For code contributions, submit a pull request with a clear description of the changes.

Please keep contributions focused on reliability, performance, usability, accessibility, and privacy.

## License

Restline is open-source software licensed under the [MIT License](LICENSE).

You are free to use, modify, distribute, and include this software in personal or commercial projects, subject to the terms and conditions of the MIT License.

See the [LICENSE](LICENSE) file for the complete license text.

## Acknowledgements

Restline is inspired by the idea of making digital eye-care routines simple, accessible, and unobtrusive.

Special thanks to the developers and communities behind Rust, Slint, and the open-source ecosystem that makes lightweight native Windows applications possible.

---

**Restline — Take a break. Give your eyes a moment.**

