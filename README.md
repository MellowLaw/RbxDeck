<p align="left">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="public/brand/wordmark-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="public/brand/wordmark-light.svg" />
    <img alt="RbxDeck" src="public/brand/wordmark-dark.svg" width="260" />
  </picture>
</p>

**Fast, security-first, game-first Windows multi-account Roblox AFK launcher built with Rust, Tauri 2, and React.**

![Version](https://img.shields.io/badge/version-v0.1.1-080808?style=flat-square)
![Platform](https://img.shields.io/badge/platform-Windows%2010%20%2F%2011%20(x64)-0078D4?style=flat-square)
![Tauri](https://img.shields.io/badge/Tauri-2-24C8D8?style=flat-square)
![Rust](https://img.shields.io/badge/Rust-Win32%20%2F%20DPAPI-DEA584?style=flat-square)
![React](https://img.shields.io/badge/React-19-61DAFB?style=flat-square)
![TypeScript](https://img.shields.io/badge/TypeScript-5.9-3178C6?style=flat-square)
![License](https://img.shields.io/badge/license-MIT-22C55E?style=flat-square)

---

## Overview

**RbxDeck** (`v0.1.1`) is a lightweight Windows 10/11 desktop launcher for running multiple Roblox accounts cleanly for AFK farming, testing, and multi-session management. Pick a saved game card to launch your selected accounts into the same public server or a saved private server, auto-tile them cleanly across any monitor resolution, throttle CPU/GPU/RAM usage in real time without touching Roblox's binaries, and keep sessions alive with an Auto-Rejoin Watchdog.

---

## Key Features

### Multi-Account Game Launcher
- **One-Click Multi-Launch**: Save public games or private server invitations, pick your accounts from the compact Launch Dock & Account Roster Grid, and launch them together with configurable staggered delays (`3s–15s`) and RAM Guard protection.
- **Same-Server & Private Server Support**: Automatically joins the same public server instance or resolves saved private server invitations per account.
- **Live Launch Progress**: Spinning progress indicator in the top bar (visible on every tab), on the active game card, and on the Games page with instant Cancel.

### Hardware-Agnostic AFK Optimizer (Intel, AMD, NVIDIA & Integrated GPUs)
- **Windows Job Object Hard CPU Cap**: Directly caps each AFK Roblox process (`5%–30%`) in real time on **any** Windows CPU (Intel or AMD) without relaunching — switching a window to `Active` lifts the cap immediately.
- **Auto-Adaptive Core Affinity Pinning**: Automatically detects hybrid CPUs (Intel P+E / AMD hybrid) to pin AFK clients onto **E-cores**, or reserves the first ~25% of threads on uniform Ryzen/Intel CPUs for Windows & active play.
- **EcoQoS, CPU Priority, RAM Trim & Auto-Mute**: Windows 11 Efficiency Mode, `Below normal` / `Idle` priority, periodic working-set RAM trimming on minimized windows, and per-PID Windows Core Audio muting with automatic restore on exit.
- **NVIDIA Driver FPS Cap & Low-Graphics XML Preset**: Optional official `nvapi64.dll` DRS foreground & background FPS capping on NVIDIA GPUs, plus safe backed-up `GlobalBasicSettings_13.xml` presets.

### Active Sessions, Live Previews, Auto-Clicker & Watchdog
- **Live Frame Preview Grid**: Real-time `PrintWindow` previews per Roblox window with RAM, uptime, avatar, per-window `Active / AFK / Ultra` power tiers, mute, relaunch, rename, and focus controls.
- **Resolution-Generalized Tiling**: `Auto Grid` (scales up to 6 columns on ultrawide/4K), `Cascade`, and `Micro 320` layouts with a split **`Tile ▾`** dropdown in the top bar and preserved tiled positions on Minimize → Restore.
- **Round-Robin Single-Spot Auto-Clicker**: Click directly on any session preview to set its click target, toggle per-window auto-clicking, set click speed (`0.25s–60s`), and auto-pause on mouse movement.
- **Auto-Rejoin Watchdog**: Monitors Roblox processes and logs to automatically recover disconnected accounts.

### Monochrome UI, Shortcuts & Signed Auto-Updates
- **Top Telemetry Bar**: Circular SVG progress rings for **RAM**, **Active Roblox Clients**, **CPU %**, and vendor-agnostic **3D GPU %** (NVIDIA, AMD, Intel) pinned at the top.
- **Customizable Global Hotkeys**: Click-to-record live global Windows hotkeys in **Settings → Shortcuts** (`Minimize / Restore`, `Re-Tile`, `Auto-Click`, `End All`) plus `1`–`4` in-app tab navigation.
- **Ed25519-Signed Auto-Updater**: Automatically checks GitHub Releases on launch with in-app release notes, progress bar, and one-click passive install (`Update Now` / `Later` / `Skip`).

---

## Security & Byfron / Hyperion Safety

- **100% First-Party Code**: Built from scratch with audited mainstream crates/packages only — zero third-party Roblox wrappers or prebuilt binaries.
- **Zero Client Tampering**: Never injects DLLs, never calls `ReadProcessMemory` / `WriteProcessMemory`, and never modifies Roblox binaries.
- **Zero Password Handling**: Login runs inside an isolated, ephemeral Edge WebView2 window directly on `https://www.roblox.com/login`. Cookies are encrypted at rest with **Windows DPAPI**, wiped from RAM via `zeroize`, and never sent over IPC or logged.
- **Hardcoded Roblox Allowlist**: The Roblox HTTP client strictly rejects any host outside the 6 official `*.roblox.com` domains. Zero telemetry or analytics.

---

## Tech Stack

| Layer | Technologies |
| :--- | :--- |
| **Desktop Host & Native Core** | Tauri 2, Rust (`windows` 0.62 — Win32, DPAPI, Job Objects, DXGI, PDH, Core Audio, GDI, `nvapi64.dll`), `tauri-plugin-updater` |
| **Async & Security** | `tokio`, `reqwest`, `zeroize`, `thiserror`, `serde` |
| **Frontend UI** | React 19, TypeScript 5.9, Vite 7, Tailwind CSS v4, Lucide React, local Montserrat Variable font |
| **Target Platform** | Windows 10 / 11 (`x64`), Microsoft Edge WebView2 Runtime |

---

## Getting Started

### Download & Install (End Users)

1. Open the [Latest Release](https://github.com/MellowLaw/RbxDeck/releases/latest) and expand **Assets** at the bottom.
2. Download **`RbxDeck_<version>_x64-setup.exe`** (*ignore `latest.json`, `.sig`, and `Source code` unless building from source*).
3. Run the installer. If Windows Defender SmartScreen displays *"Windows protected your PC"*, click **More info → Run anyway**.
4. **Automatic Updates**: RbxDeck checks for Ed25519-signed GitHub Releases on launch and lets you update from the popup, top bar, or **Settings → Updates**.

---

### Local Development

#### Prerequisites
- **Windows 10 / 11 (x64)**
- **Microsoft Edge WebView2 Runtime** (pre-installed on Windows 11)
- **Node.js 22+**, **Rust (1.99+)**, and **Windows C++ Build Tools (MSVC)** — see [Tauri Windows prerequisites](https://v2.tauri.app/start/prerequisites/)

#### Run Locally

```powershell
# Clone the repository
git clone https://github.com/MellowLaw/RbxDeck.git
cd RbxDeck

# Install frontend dependencies
npm install

# Launch the Tauri desktop app (Vite dev server on port 1420 + Rust backend)
npm run tauri dev
```

#### Build & Verification Checks

```powershell
# Frontend typecheck and production bundle
npm run build

# Rust lints and unit tests
Push-Location src-tauri
cargo clippy --all-targets -- -D warnings
cargo test
Pop-Location
```

#### Publishing a New Release

1. Bump `"version"` in `package.json`, `src-tauri/Cargo.toml`, and `src-tauri/tauri.conf.json`.
2. Ensure `TAURI_SIGNING_PRIVATE_KEY` (and optional `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`) are configured in GitHub Actions repository secrets.
3. Commit and push a matching version tag:
   ```powershell
   git tag v0.1.0
   git push origin v0.1.0
   ```
   `.github/workflows/release.yml` automatically builds, tests, signs, and publishes `RbxDeck_<version>_x64-setup.exe` alongside `latest.json` for in-app auto-updates.

---

## Project Structure

```text
RbxDeck/
├── .github/workflows/release.yml   # Automated Windows build, clippy, test, signing & release pipeline
├── src/                            # React 19 + TypeScript UI (views, custom monochrome components)
├── src-tauri/                      # Rust / Tauri 2 backend (DPAPI vault, launcher, optimizer, Win32, updater)
├── LICENSE                         # MIT License
├── TERMS.txt                       # Installer Terms of Use & Privacy Notice
└── package.json                    # Frontend scripts & dependencies
```

---

<p align="center">
  Built by <strong>Lawrence Dayo</strong> · <a href="https://github.com/MellowLaw">GitHub</a>
</p>
