# Oxide Monitor

[Українська версія](README.uk.md)

Lightweight, driver-free taskbar system monitor for Windows 10/11, written in Rust.

**Driver-free and unelevated by default.** No kernel driver, no administrator rights, no
injection into Explorer, no network listener and no telemetry. Optional temperature
sources are opt-in: external HWiNFO/LibreHardwareMonitor providers or an explicitly
enabled PawnIO CPU-temperature helper.

---

## Contents

- [Features](#features)
- [What's new in 0.3.0](#whats-new-in-030)
- [Requirements](#requirements)
- [Install](#install)
- [Quick start](#quick-start)
- [Configuration](#configuration)
- [External temperature providers](#external-temperature-providers)
- [PawnIO CPU temperature (opt-in)](#pawnio-cpu-temperature-opt-in)
- [How it works](#how-it-works)
- [Performance and resource use](#performance-and-resource-use)
- [Safety and privacy](#safety-and-privacy)
- [Build from source](#build-from-source)
- [Tests and gates](#tests-and-gates)
- [Packaging and release](#packaging-and-release)
- [Troubleshooting](#troubleshooting)
- [Project layout](#project-layout)
- [License](#license)

---

## Features

- **Taskbar widget** with a classic 294×35 two-row layout and dynamic sizing:
  content-based, fixed DIP, exact pixels; scale 50–300 %; Compact/Normal/Large/TV
  presets; “fit to taskbar” so short taskbars and TVs never clip.
- **Network up/down, CPU %, RAM %, GPU %, CPU/GPU/NVMe temperatures, disk activity**
  (SATA/mainboard temperatures via optional providers); multi-GPU and multi-disk
  discovery; per-core and history views in the Flyout.
- **Flyout** with CPU/per-core, memory, every GPU, every disk, network, source badges and
  localized actions; tray icon with localized menu; `--show` reveals a running instance.
- **Settings GUI** (`oxide-settings.exe`) for every Config v2 section with pixel-accurate
  Live Preview, Apply / Cancel / Reset, IPC and 2 s config hot reload. The TOML file
  remains an advanced/fallback path.
- **Autostart** through a per-user Windows Task Scheduler task (`Oxide Monitor`, at logon,
  15 s delay, limited privileges — no admin/UAC). Live status is shown in Settings.
- **External temperature providers**: HWiNFO shared memory and loopback
  LibreHardwareMonitor HTTP. Both are off by default and can be enabled live.
- **Official version checks** for LibreHardwareMonitor and PawnIO. LHM can stage a
  verified portable update under `%LOCALAPPDATA%\OxideMonitor\providers\LHM`; it is never
  executed automatically and an external LHM installation is never modified.
- **Optional PawnIO CPU-temperature helper**: opt-in, elevated only after an explicit
  Enable action and UAC. CPU Tctl/Tdie only; SuperIO/SATA-via-PawnIO are out of scope.
- **Fluent localization**: Ukrainian (default), English, Russian.
- **x64 release build** and `cargo check --target aarch64-pc-windows-msvc` are part of the
  gate (no x86 assembly).

## What's new in 0.3.0

0.3.0 is the architecture and maintainability release. It keeps the 0.2.0 performance work
and makes the codebase easier to extend:

- **`SensorProvider` trait and registry.** HWiNFO and LHM are now implementations of a
  small trait (`id`, `enabled`, `poll`, `status`, `reconfigure`, optional `status_due`).
  Adding a backend no longer edits the polling loop, and `ExternalSensors::register`
  exposes the extension point. The registry is single-threaded by design because it owns
  the HWiNFO mapped view.
- **`config.rs` split.** The schema stays in `config.rs`; TOML load/save, v1→v2 migration,
  atomic writes and path resolution moved to `config/persist.rs`; tests moved to
  `config/tests.rs`.
- **One set of clamp bounds.** `MIN/MAX_POLL_INTERVAL_MS` (250–10000) and
  `MIN/MAX_GPU_POLL_MS` (250–60000) live in `oxide-core` and are used by the schema, the
  samplers and the Settings GUI, so they can no longer drift.
- **Forward-version guard.** A config newer than the supported schema is rejected instead
  of being silently rewritten as v2 and losing nested fields.
- **Single IPC protocol source.** Message enums live only in `oxide-ipc`; `oxide-core`
  keeps the DTOs, framing and constants. The stale duplicate enums were removed.
- **DisplayModel early-out.** The renderer skips formatting and allocating the display
  model when the snapshot sequence, DPI and orientation are unchanged. Config/theme
  changes still call `invalidate()`; preview frames pass `force = true`.
- **392 tests**, x64 build and ARM64 compile check are green.

The 0.2.0 runtime work remains: external providers on their own thread, cached DXGI
enumeration, one disk collection per tick, ~3–4 idle wake-ups/s, coalescable UI timer,
metadata-first config watch, and the delayed first version check.

## Requirements

- Windows 10 or 11 (x64; ARM64 is compile-checked, physical ARM64 hardware is not yet
  tested).
- Rust stable toolchain and the **Desktop development with C++** workload (MSVC linker,
  Windows SDK) to build from source.
- No administrator rights for normal use. PawnIO, if enabled, requires a one-time
  administrator/UAC approval for its helper; PawnIO itself is installed manually.

## Install

Download the latest `OxideMonitor-<version>-Setup.exe` from
[GitHub Releases](https://github.com/edhases/oxide-monitor/releases). The installer is
**per-user and does not require administrator rights**; it installs to
`%LOCALAPPDATA%\OxideMonitor`, creates Start Menu shortcuts and an uninstaller. A portable
ZIP (`oxide-monitor-<version>-win-x64.zip`) is available from the same release.

The binaries and installer are **unsigned**. Windows SmartScreen may warn; verify the
SHA-256 against the release's `SHA256SUMS` asset before running. PawnIO and
LibreHardwareMonitor are not bundled.

Upgrading over an existing 0.1.x installation keeps `%APPDATA%\OxideMonitor` (configuration,
logs and provider cache) untouched. The scheduled autostart task is reconciled against the
new executable path on the next launch.

## Quick start

1. Launch **Oxide Monitor** from the Start Menu. The widget appears in the taskbar area.
2. Right-click the widget or the tray icon for presets, settings, Flyout and exit.
3. Open **Oxide Monitor Settings** to change layout, colors, fonts, items and providers.
4. Enable autostart in Settings → General if you want the widget at every logon.
5. CPU/mainboard/SATA temperatures show `—` until a provider is enabled; NVMe and GPU
   temperatures work without any provider.

Useful command-line modes:

```powershell
oxide-monitor.exe --headless --once   # print one sensor snapshot, no UI
oxide-monitor.exe --headless          # three snapshots, one per second
oxide-monitor.exe --show              # reveal the widget of an already running instance
oxide-settings.exe                    # settings GUI (IPC or standalone)
```

## Configuration

- **Primary path:** Settings GUI (`oxide-settings.exe`, opened from the tray menu or the
  Flyout card). It covers all Config v2 sections with Live Preview and
  Apply / Cancel / Reset.
- **Advanced/fallback:** `%APPDATA%\OxideMonitor\config.toml` (portable mode:
  `config.toml` next to the executable, or `OXIDE_PORTABLE=1`). It is hot-reloaded every
  2 s; saves use `ReplaceFileW` with a `.bak` copy.
- `resources/config.toml` is the sample configuration.
- `config.general.language = "uk" | "en" | "ru"`.
- `config.general.cpu_temp_source = "auto" | "acpi" | "provider" | "off"`.
- ACPI CPU temperature is a platform zone, not Tctl/Tdie; the UI appends `~`.
- `config.general.poll_interval_ms` controls the sampling cadence (default 1000 ms).
- `config.general.gpu_poll_ms` controls idle NVML probing (default 3000 ms).

Invalid TOML never crashes the monitor: the last good configuration stays active, the error
is logged once, and a missing file is recovered from `config.toml.bak` when possible.

### Autostart

`general.autostart = true` registers the per-user Task Scheduler task `Oxide Monitor`
(at logon, 15 s delay, limited privileges, no admin/UAC) that runs
`oxide-monitor.exe --autostart`. It is reconciled on startup, on Settings → Apply and on
config hot reload; the legacy `HKCU\...\Run` value is removed automatically. The result is
published to `%APPDATA%\OxideMonitor\autostart.toml` and shown in Settings.

Remove the task with:

```powershell
Unregister-ScheduledTask -TaskName 'Oxide Monitor'
```

See [`docs/AUTOSTART.md`](docs/AUTOSTART.md).

## External temperature providers

CPU/mainboard/SATA temperatures can come from **HWiNFO shared memory** or a
**loopback LibreHardwareMonitor** web server. Both are off by default, need no
administrator rights or driver from Oxide, are toggled live, and report health
(`connected` / `not_running` / `stale` / `error`) in Settings.

- HWiNFO: enable **Settings → Safety → Shared Memory Support**, start HWiNFO, then enable
  the HWiNFO source in Settings.
- LHM: start LibreHardwareMonitor, enable **Options → Remote Web Server → Run** (default
  `http://127.0.0.1:8085/metrics`), then enable the LHM source in Settings. Only
  loopback URLs are accepted.
- LHM auto-update is optional (`providers.lhm_auto_update`, default off). It downloads
  only official GitHub releases, verifies the published SHA-256, stages a portable copy,
  and never executes it or touches an external LHM installation. The official LHM
  executable is not Authenticode-signed; the staged artifact is verified by hash and is
  not run automatically.

External providers implement the `SensorProvider` trait; the built-in HWiNFO/LHM readers
live on a separate `oxide-external` thread, so latency can no longer stretch the 1 Hz
snapshot cadence. When a provider is unreachable, the widget keeps the last good values
and the provider status explains why. A third backend can be added by implementing the
trait and calling `ExternalSensors::register`.

See [`docs/PROVIDERS.md`](docs/PROVIDERS.md).

## PawnIO CPU temperature (opt-in)

PawnIO is a signed kernel driver, installed and updated manually from
[`pawnio.eu`](https://pawnio.eu). Oxide Monitor never installs or updates it.

Phase 1 supports **CPU Tctl/Tdie only** on AMD family 17h–1Ah. When `providers.pawnio` is
enabled from Settings, the monitor starts `oxide-pawnio-host.exe` through UAC; the helper
loads one hash-pinned official module, reads the SMN temperature, and stops on Stop, Game
Mode, app exit or pipe loss. The monitor and settings remain unelevated. The helper is
unsigned, so UAC shows “Unknown publisher”; kernel drivers can be flagged by some
anti-cheat systems. Motherboard/SuperIO, SATA-via-PawnIO and automatic driver updates are
not included.

The helper manager idles at 1 Hz and wakes immediately for Start/Stop commands; it never
launches the elevated helper at monitor startup.

## How it works

```
oxide-monitor.exe (asInvoker, no admin)
  UI thread          Win32 message loop, D2D/DWrite overlay, Flyout, tray, IPC host
  oxide-sensors      network, CPU, memory, disk, GPU, ACPI at 1 Hz
  oxide-external     HWiNFO shared memory / LHM HTTP (isolated)
  oxide-updates      official version checks (24 h cache, first check after 15 s)
  oxide-pawnio       opt-in helper manager (1 Hz idle, event-driven commands)

oxide-settings.exe (lazy)   egui/wgpu Settings GUI, Live Preview, named-pipe IPC
oxide-pawnio-host.exe       opt-in elevated helper, one hash-pinned PawnIO module
```

- Every metric has a source and a quality. A missing temperature is shown as `—`, never a
  guess; a stale value is dimmed with a `~` suffix.
- The widget is a layered top-level overlay, not an injected Explorer component. It
  survives Explorer restarts; `embed` is experimental and falls back to overlay.
- Rendering uses a Direct2D DC render target over a reused BGRA8 DIB (no D3D device, no
  GPU wake-up) with a GDI fallback. Rendering is dirty-checked against the snapshot
  sequence.
- Config is owned by one writer. The Settings GUI talks to the monitor over the
  `\\.\pipe\oxide-ui-v1` named pipe with generation/hash conflict detection; the monitor
  remains the single writer of `config.toml`.

More detail: [`ARCHITECTURE.md`](ARCHITECTURE.md) (design decisions),
[`docs/UI_CONTRACT.md`](docs/UI_CONTRACT.md), [`docs/IPC.md`](docs/IPC.md).

## Performance and resource use

Measured on the development machine (Windows 11, x64, NVIDIA GTX 1650 + AMD iGPU, one
NVMe disk) with the classic 294×35 widget and both external providers disabled:

| Metric | Value |
|---|---|
| Sampling cadence | 1 Hz (configurable) |
| Idle CPU | ≈0.3–0.7 % of one core over 15–30 s windows |
| Working set | ≈48 MB |
| Private memory | ≈30 MB |
| Threads | 10 (5 permanent workers + D2D/DWrite/threadpool) |
| Scheduler wake-ups | ≈3–4 per second |
| GPU wake-up | none from rendering (software D2D DC target); NVML probes at 3 s idle |

Targets from the design document are <0.5 % of one core, <45 MB working set and <30 MB
private. Short-window CPU measurements on Windows are bursty; use a 20–30 s window:

```powershell
$p = Get-Process oxide-monitor
$t1 = $p.TotalProcessorTime
Start-Sleep 20
$p.Refresh()
$t2 = $p.TotalProcessorTime
"CPU: {0:N2}% one core" -f (($t2 - $t1).TotalSeconds / 20 * 100)
"WS: {0:N1} MB / private {1:N1} MB" -f ($p.WorkingSet64/1MB), ($p.PrivateMemorySize64/1MB)
```

Known costs and trade-offs:

- CPU temperature without a provider costs nothing but shows `—`. Enabling HWiNFO/LHM adds
  their own process cost; the monitor only reads the published data.
- The PawnIO helper is a separate elevated process and only runs while explicitly enabled.
- The Settings GUI is a separate process and only exists while open.
- The first official-version check happens 15 s after startup; checks are cached for 24 h.

## Safety and privacy

- The default build loads **no kernel driver**, requires **no elevation**, opens **no
  network listener** and sends **no telemetry**.
- External providers are read-only and disabled by default; LHM URLs are restricted to
  loopback.
- HWiNFO and LibreHardwareMonitor are not bundled and are not modified.
- PawnIO is the only optional kernel-driver path: disabled by default, visibly opt-in,
  clearly marked as an anti-cheat risk, and never installed or updated by Oxide.
- The Settings IPC pipe is created with a current-user DACL, `FILE_FLAG_FIRST_PIPE_INSTANCE`
  and a peer-executable check in the same directory.
- The binaries are unsigned; verify the release SHA-256.

## Build from source

```powershell
cargo build -p oxide-app -p oxide-settings
cargo run -p oxide-app
```

Release (binaries are placed side by side in `target\release\`):

```powershell
cargo build --release --bin oxide-monitor --bin oxide-settings --bin oxide-pawnio-host
target\release\oxide-monitor.exe
```

`oxide-pawnio-host.exe` is optional at runtime, but must stay beside `oxide-monitor.exe`
if the PawnIO CPU-temperature helper is enabled.

## Tests and gates

```powershell
cargo fmt --all -- --check
cargo check --workspace --all-targets
cargo test --workspace
cargo check --workspace --target aarch64-pc-windows-msvc
```

`scripts/check-all.ps1` runs the full local gate (including dependency isolation);
`scripts/package.ps1` builds the portable ZIP; `scripts/build-release.ps1` builds the
binaries, ZIP, installer and `SHA256SUMS`.

The suite currently contains 392 tests (391 passed, 1 diagnostic test ignored by default).
Integration tests that need real hardware or network access are skipped unless the
corresponding `OXIDE_*_IT` environment variable is set.

## Packaging and release

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build-release.ps1 -Version 0.3.0
```

Produces:

- `dist\OxideMonitor-0.3.0-Setup.exe` — per-user Inno Setup installer (no admin)
- `dist\oxide-monitor-0.3.0-win-x64.zip` — portable package
- `dist\SHA256SUMS` — hashes for both assets

The installer downloads Inno Setup 6.7.3 from its official GitHub release into a temporary
portable directory; no system-wide install is required. Release assets should be uploaded
from `dist\` without rebuilding.

## Troubleshooting

| Symptom | Cause / fix |
|---|---|
| CPU temperature shows `—` | No provider is enabled. Enable HWiNFO shared memory, LHM HTTP, or the opt-in PawnIO helper. NVMe and GPU temperatures are native. |
| Widget disappears in a game | Fullscreen/game mode hides the overlay by design. Exit the game, or disable Game Mode in Settings. |
| Tray icon is not visible | Windows 11 hides new tray icons in the overflow. Pin it in Taskbar settings. |
| Settings does not open | Keep `oxide-settings.exe` beside `oxide-monitor.exe`. Without it the monitor falls back to `notepad.exe` for `config.toml`. |
| Config edits are ignored | The file is hot-reloaded every 2 s; invalid TOML keeps the last good config and is logged once. Check `%APPDATA%\OxideMonitor\logs`. |
| SmartScreen warning | The binaries are unsigned. Verify the SHA-256 from the release `SHA256SUMS` before running. |
| Autostart does not fire | Check `Get-ScheduledTask -TaskName 'Oxide Monitor'`; Settings → General shows the live status and can re-apply it. |

Logs: `%APPDATA%\OxideMonitor\logs\oxide-monitor.log` (rotated).

## Project layout

| Path | Purpose |
|---|---|
| `crates/oxide-core` | Config v2, snapshot/metrics, display model, formatting, theme, colors, IPC DTOs |
| `crates/oxide-sensors` | Native samplers: network, CPU, memory, disk, ACPI |
| `crates/oxide-gpu` | DXGI + PDH + NVML/ADLX/Level Zero GPU sampling |
| `crates/oxide-providers` | HWiNFO shared memory, LHM HTTP, update checks |
| `crates/oxide-render` | Direct2D/DirectWrite widget and Flyout renderer, DIB presentation |
| `crates/oxide-ui` | Win32 overlay host, Flyout, tray, hooks, IPC host |
| `crates/oxide-settings` | egui/wgpu Settings GUI and Live Preview |
| `crates/oxide-ipc` | Named-pipe protocol, security and conflict detection |
| `crates/oxide-autostart` | Per-user Task Scheduler integration |
| `crates/oxide-pawnio-host` | Optional elevated PawnIO helper |
| `crates/oxide-app` | Composition root: threads, CLI, logging |

## License

Application code is available under **MIT OR Apache-2.0**. The embedded PawnIO module is
**LGPL-2.1-or-later** and is distributed with its notice and source link; the PawnIO
driver/installer is not redistributed. See `LICENSE-MIT`, `LICENSE-APACHE` and `NOTICE.md`,
plus `crates/oxide-pawnio-host/assets/`.
