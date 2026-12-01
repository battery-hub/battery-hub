# Battery Hub in Rust (preview)

A new direction: the same app, rebuilt in Rust, so it's much smaller and lighter. The Electron
app in `src/` keeps working, untouched; everything Rust lives in this folder.

## The plan (agreed 2026-12-01)

**Stack**

| Part | Choice | Why |
|---|---|---|
| Talking to devices | [`hidapi`](https://crates.io/crates/hidapi) crate | The same C hidapi library node-hid uses today, so device paths, usage pages and reports behave the same. |
| Tray icon and menu | Tauri's tray (wraps `tray-icon`) | Native Windows tray, same pre-rendered pictures as today (`assets/tray`). |
| Windows (dashboard, flyout) | **Tauri 2** | Reuses today's HTML/CSS look (`src/renderer`) in the web view built into Windows (WebView2), so no redesign. |
| Settings | JSON file via `serde` | Can read the Electron app's `battery-hub.json`, so devices, names and alert levels carry over. |
| Alerts | Windows toast notifications | Same as today. |
| Updates | Tauri updater (later) | Replaces electron-updater. |

**What should get smaller and faster** (today's Electron app: about 107 MB installer, about 370 MB
installed, about 425 MB of memory across 5 processes)

- Installer: roughly 5 to 10 MB.
- Memory: roughly 40 to 80 MB with a window open, much less with only the tray.
- CPU: device reading runs in one native thread, no Node worker, no PowerShell or Python helpers.

**Order of work**

1. ✅ Device core + tray.
2. ✅ Every driver ported from `upgrade-electron` (8edc981), each checked line by line by a
   second agent, with the JS tests carried over (590 tests). The big table (`table.js`) is in
   `drivers/table/`.
3. ✅ PowerShell / Python / C# helpers replaced by direct Windows calls (input/output reports,
   serial ports, read-only listening, Bluetooth and XInput batteries, Bluetooth LE battery,
   USB plug-in notifications, the MCHOSE headset listener).
4. ✅ Settings file, alerts, history, start with Windows.
5. ✅ Dashboard and flyout windows in Tauri, reusing `src/renderer`; both tray modes.
6. Languages ✅. Still to do: the diagnostics report ("Check for problems"), updater, installer.
   Then a side-by-side beta with the Electron app.

## What works now

Checked on 2026-12-01 on real hardware:

| Device | Rust | How |
|---|---|---|
| VXE NordicMouse 1K Dongle | 50%, 3854 mV | kysona driver |
| DualSense | 85%, charging | playstation driver |
| MCHOSE V9 Turbo+ headset | 20% | built-in listener (no Python) |
| MX Master 4 (Bluetooth LE) | 95% | Windows battery scan |

| | Rust | Electron app |
|---|---|---|
| Program | 6.1 MB single .exe | about 370 MB installed |
| Memory | about 38 MB with the window open (plus WebView2) | about 425 MB, 5 processes |

Drivers without hardware here (Razer, Logitech receivers, Nintendo, the table devices, ...) are
checked only against the JS tests and the JS code, not on a device. Known, deliberate differences
from the JS are written in each driver file. One finding for the Electron app: its NVIDIA SHIELD
request is written byte by byte, which node-hid refuses, so it has never read a SHIELD; the Rust
port sends it as one report.

Windows 11 puts new tray icons in the hidden "^" area until you drag them out.

## Build and run

Needs Rust (rustup) and Microsoft C++ Build Tools.

```powershell
cd rust
cargo test                                   # driver tests
cargo run -p hub-core --example scan         # read devices once in the console
cargo build --release                        # target\release\battery-hub-rs.exe
```
