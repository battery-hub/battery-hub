// Battery Hub, Rust preview: one tray icon per connected device, like the Electron app's
// "perDevice" tray mode, with the same pictures. A device that isn't connected has no icon
// (as on the Electron branch upgrade-electron). No windows yet.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::collections::HashMap;
use std::sync::mpsc::{self, Sender};
use std::sync::Mutex;
use std::time::Duration;

use hub_core::{DeviceState, Monitor, Status};
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager};

mod tray_images {
    include!(concat!(env!("OUT_DIR"), "/tray_images.rs"));
}

/// Same default as the Electron app (store.js pollIntervalSec).
const POLL_INTERVAL: Duration = Duration::from_secs(60);
const HUB_TRAY: &str = "hub";

/// Wakes the poller for "Refresh now".
struct Refresh(Mutex<Sender<()>>);

/// What each tray icon shows now, so unchanged icons aren't touched (shell icon calls stay rare).
#[derive(Default)]
struct Shown(Mutex<HashMap<String, String>>);

/// The picture file for a level, as tray.js imageFile() picks it.
fn image_file(state: &DeviceState) -> String {
    // tray.js: the device's type picture when it has one (trayShowType, on by default).
    let prefix = if hub_core::icons::TRAY_KINDS.contains(&state.kind.as_str()) {
        format!("tray-{}-", state.kind)
    } else {
        "tray-".into()
    };
    match state.shown() {
        None => format!("{prefix}offline.png"),
        Some(r) if r.charging == Some(true) => format!("{prefix}charging.png"),
        Some(r) => {
            let bucket = ((r.capacity as f32 / 5.0).round() as u32 * 5).min(100);
            format!("{prefix}{bucket}.png")
        }
    }
}

fn status_text(state: &DeviceState) -> String {
    match state.shown() {
        Some(r) if r.charging == Some(true) => format!("Charging, {}%", r.capacity),
        Some(r) => format!("{}%", r.capacity),
        None => "Not connected".into(),
    }
}

fn image(file: &str) -> Image<'static> {
    let bytes = tray_images::tray_png(file).or_else(|| tray_images::tray_png("tray-offline.png")).unwrap();
    Image::from_bytes(bytes).expect("tray png")
}

fn menu(app: &AppHandle, lines: &[String]) -> tauri::Result<Menu<tauri::Wry>> {
    let menu = Menu::new(app)?;
    for (i, line) in lines.iter().enumerate() {
        menu.append(&MenuItem::with_id(app, format!("info-{i}"), line, false, None::<&str>)?)?;
    }
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(app, "refresh", "Refresh now", true, None::<&str>)?)?;
    menu.append(&MenuItem::with_id(app, "quit", "Quit Battery Hub (Rust preview)", true, None::<&str>)?)?;
    Ok(menu)
}

fn on_menu(app: &AppHandle, id: &str) {
    match id {
        "quit" => app.exit(0),
        "refresh" => {
            let _ = app.state::<Refresh>().0.lock().unwrap().send(());
        }
        _ => {}
    }
}

/// Create, change or remove tray icons so there's one per device, or one "hub" icon when there
/// are none. Runs on the main thread.
fn render(app: &AppHandle, states: Option<Vec<DeviceState>>) -> tauri::Result<()> {
    let shown = app.state::<Shown>();
    let mut shown = shown.0.lock().unwrap();

    // (tray id, picture, tooltip, menu lines)
    let wanted: Vec<(String, String, String, Vec<String>)> = match &states {
        Some(list) if list.iter().any(|s| s.shown().is_some()) => list
            .iter()
            .filter(|s| s.shown().is_some())
            .map(|s| {
                let mut lines = vec![format!("{}: {}", s.name, status_text(s))];
                if let Status::Off(why) = &s.status {
                    lines.push(format!("Last level ({why})"));
                }
                (format!("dev:{}", s.id), image_file(s), format!("{}: {}", s.name, status_text(s)), lines)
            })
            .collect(),
        Some(_) => vec![(
            HUB_TRAY.into(),
            "tray-offline.png".into(),
            "Battery Hub (Rust preview): no device connected".into(),
            vec!["No supported device connected".into(), "Supported so far: DualSense, DualShock 4, VXE mice".into()],
        )],
        None => vec![(HUB_TRAY.into(), "tray-offline.png".into(), "Battery Hub: looking for devices…".into(), vec!["Looking for devices…".into()])],
    };

    // Drop icons that aren't wanted any more.
    let keep: Vec<&String> = wanted.iter().map(|w| &w.0).collect();
    let stale: Vec<String> = shown.keys().filter(|k| !keep.contains(k)).cloned().collect();
    for id in stale {
        app.remove_tray_by_id(&id);
        shown.remove(&id);
    }

    for (id, file, tooltip, lines) in wanted {
        let key = format!("{file}|{}", lines.join("|"));
        match app.tray_by_id(&id) {
            Some(tray) => {
                let before = shown.get(&id).cloned().unwrap_or_default();
                if before == key {
                    continue;
                }
                if !before.starts_with(&format!("{file}|")) {
                    tray.set_icon(Some(image(&file)))?;
                }
                tray.set_tooltip(Some(&tooltip))?;
                tray.set_menu(Some(menu(app, &lines)?))?;
            }
            None => {
                TrayIconBuilder::with_id(&id)
                    .icon(image(&file))
                    .tooltip(&tooltip)
                    .menu(&menu(app, &lines)?)
                    .on_menu_event(|app, event| on_menu(app, event.id().as_ref()))
                    .build(app)?;
            }
        }
        shown.insert(id, key);
    }
    Ok(())
}

fn main() {
    let (refresh_tx, refresh_rx) = mpsc::channel::<()>();
    tauri::Builder::default()
        .manage(Refresh(Mutex::new(refresh_tx)))
        .manage(Shown::default())
        .setup(move |app| {
            let handle = app.handle().clone();
            render(&handle, None)?;
            // The poller thread owns every HID handle (see hub-core's lib.rs).
            std::thread::Builder::new().name("poller".into()).spawn(move || {
                let mut monitor = match Monitor::new() {
                    Ok(m) => m,
                    Err(e) => {
                        eprintln!("{e}");
                        return;
                    }
                };
                loop {
                    let states = monitor.poll();
                    let h = handle.clone();
                    let _ = handle.run_on_main_thread(move || {
                        if let Err(e) = render(&h, Some(states)) {
                            eprintln!("tray update failed: {e}");
                        }
                    });
                    match refresh_rx.recv_timeout(POLL_INTERVAL) {
                        Ok(()) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    }
                    while refresh_rx.try_recv().is_ok() {} // several clicks = one refresh
                }
            })?;
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while starting Battery Hub")
        .run(|_app, event| {
            // No windows: keep running until "Quit".
            if let tauri::RunEvent::ExitRequested { api, code: None, .. } = event {
                api.prevent_exit();
            }
        });
}
