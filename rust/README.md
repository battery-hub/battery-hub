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

1. ✅ Device core + tray (this first slice): find devices, read two drivers, one tray icon per device.
2. Port the rest of the drivers, simplest first. Each driver's parse code gets the same test
   vectors as the JS tests in `test/`. The big data table (`table.js`) becomes a data file.
3. Replace the PowerShell / Python / C# helpers with direct Windows calls (input/output reports,
   serial ports, Bluetooth LE battery, Windows battery API).
4. Settings file, low-battery alerts, history, start with Windows.
5. Dashboard and flyout windows in Tauri, reusing `src/renderer`.
6. Languages, diagnostics report, updater, installer. Then a side-by-side beta with the Electron app.

## What works now

- `hub-core`: finds HID devices, groups their collections the same way as `catalog.js`,
  keeps handles open on one thread (the safe way, see `session.js`).
- Drivers: **PlayStation** (DualSense, DualSense Edge, DualShock 4 and its adapter, USB and
  Bluetooth) and **Kysona / VXE** (VXE mice on VXE's own receivers, input-report way).
- Tray: one icon per device with the same pictures as the Electron app, tooltip with the level,
  menu with the status, "Refresh now" and "Quit". Polls every 60 seconds.

Checked on 2026-12-01 on real hardware, side by side with Electron 2.0.10:

| | Rust preview | Electron app |
|---|---|---|
| DualSense (charging) | 65%, charging | 65%, charging |
| VXE NordicMouse 1K Dongle | 50%, 3892 mV (asleep: "mouse is off") | 50%, 3892 mV (asleep: "mouse is asleep") |
| Program size | 3.5 MB single .exe | about 370 MB installed |
| Memory | about 16 MB, 1 process | about 425 MB, 5 processes |
| One full poll | about 330 ms | |

Memory will grow when the dashboard window arrives (WebView2), but only while it is open.

Not yet: every other driver, settings, alerts, history, windows, languages, start with Windows,
single-instance guard, installer, updater. Windows 11 puts new tray icons in the hidden "^" area
until you drag them out.

## Build and run

Needs Rust (rustup) and Microsoft C++ Build Tools.

```powershell
cd rust
cargo test                                   # driver tests
cargo run -p hub-core --example scan         # read devices once in the console
cargo build --release                        # target\release\battery-hub-rs.exe
```
