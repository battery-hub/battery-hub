// Battery Hub in Rust: the tray, the flyout and the dashboard window (the existing pages in
// src/renderer, unchanged, talking to this back end through bridge.js). Port of src/main/main.js.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod applog;
mod autostart;
mod electron;
mod flyout;
mod identity;
mod install;
mod lang;
mod msix;
mod support;
mod taskbar;
mod theme;
mod toast;
mod tray;
mod updater;
mod window_snap;
mod winreg;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hub_core::card::Card;
use hub_core::notifier::{now_ms, stale_days_of, Alert, Notifier};
use hub_core::poller::{self, Command, WindowsSource};
use hub_core::sources::{MchoseHeadsets, SystemWindows};
use hub_core::system::UsbWatch;
use hub_core::store::{self, Recovered, Store};
use hub_core::{drivers, LogicalDevice};
use serde_json::{json, Map, Value};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, RunEvent, State, Theme, WebviewUrl, WebviewWindowBuilder, WindowEvent};

/// window.batteryHub for the pages (see bridge.js).
pub const BRIDGE: &str = include_str!("bridge.js");
pub const THEME: &str = theme::SCRIPT;
/// The new design's Bluetooth mark, level-colored history chart and card name tooltip (main window only).
const DESIGN: &str = include_str!("design.js");
/// The final app's one-time welcome with the Buy Me a Coffee link (welcome.js; nothing in the
/// preview or the betas).
const WELCOME: &str = include_str!("welcome.js");
/// Its intro (the Watcher), which welcome.js plays before the pop-up.
const INTRO: &str = include_str!("intro.js");
const MAIN: &str = "main";
/// A window closed to the tray is kept this long, so reopening it soon is instant, then freed.
const FREE_WINDOW_AFTER: Duration = Duration::from_secs(30);
const STALE_CHECK_EVERY: Duration = Duration::from_secs(30 * 60);
/// Where the Electron app keeps its settings (%APPDATA%\battery-hub), taken over on first start.
const ELECTRON_DIR: &str = "battery-hub";
const DATA_DIR: &str = "battery-hub-rust";

pub struct Shared {
    pub store: Arc<Mutex<Store>>,
    pub poller: Mutex<Option<Sender<Command>>>,
    pub windows: Arc<dyn WindowsSource>,
    pub notifier: Mutex<Notifier>,
    pub tray: Mutex<tray::Tray>,
    pub flyout: flyout::Flyout,
    pub capture_cancelled: Arc<AtomicBool>,
    pub quitting: AtomicBool,
    /// When the hidden main window is freed.
    pub free_window_at: Mutex<Option<Instant>>,
    /// usb-watch.js: HID arrivals and removals poke the poller.
    pub usb_watch: Mutex<Option<UsbWatch>>,
}

impl Shared {
    fn send(&self, cmd: Command) {
        if let Some(tx) = self.poller.lock().unwrap().as_ref() {
            let _ = tx.send(cmd);
        }
    }

    fn settings(&self) -> Map<String, Value> {
        self.store.lock().unwrap().settings()
    }

    fn setting_bool(&self, key: &str) -> bool {
        self.store.lock().unwrap().setting_bool(key)
    }

    fn lang(&self) -> &'static str {
        let setting = self.store.lock().unwrap().setting_str("language");
        lang::resolve_language(&setting, &lang::system_locale())
    }
}

/// How long the window waits for the device reader to finish what it is doing (a poll of every card,
/// or a calibration scan) before giving up on it.
pub(crate) const READER_BUSY_LIMIT: Duration = Duration::from_secs(120);
/// Then for the device list with its receivers asked, and for a calibration scan (30 s) with its setup.
const LIST_WAIT: Duration = Duration::from_secs(45);
const CAPTURE_WAIT: Duration = Duration::from_secs(75);
/// How long Refresh waits for every card. The cards still being read then update when they are.
const REFRESH_WAIT: Duration = Duration::from_secs(60);

/// Run `job` with the HID devices to itself and wait for it (blocking), given up on as hid-client.js `call` gives up on its worker: `limit` after the HID
/// thread takes it up (its device list included). The wait before that, behind a poll of every
/// card or a calibration scan, doesn't count against `limit`; it has `queue_limit` of its own, so
/// a stuck thread still ends in a Timeout. A job given up on still runs later; its result is
/// dropped.
fn with_hid_within<T: Send + 'static>(
    app: &AppHandle,
    fresh: bool,
    queue_limit: Duration,
    limit: Duration,
    job: impl FnOnce(&mut hub_core::Hid, &[LogicalDevice]) -> T + Send + 'static,
) -> Result<T, std::sync::mpsc::RecvTimeoutError> {
    let (started_tx, started) = std::sync::mpsc::channel();
    let (tx, rx) = std::sync::mpsc::channel();
    app.state::<Shared>().send(Command::WithHid {
        fresh,
        started: Some(started_tx),
        job: Box::new(move |hid, live| {
            let _ = tx.send(job(hid, live));
        }),
    });
    started.recv_timeout(queue_limit)?;
    rx.recv_timeout(limit)
}

fn devices_object(cards: &[Card]) -> Value {
    Value::Object(cards.iter().map(|c| (c.id.clone(), c.to_value())).collect())
}

/// A changed card for the page; null when it was removed meanwhile.
fn card_value(card: Option<Card>) -> Value {
    card.map_or(Value::Null, |c| c.to_value())
}

// ---- fanning a device update out (main.js broadcast) ----

fn post(app: &AppHandle, alert: &Alert) {
    let lang = app.state::<Shared>().lang();
    let title = lang::translate(&alert.title, lang);
    let body = lang::translate(&alert.body, lang);
    let h = app.clone();
    // A click on an alert opens the window.
    if let Err(e) = toast::show_with(&title, &body, alert.icon, &[], Some(Box::new(move |_| show_window(&h)))) {
        applog::error(&format!("notification failed: {e}"));
    }
}

/// A notification of the app's own, translated, with buttons (text, action).
pub(crate) fn tell(app: &AppHandle, title: &str, body: &str, icon: &str, buttons: &[(&str, &'static str)], on_click: toast::OnClick) {
    let lang = app.state::<Shared>().lang();
    let buttons: Vec<(String, &str)> = buttons.iter().map(|(text, action)| (lang::translate(text, lang), *action)).collect();
    if let Err(e) = toast::show_with(&lang::translate(title, lang), &lang::translate(body, lang), icon, &buttons, Some(on_click)) {
        applog::error(&format!("notification failed: {e}"));
    }
}

fn broadcast(app: &AppHandle, card: &Card) {
    let _ = app.emit_to(MAIN, "battery-update", card.to_value());
    let shared = app.state::<Shared>();
    let settings = shared.settings();
    let alerts = shared.notifier.lock().unwrap().check(card, &settings, now_ms());
    for a in &alerts {
        post(app, a);
    }
    push_tray(app, card);
}

/// main.js `pushTray`: what the tray shows for one card (its icon, tooltip and menu).
fn push_tray(app: &AppHandle, card: &Card) {
    let shared = app.state::<Shared>();
    if shared.setting_bool("trayEnabled") {
        let info = tray::Info::of(card);
        let h = app.clone();
        let _ = app.run_on_main_thread(move || {
            let s = h.state::<Shared>();
            let list = {
                let mut tray = s.tray.lock().unwrap();
                tray.update_device(&h, info);
                tray.list()
            };
            s.flyout.update(&h, list);
        });
    }
}

fn cards_changed(app: &AppHandle, dropped: Option<&str>) {
    if let Some(id) = dropped {
        let shared = app.state::<Shared>();
        shared.notifier.lock().unwrap().reset(id);
        let id = id.to_string();
        let h = app.clone();
        let _ = app.run_on_main_thread(move || {
            let s = h.state::<Shared>();
            let list = {
                let mut tray = s.tray.lock().unwrap();
                tray.remove_device(&h, &id);
                tray.list()
            };
            s.flyout.update(&h, list);
        });
    }
    let _ = app.emit_to(MAIN, "devices-changed", ());
}

/// main.js checkStaleReadings: old reading alerts for every saved device; the card keeps which
/// reading was alerted, so a restart doesn't repeat it.
fn check_stale_readings(app: &AppHandle) {
    let shared = app.state::<Shared>();
    let settings = shared.settings();
    let cards = shared.store.lock().unwrap().devices();
    for card in cards {
        let found = shared.notifier.lock().unwrap().check_stale(&card, &settings, now_ms());
        if let Some((alert, at)) = found {
            post(app, &alert);
            shared.store.lock().unwrap().update(&card.id, |c| c.stale_alerted_for = Some(at));
        }
    }
}

fn restart_poller(app: &AppHandle) {
    app.state::<Shared>().send(Command::Restart);
}

// ---- windows ----

fn theme_setting(app: &AppHandle) -> Option<Theme> {
    match app.state::<Shared>().store.lock().unwrap().setting_str("theme").as_str() {
        "dark" => Some(Theme::Dark),
        "light" => Some(Theme::Light),
        _ => None,
    }
}

/// The design's sidebar color (the window's background before the page draws).
fn window_color(dark: bool) -> tauri::window::Color {
    if dark {
        tauri::window::Color(0x1d, 0x1d, 0x1f, 0xff)
    } else {
        tauri::window::Color(0xed, 0xed, 0xf0, 0xff)
    }
}

fn apply_theme(app: &AppHandle) {
    let theme = theme_setting(app);
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.set_theme(theme);
        let dark = theme.or_else(|| w.theme().ok()) == Some(Theme::Dark);
        let _ = w.set_background_color(Some(window_color(dark)));
    }
    // The tray panel follows the same setting (Electron's nativeTheme covers every window).
    if let Some(w) = app.get_webview_window("flyout") {
        let _ = w.set_theme(theme);
    }
}

fn create_main_window(app: &AppHandle, show: bool) {
    if app.get_webview_window(MAIN).is_some() {
        return;
    }
    let theme = theme_setting(app);
    // The width settles on whole device cards (window_snap.rs): it opens with three in a row.
    let density = app.state::<Shared>().store.lock().unwrap().setting_str("density");
    let built = WebviewWindowBuilder::new(app, MAIN, WebviewUrl::App("index.html".into()))
        .title(identity::get().name.as_str())
        .inner_size(window_snap::opening_width(&density), 880.0)
        .min_inner_size(window_snap::MIN_WIDTH, 500.0)
        .decorations(false)
        .shadow(true)
        .visible(false)
        .theme(theme)
        .background_color(window_color(theme == Some(Theme::Dark)))
        // Tauri's own file-drop handler takes every drag over the window, so the page's (the cards'
        // "My order") never drop.
        .disable_drag_drop_handler()
        .on_navigation(is_own_page)
        .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
        .initialization_script(BRIDGE)
        .initialization_script(theme::flags_script())
        .initialization_script(THEME)
        .initialization_script(DESIGN)
        .initialization_script(INTRO)
        .initialization_script(WELCOME)
        .build();
    let win = match built {
        Ok(w) => w,
        Err(e) => {
            applog::error(&format!("window failed: {e}"));
            if show {
                page_missing();
            }
            return;
        }
    };
    watch_page(&win, rebuild_window);
    apply_theme(app);
    window_snap::install(&win);
    // The opening size can land a fraction of a pixel off at some scales.
    window_snap::resnap(&win);
    let h = app.clone();
    win.on_window_event(move |event| {
        match event {
            WindowEvent::ScaleFactorChanged { .. } => {
                if let Some(w) = h.get_webview_window(MAIN) {
                    window_snap::resnap_later(&w);
                }
            }
            WindowEvent::Resized(_) => {
                if let Some(w) = h.get_webview_window(MAIN) {
                    window_snap::resized(&w);
                }
            }
            _ => {}
        }
        if let WindowEvent::CloseRequested { api, .. } = event {
            let shared = h.state::<Shared>();
            if shared.quitting.load(Ordering::SeqCst) {
                return;
            }
            // Close-to-tray: hide instead of quitting while there is a tray to come back from.
            if shared.setting_bool("closeToTray") && shared.setting_bool("trayEnabled") {
                api.prevent_close();
                if let Some(w) = h.get_webview_window(MAIN) {
                    let _ = w.hide();
                }
                *shared.free_window_at.lock().unwrap() = Some(Instant::now() + FREE_WINDOW_AFTER);
            } else {
                quit_app(&h);
            }
        }
    });
    if show {
        let _ = win.show();
        let _ = win.set_focus();
    }
}

/// The window couldn't be made: without WebView2 (removed or damaged) nothing would say why.
#[cfg(windows)]
fn page_missing() {
    use windows::core::HSTRING;
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDYES, MB_ICONWARNING, MB_YESNO};
    let text = "Battery Hub can't open its window. Microsoft Edge WebView2, a part of Windows it needs, is missing or damaged.\n\nOpen Microsoft's page to install it again?";
    if unsafe { MessageBoxW(None, &HSTRING::from(text), &HSTRING::from(identity::get().name.as_str()), MB_YESNO | MB_ICONWARNING) } == IDYES {
        let _ = tauri_plugin_opener::open_url("https://developer.microsoft.com/microsoft-edge/webview2/#download", None::<&str>);
    }
}

#[cfg(not(windows))]
fn page_missing() {}

/// The windows only ever show the app's own pages; links go to the browser (app_open_external).
pub(crate) fn is_own_page(url: &tauri::Url) -> bool {
    url.scheme() == "tauri" || url.host_str() == Some("tauri.localhost") || url.as_str() == "about:blank"
}

/// The page's process ended (a crash, or WebView2 updated itself): the window would stay blank, so
/// `crashed` takes it away. Also switches off the browser's keys.
#[cfg(windows)]
pub(crate) fn watch_page(win: &tauri::WebviewWindow, crashed: fn(&AppHandle)) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_PROCESS_FAILED_KIND, COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED, COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
    };
    use webview2_com::ProcessFailedEventHandler;
    let app = win.app_handle().clone();
    let watched = win.with_webview(move |page| unsafe {
        let Ok(core) = page.controller().CoreWebView2() else { return };
        no_browser_keys(&core);
        let handler = ProcessFailedEventHandler::create(Box::new(move |_, args| {
            let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
            if let Some(args) = args {
                args.ProcessFailedKind(&mut kind)?;
            }
            // Its helper processes (graphics, sound) come back by themselves.
            if [COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED, COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED].contains(&kind) {
                let app = app.clone();
                std::thread::spawn(move || crashed(&app));
            }
            Ok(())
        }));
        let mut token = 0;
        if let Err(e) = core.add_ProcessFailed(&handler, &mut token) {
            applog::error(&format!("page crashes won't be seen: {e}"));
        }
    });
    if let Err(e) = watched {
        applog::error(&format!("page crashes won't be seen: {e}"));
    }
}

#[cfg(not(windows))]
pub(crate) fn watch_page(_win: &tauri::WebviewWindow, _crashed: fn(&AppHandle)) {}

/// A browser's own keys (F5, Ctrl+P, Ctrl+F, F12) do nothing in the app's windows.
#[cfg(windows)]
fn no_browser_keys(core: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2) {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Settings3;
    use windows::core::Interface;
    let set = || unsafe { core.Settings()?.cast::<ICoreWebView2Settings3>()?.SetAreBrowserAcceleratorKeysEnabled(false) };
    if let Err(e) = set() {
        applog::info(&format!("the browser's keys stay on: {e}"));
    }
}

/// Takes the blank window (and panel) away, and opens a new one if it was open; not on the main
/// thread. One that keeps crashing isn't opened again and again: the tray still can.
fn rebuild_window(app: &AppHandle) {
    static CRASHES: Mutex<Vec<Instant>> = Mutex::new(Vec::new());
    let crashes = {
        let mut list = CRASHES.lock().unwrap_or_else(|e| e.into_inner());
        list.retain(|at| at.elapsed() < Duration::from_secs(600));
        list.push(Instant::now());
        list.len()
    };
    applog::error(&format!("the window's page crashed ({crashes} in 10 min)"));
    let shared = app.state::<Shared>();
    if shared.quitting.load(Ordering::SeqCst) {
        return;
    }
    shared.flyout.destroy(app);
    let Some(win) = app.get_webview_window(MAIN) else { return };
    let open = win.is_visible().unwrap_or(false);
    let _ = win.destroy();
    let until = Instant::now() + Duration::from_secs(5);
    while app.get_webview_window(MAIN).is_some() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
    }
    if open && crashes <= 3 {
        open_window(app);
    }
}

/// Opens the main window (flyout, a second launch). It may have to build the window, which must
/// not happen on the main thread (Tauri: building a window in an event handler or a sync command
/// deadlocks on Windows), so the work runs on a thread of its own.
fn show_window(app: &AppHandle) {
    *app.state::<Shared>().free_window_at.lock().unwrap() = None;
    let app = app.clone();
    let spawned = std::thread::Builder::new().name("show-window".into()).spawn(move || open_window(&app));
    if let Err(e) = spawned {
        applog::error(&format!("open window failed: {e}"));
    }
}

/// show_window's work; never on the main thread.
fn open_window(app: &AppHandle) {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    *app.state::<Shared>().free_window_at.lock().unwrap() = None;
    match app.get_webview_window(MAIN) {
        Some(w) => {
            let _ = w.unminimize();
            let _ = w.show();
            let _ = w.set_focus();
        }
        None => create_main_window(app, true),
    }
}

/// What a tray icon asks for (main.js tray.setHandlers).
enum TrayAction {
    /// A click: the panel above the tray.
    Toggle(tauri::Rect),
    /// A double-click or the menu's Open: close the panel the first click opened, open the app.
    Open,
}

/// Runs tray actions in the order they came, on one thread of its own: building a window must not
/// happen on the main thread, and one thread keeps a double-click's Open after its first click's
/// panel, as in Electron, where both ran on the main process in turn.
fn tray_action(app: &AppHandle, action: TrayAction) {
    static TX: std::sync::OnceLock<Mutex<Sender<TrayAction>>> = std::sync::OnceLock::new();
    let tx = TX.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<TrayAction>();
        let app = app.clone();
        let spawned = std::thread::Builder::new().name("tray-actions".into()).spawn(move || {
            for action in rx {
                let shared = app.state::<Shared>();
                let reduce = shared.setting_bool("reduceMotion");
                match action {
                    TrayAction::Toggle(rect) => {
                        let list = shared.tray.lock().unwrap().list();
                        shared.flyout.toggle(&app, rect, list, reduce);
                    }
                    TrayAction::Open => {
                        shared.flyout.hide(&app, reduce);
                        open_window(&app);
                    }
                }
            }
        });
        if let Err(e) = spawned {
            applog::error(&format!("tray actions failed: {e}"));
        }
        Mutex::new(tx)
    });
    let _ = tx.lock().unwrap().send(action);
}

/// Everything quitting stops (the panel, the watchers, the tray icons, the poller), once. Also run
/// by the updater just before it hands over to the installer.
pub(crate) fn shutdown(app: &AppHandle) {
    let shared = app.state::<Shared>();
    if shared.quitting.swap(true, Ordering::SeqCst) {
        return;
    }
    applog::info("quitting");
    shared.flyout.destroy(app);
    shared.windows.stop_watching();
    if let Some(watch) = shared.usb_watch.lock().unwrap().take() {
        watch.stop();
    }
    shared.tray.lock().unwrap().destroy_all(app);
    shared.send(Command::Stop);
    shared.store.lock().unwrap().flush();
}

fn quit_app(app: &AppHandle) {
    shutdown(app);
    // A downloaded update goes in on the way out (electron-updater's autoInstallOnAppQuit); the
    // installer then ends this process itself.
    updater::install_on_quit(app);
    app.exit(0);
}

// ---- IPC: devices ----

#[tauri::command]
async fn devices_list_live(app: AppHandle) -> Result<Vec<Value>, String> {
    let windows = app.state::<Shared>().windows.clone();
    let scan = std::thread::spawn(move || {
        windows.scan();
        windows.list()
    });
    let hid: Vec<Value> = tauri::async_runtime::spawn_blocking({
        let app = app.clone();
        move || {
            with_hid_within(&app, true, READER_BUSY_LIMIT, LIST_WAIT, |_hid, live| {
                // A receiver split into its devices is offered as those devices, not as itself.
                live.iter()
                    .filter(|d| !d.expanded)
                    .map(|d| {
                        let mut v = json!({
                            "id": d.id, "serialNumber": d.serial, "vendorId": d.vendor_id, "productId": d.product_id,
                            "product": d.product, "manufacturer": d.manufacturer, "channelCount": d.channels.len(),
                            "suggestedDriver": drivers::detect(d).map(|x| x.id()),
                        });
                        // a receiver's device, or what its table entry reads (issue #499)
                        if let Some(t) = d.device_type.or_else(|| hub_core::drivers::table::table_kind_of(d)) {
                            v["deviceType"] = json!(t);
                        }
                        v
                    })
                    .collect()
            })
            .unwrap_or_default()
        }
    })
    .await
    .map_err(|e| e.to_string())?;
    let from_windows: Vec<Value> = scan
        .join()
        .unwrap_or_default()
        .into_iter()
        .map(|d| {
            let source = match d.kind.as_str() {
                "bluetooth" => "Bluetooth",
                "xinput" => "Xbox wireless",
                "misiom" => "Misiom driver", // main.js SYSTEM_SOURCE (dddee42)
                _ => "",
            };
            let mut v = json!({ "id": d.id, "product": d.name, "manufacturer": source, "channelCount": 0, "suggestedDriver": "system" });
            // what Windows made of it: keyboard or mouse
            if let Some(t) = &d.device_type {
                v["deviceType"] = json!(t);
            }
            v
        })
        .collect();
    let cards = app.state::<Shared>().store.lock().unwrap().devices();
    let mut all: Vec<Value> = from_windows
        .into_iter()
        .chain(hid)
        .filter(|d| {
            let num = |k: &str| d.get(k).and_then(Value::as_u64).map(|v| v as u16);
            !poller::is_claimed(
                &cards,
                d["id"].as_str().unwrap_or(""),
                num("vendorId"),
                num("productId"),
                d["product"].as_str().unwrap_or(""),
                d.get("serialNumber").and_then(Value::as_str),
                d["suggestedDriver"].as_str(),
            )
        })
        .collect();
    // Supported devices first: nobody should have to hunt for them among hubs and receivers.
    all.sort_by_key(|d| d["suggestedDriver"].is_null());
    Ok(all)
}

#[tauri::command]
fn devices_list_saved(state: State<Shared>) -> Value {
    devices_object(&state.store.lock().unwrap().devices())
}

#[tauri::command]
fn devices_add(app: AppHandle, payload: Value) -> Value {
    let id = payload["id"].as_str().unwrap_or("").to_string();
    let saved = app.state::<Shared>().store.lock().unwrap().upsert(&id, |c| {
        c.driver_id = payload["driverId"].as_str().map(str::to_string);
        c.profile = serde_json::from_value(payload["profile"].clone()).ok();
        c.product = payload["product"].as_str().map(str::to_string);
        c.manufacturer = payload["manufacturer"].as_str().map(str::to_string);
        c.hidden = false;
        if let Some(t) = payload["deviceType"].as_str().filter(|t| !t.is_empty()) {
            c.device_type = Some(t.to_string());
        }
    });
    restart_poller(&app);
    saved.to_value()
}

#[tauri::command]
fn devices_remove(app: AppHandle, id: String) -> bool {
    let shared = app.state::<Shared>();
    shared.store.lock().unwrap().remove(&id);
    shared.notifier.lock().unwrap().reset(&id);
    let list = {
        let mut tray = shared.tray.lock().unwrap();
        tray.remove_device(&app, &id);
        tray.list()
    };
    shared.flyout.update(&app, list);
    restart_poller(&app);
    true
}

/// The tray icons and the flyout follow the cards' order.
#[tauri::command]
fn devices_reorder(app: AppHandle, ids: Vec<String>) -> Value {
    let shared = app.state::<Shared>();
    let saved = shared.store.lock().unwrap().reorder(&ids);
    let list = {
        let mut tray = shared.tray.lock().unwrap();
        tray.set_orders(&app, &saved);
        tray.list()
    };
    shared.flyout.update(&app, list);
    devices_object(&saved)
}

#[tauri::command]
fn devices_rename(app: AppHandle, id: String, name: Option<String>) -> Value {
    let clean = name.unwrap_or_default().trim().to_string();
    let saved = app.state::<Shared>().store.lock().unwrap().update(&id, |c| c.custom_name = (!clean.is_empty()).then_some(clean));
    restart_poller(&app);
    card_value(saved)
}

/// Custom device icon (null = the automatic one); the tray picture follows at once.
#[tauri::command]
fn devices_set_icon(app: AppHandle, id: String, icon: Option<String>) -> Value {
    let shared = app.state::<Shared>();
    let icon = icon.filter(|s| !s.is_empty());
    let saved = shared.store.lock().unwrap().update(&id, |c| c.custom_icon = icon.clone());
    let list = {
        let mut tray = shared.tray.lock().unwrap();
        tray.set_device_icon(&app, &id, icon);
        tray.list()
    };
    shared.flyout.update(&app, list);
    card_value(saved)
}

/// Old reading alert for one device: days its last reading may age (null = Settings).
#[tauri::command]
fn devices_set_stale_alert(app: AppHandle, id: String, days: Value) -> Value {
    let value = stale_days_of(&days);
    let saved = app.state::<Shared>().store.lock().unwrap().update(&id, |c| c.stale_alert_days = value);
    check_stale_readings(&app);
    card_value(saved)
}

/// Low battery level for one device (null = the level in Settings).
#[tauri::command]
fn devices_set_alert(state: State<Shared>, id: String, threshold: Value) -> Value {
    let n = match &threshold {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        Value::Bool(b) => Some(*b as u8 as f64),
        _ => None,
    };
    let value = n.filter(|n| !n.is_nan()).map(|n| hub_core::drivers::exchange::js_round(n).clamp(5.0, 95.0));
    card_value(state.store.lock().unwrap().update(&id, |c| c.alert_threshold = value))
}

/// Hide a device without forgetting it: the poller skips hidden devices, so this also drops its
/// tray icon and pending notification state.
#[tauri::command]
fn devices_set_hidden(app: AppHandle, id: String, hidden: bool) -> Value {
    let shared = app.state::<Shared>();
    let saved = shared.store.lock().unwrap().update(&id, |c| c.hidden = hidden);
    if hidden {
        shared.notifier.lock().unwrap().reset(&id);
        shared.tray.lock().unwrap().remove_device(&app, &id);
    }
    restart_poller(&app);
    card_value(saved)
}

#[tauri::command]
async fn devices_capture(app: AppHandle, id: String) -> Result<Value, String> {
    let cancel = {
        let shared = app.state::<Shared>();
        shared.capture_cancelled.store(false, Ordering::SeqCst);
        shared.capture_cancelled.clone()
    };
    tauri::async_runtime::spawn_blocking(move || {
        with_hid_within(&app, false, READER_BUSY_LIMIT, CAPTURE_WAIT, move |hid, live| {
            if cancel.load(Ordering::SeqCst) {
                return Ok(json!([]));
            }
            let device = live.iter().find(|d| d.id == id).cloned().ok_or_else(|| "device not connected".to_string())?;
            capture(hid, &device, &cancel)
        })
        .unwrap_or_else(|_| Err("the device reader stopped".into()))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The calibration scan (inspector.js capture); the renderer shows the frames as they are.
fn capture(hid: &mut hub_core::Hid, device: &LogicalDevice, cancel: &AtomicBool) -> Result<Value, String> {
    let frames = drivers::inspector::capture(hid, device, &mut |_| {}, cancel)?;
    serde_json::to_value(frames).map_err(|e| e.to_string())
}

#[tauri::command]
fn devices_cancel_capture(state: State<Shared>) -> bool {
    state.capture_cancelled.store(true, Ordering::SeqCst);
    true
}

#[tauri::command]
async fn devices_poll_now(app: AppHandle) -> Result<Vec<Value>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (tx, rx) = std::sync::mpsc::channel();
        app.state::<Shared>().send(Command::Poll { force: true, only: None, reply: Some(tx) });
        let updated = rx.recv_timeout(REFRESH_WAIT).unwrap_or_else(|_| app.state::<Shared>().store.lock().unwrap().devices());
        updated.iter().map(Card::to_value).collect()
    })
    .await
    .map_err(|e| e.to_string())
}

// ---- IPC: settings ----

#[tauri::command]
fn settings_get(state: State<Shared>) -> Value {
    Value::Object(state.settings())
}

const STARTUP_OFF_TITLE: &str = "Windows has startup turned off for Battery Hub.";
const STARTUP_OFF_BODY: &str = "Turn Battery Hub on in Windows Settings > Apps > Startup.";
const STARTUP_OPEN: &str = "Open Startup settings";

/// Start with Windows, as the settings now say. Returns the settings: when Windows keeps the Store's copy
/// off (switched off in Task Manager), the switch goes back at once and a notification says where to turn
/// it on (main.js applyStartupTask).
fn apply_autostart(app: &AppHandle, settings: Map<String, Value>) -> Map<String, Value> {
    let b = |k: &str| settings.get(k).and_then(Value::as_bool).unwrap_or(false);
    let wanted = b("launchAtLogin");
    let on = match autostart::apply(wanted, b("startMinimized")) {
        Ok(on) => on,
        Err(e) => {
            applog::error(&format!("start with Windows failed: {e}"));
            return settings;
        }
    };
    if on == wanted {
        return settings;
    }
    applog::info(&format!("start with Windows: asked for {wanted}, Windows says {on}"));
    if wanted {
        let on_click = Box::new(|action: Option<String>| {
            if action.as_deref() == Some("startup") {
                let _ = tauri_plugin_opener::open_url("ms-settings:startupapps", None::<&str>);
            }
        });
        tell(app, STARTUP_OFF_TITLE, STARTUP_OFF_BODY, "app", &[(STARTUP_OPEN, "startup")], on_click);
    }
    let patch = Map::from_iter([("launchAtLogin".to_string(), json!(on))]);
    app.state::<Shared>().store.lock().unwrap().set_settings(&patch)
}

#[tauri::command]
fn settings_set(app: AppHandle, patch: Map<String, Value>) -> Value {
    let shared = app.state::<Shared>();
    let mut after = shared.store.lock().unwrap().set_settings(&patch);
    let has = |k: &str| patch.contains_key(k);
    // The Store's startup task knows nothing of Start minimized (autostart::starts_hidden).
    if has("launchAtLogin") || (has("startMinimized") && !msix::is_store()) {
        after = apply_autostart(&app, after);
    }
    let b = |k: &str| after.get(k).and_then(Value::as_bool).unwrap_or(false);

    if has("theme") {
        apply_theme(&app);
    }
    if has("pollIntervalSec") {
        restart_poller(&app);
    }
    if has("notifyStale") || has("notifyStaleDays") {
        check_stale_readings(&app);
    }
    if has("language") {
        let lang = shared.lang();
        shared.tray.lock().unwrap().set_lang(&app, lang);
    }
    if has("trayEnabled") {
        if b("trayEnabled") {
            shared.tray.lock().unwrap().start(&app);
            restart_poller(&app);
        } else {
            shared.tray.lock().unwrap().hide_all(&app);
        }
    }
    if has("trayShowType") {
        shared.tray.lock().unwrap().set_show_type(&app, b("trayShowType"));
    }
    if has("sortMode") {
        let mode = after.get("sortMode").and_then(Value::as_str).unwrap_or("urgent").to_string();
        let list = {
            let mut tray = shared.tray.lock().unwrap();
            tray.set_sort_mode(&app, &mode);
            tray.list()
        };
        shared.flyout.update(&app, list);
    }
    if has("trayMode") {
        let mode = after.get("trayMode").and_then(Value::as_str).unwrap_or("list").to_string();
        let mut tray = shared.tray.lock().unwrap();
        tray.set_mode(&app, &mode);
        if !b("trayEnabled") {
            tray.hide_all(&app); // switching mode repaints the icons; keep them off
        }
    }
    Value::Object(after)
}

// ---- IPC: app ----

#[tauri::command]
fn app_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// updater.rs; a copy that isn't installed answers like an unpackaged Electron build ("dev"), the
/// Microsoft Store's "store" (the page then has no update button).
#[tauri::command]
fn app_check_updates(app: AppHandle) -> Value {
    updater::check_now(&app)
}

#[tauri::command]
fn app_install_update(app: AppHandle) {
    updater::install_now(&app);
}

#[tauri::command]
fn app_open_external(url: String) -> Result<(), String> {
    if !url.to_lowercase().starts_with("https://") {
        return Ok(());
    }
    tauri_plugin_opener::open_url(url, None::<&str>).map_err(|e| e.to_string())
}

#[tauri::command]
fn app_quit(app: AppHandle) {
    quit_app(&app);
}

// ---- IPC: support (support.rs: Check for problems, device reports, reports without GitHub) ----

#[tauri::command]
async fn support_run(app: AppHandle) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || support::run(&app)).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn support_device_report(app: AppHandle, request: Value) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || support::device_report(&app, &request)).await.map_err(|e| e.to_string())?
}

/// "It works": opens the filled-in form, and remembers the device so the card doesn't come back.
#[tauri::command]
async fn support_works_report(app: AppHandle, id: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || support::works_report(&app, &id)).await.map_err(|e| e.to_string())?
}

/// Remembers that this PC opened a report on a piece of hardware, so it isn't sent again.
#[tauri::command]
fn support_mark_reported(state: State<Shared>, hardware: Value) {
    let Some(hw) = hardware.as_str() else { return };
    let valid = hw.len() == 9
        && hw.as_bytes()[4] == b':'
        && hw.chars().enumerate().all(|(i, c)| i == 4 || c.is_ascii_digit() || ('A'..='F').contains(&c));
    if !valid {
        return;
    }
    let mut store = state.store.lock().unwrap();
    let mut reported = store.setting("reportedDevices").as_object().cloned().unwrap_or_default();
    reported.insert(hw.to_string(), json!(now_ms()));
    let mut patch = Map::new();
    patch.insert("reportedDevices".into(), Value::Object(reported));
    store.set_settings(&patch);
}

/// A built-in device nobody has confirmed on hardware yet: its card asks whether the level is right
/// (main.js 'support:is-unconfirmed').
#[tauri::command]
fn support_is_unconfirmed(id: Value) -> bool {
    // hardwareOf reads String(id); only a "vendor:product:serial" string can match.
    id.as_str().is_some_and(hub_core::unconfirmed::is_unconfirmed)
}

/// Reports without a GitHub account need the relay, which is off in this version (as in Electron).
#[tauri::command]
fn support_relay_available() -> bool {
    support::relay_available()
}

#[tauri::command]
async fn support_send_direct(app: AppHandle, form: Value, hardware: Value) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || support::send_direct(&app, &form, &hardware)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn support_my_reports(app: AppHandle) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || support::my_reports(&app)).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn support_reply(app: AppHandle, number: Value, text: Value) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || support::reply(&app, &number, &text)).await.map_err(|e| e.to_string())?
}

// ---- IPC: flyout and window ----

#[tauri::command]
fn flyout_data(state: State<Shared>) -> Vec<tray::Info> {
    state.flyout.current()
}

#[tauri::command]
fn flyout_hide(app: AppHandle) {
    let shared = app.state::<Shared>();
    let reduce = shared.setting_bool("reduceMotion");
    shared.flyout.hide(&app, reduce);
}

#[tauri::command]
fn flyout_open_app(app: AppHandle) {
    flyout_hide(app.clone());
    show_window(&app);
}

#[tauri::command]
fn window_minimize(window: tauri::WebviewWindow) {
    let _ = window.minimize();
}

#[tauri::command]
fn window_close(window: tauri::WebviewWindow) {
    let _ = window.close();
}

#[tauri::command]
fn window_drag(window: tauri::WebviewWindow) {
    let _ = window.start_dragging();
}

/// design.js: the device cards' size and gap and the rest of the window's width, measured from
/// the page's styles, for the window's width to snap to whole cards (window_snap.rs).
#[tauri::command]
fn window_grid(window: tauri::WebviewWindow, card: f64, gap: f64, chrome: f64) {
    if window.label() == MAIN {
        window_snap::set_grid(&window, card, gap, chrome);
    }
}

#[tauri::command]
fn window_toggle_maximize(window: tauri::WebviewWindow) {
    if window.is_maximized().unwrap_or(false) {
        let _ = window.unmaximize();
    } else {
        let _ = window.maximize();
    }
}

// ---- start ----

fn roaming(app: &AppHandle) -> PathBuf {
    msix::settings_root(app.path().data_dir().unwrap_or_else(|_| std::env::temp_dir()), [DATA_DIR, ELECTRON_DIR])
}

/// battery-hub.log, in the settings folder (made here if it is new).
fn log_file(app: &AppHandle) -> PathBuf {
    let dir = roaming(app).join(DATA_DIR);
    let _ = std::fs::create_dir_all(&dir);
    dir.join("battery-hub.log")
}

fn data_dir(app: &AppHandle) -> PathBuf {
    let roaming = roaming(app);
    let dir = roaming.join(DATA_DIR);
    // First start: take over the Electron app's devices, names, alert levels and history.
    let file = dir.join("battery-hub.json");
    let electron = roaming.join(ELECTRON_DIR).join("battery-hub.json");
    if !file.exists() && electron.exists() {
        if let Err(e) = store::import_file(&electron, &file) {
            applog::error(&format!("the Electron app's settings weren't taken over: {e}"));
        }
    }
    dir
}

/// Says that the settings file couldn't be used, and what is used instead.
fn tell_recovered(app: &AppHandle, what: Recovered) {
    let (title, body) = match what {
        Recovered::FromBackup => ("Settings restored", "The settings file was damaged, so Battery Hub went back to its last good copy."),
        Recovered::Empty => ("Settings start over", "The settings file was damaged and there was no good copy. Your devices need to be added again."),
    };
    applog::error(&format!("settings file not used: {what:?}"));
    post(app, &Alert { title: title.into(), body: body.into(), icon: "app" });
}

fn setup(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let handle = app.handle().clone();
    hub_core::log::set_sink(applog::line);
    applog::init(log_file(&handle));
    let dir = data_dir(&handle);
    if let Err(e) = toast::init(&dir) {
        applog::error(&format!("toast setup failed: {e}"));
    }
    // --test-alert: one low-battery alert, to see that alerts reach Windows.
    if std::env::args().any(|a| a == "--test-alert") {
        let a = hub_core::notifier::alert_low("Test mouse", 15);
        if let Err(e) = toast::show(&a.title, &a.body, a.icon) {
            applog::error(&format!("test alert failed: {e}"));
        }
    }
    applog::info(&format!("app ready (v{}, Rust{})", env!("CARGO_PKG_VERSION"), if msix::is_store() { ", Microsoft Store" } else { "" }));

    let mut store = Store::open(&dir.join("battery-hub.json"));
    if !identity::get().preview {
        store.own(env!("CARGO_PKG_VERSION")); // the installer never replaces it with the Electron app's again
    }
    let recovered = store.recovered();
    let store = Arc::new(Mutex::new(store));
    let (tray_mode, show_type, sort_mode, language, tray_enabled, start_minimized, login) = {
        let s = store.lock().unwrap();
        (
            s.setting_str("trayMode"),
            s.setting_bool("trayShowType"),
            s.setting_str("sortMode"),
            s.setting_str("language"),
            s.setting_bool("trayEnabled"),
            s.setting_bool("startMinimized"),
            s.setting_bool("launchAtLogin"),
        )
    };
    let lang = lang::resolve_language(&language, &lang::system_locale());
    let windows: Arc<dyn WindowsSource> = Arc::new(SystemWindows);
    app.manage(updater::Updates::default());
    app.manage(Shared {
        store: store.clone(),
        poller: Mutex::new(None),
        windows: windows.clone(),
        notifier: Mutex::new(Notifier::new()),
        tray: Mutex::new(tray::Tray::new(&tray_mode, show_type, &sort_mode, lang)),
        flyout: flyout::Flyout::default(),
        capture_cancelled: Arc::new(AtomicBool::new(false)),
        quitting: AtomicBool::new(false),
        free_window_at: Mutex::new(None),
        usb_watch: Mutex::new(None),
    });
    if let Some(what) = recovered {
        tell_recovered(&handle, what);
    }
    // tray.js watchTaskbarTheme: dark-ink pictures on a light taskbar (#377).
    app.state::<Shared>().tray.lock().unwrap().set_light_taskbar(&handle, taskbar::light());
    // main.js seedTray (upgrade-electron 4b74364): the tray starts on the readings the last run saved,
    // instead of the app's own icon until this run's first reading (issue #468). Not through
    // broadcast(): an old reading must not raise an alert again. Before start(), so nothing is drawn
    // twice: the tray draws nothing until it starts.
    if tray_enabled {
        let cards = store.lock().unwrap().devices();
        let shared = app.state::<Shared>();
        let mut seeded = shared.tray.lock().unwrap();
        for card in cards.iter().filter(|c| !c.hidden) {
            seeded.update_device(&handle, tray::Info::of(card));
        }
    }
    // The icons show at once (list mode: the face; per-device: the app icon until a device reads),
    // painted for the taskbar above; with the tray off nothing shows until it is turned on.
    if tray_enabled {
        app.state::<Shared>().tray.lock().unwrap().start(&handle);
    }
    match autostart::sync(login, start_minimized) {
        Ok(on) if on != login => {
            let patch = Map::from_iter([("launchAtLogin".to_string(), json!(on))]);
            store.lock().unwrap().set_settings(&patch);
        }
        Ok(_) => {}
        Err(e) => applog::error(&format!("start with Windows failed: {e}")),
    }

    // Started hidden, there is no window until it is opened from the tray.
    let args: Vec<String> = std::env::args().collect();
    if !autostart::starts_hidden(&args, tray_enabled, start_minimized, msix::is_store()) {
        create_main_window(&handle, true);
    }

    let on_update = {
        let h = handle.clone();
        Box::new(move |card: &Card| broadcast(&h, card))
    };
    let on_changed = {
        let h = handle.clone();
        Box::new(move |dropped: Option<&str>| cards_changed(&h, dropped))
    };
    let poller = poller::spawn(store, windows, Box::new(MchoseHeadsets::default()), on_update, on_changed);
    *app.state::<Shared>().poller.lock().unwrap() = Some(poller.tx.clone());
    // main.js: usbWatch.start(() => poller.onUsbChange())
    let usb_tx = Mutex::new(poller.tx.clone());
    let watch = UsbWatch::start(move || {
        let _ = usb_tx.lock().unwrap().send(Command::UsbChanged);
    });
    *app.state::<Shared>().usb_watch.lock().unwrap() = Some(watch);
    std::mem::forget(poller); // the thread lives as long as the app; quitting sends Stop

    // A device with no reading sends no updates, so its old reading alert is checked on a clock;
    // a hidden window and flyout are freed after a while.
    let h = handle.clone();
    std::thread::Builder::new().name("timers".into()).spawn(move || {
        check_stale_readings(&h);
        let mut last_stale = Instant::now();
        let mut last_taskbar = Instant::now();
        let mut woke = false;
        loop {
            let before = (Instant::now(), std::time::SystemTime::now());
            std::thread::sleep(TICK);
            let shared = h.state::<Shared>();
            // After sleep the readings are old and the devices take a moment to come back: they are
            // read again one tick later, not at the next poll (up to an hour away).
            if std::mem::replace(&mut woke, slept(before.0.elapsed(), before.1.elapsed().unwrap_or_default())) {
                applog::info("the PC woke up: reading the devices again");
                shared.send(Command::Poll { force: true, only: None, reply: None });
            }
            if last_taskbar.elapsed() >= Duration::from_secs(60) {
                last_taskbar = Instant::now();
                check_taskbar(&h);
            }
            if shared.quitting.load(Ordering::SeqCst) {
                return;
            }
            shared.store.lock().unwrap().save_if_due();
            if last_stale.elapsed() >= STALE_CHECK_EVERY {
                last_stale = Instant::now();
                check_stale_readings(&h);
            }
            let free = shared.free_window_at.lock().unwrap().is_some_and(|t| Instant::now() >= t);
            if !free && !shared.flyout.is_idle() {
                continue; // nothing to free: the main thread isn't woken
            }
            let h2 = h.clone();
            let _ = h.run_on_main_thread(move || {
                let s = h2.state::<Shared>();
                if free {
                    *s.free_window_at.lock().unwrap() = None;
                    if let Some(w) = h2.get_webview_window(MAIN) {
                        if !w.is_visible().unwrap_or(true) {
                            let _ = w.destroy();
                        }
                    }
                }
                s.flyout.free_if_idle(&h2);
            });
        }
    })?;
    // main.js scheduleReplyChecks: replies to reports sent without an account (none until the
    // relay has an address).
    support::schedule_reply_checks(&handle);
    updater::schedule(&handle);
    // Beside the Electron app (the beta), offer to close it: two apps polling the same devices
    // can make them stop answering.
    electron::watch(handle.clone());
    Ok(())
}

fn main() {
    // One while reading a device is caught there (reader.rs). Anywhere else the app can't go on: a
    // lock or a thread it needs may be gone.
    std::panic::set_hook(Box::new(|info| {
        let caught = hub_core::reader::is_guarded();
        applog::line(if caught { "ERROR" } else { "FATAL" }, &format!("panic: {info}"));
        if !caught {
            std::process::abort();
        }
    }));
    let mut context = tauri::generate_context!();
    let me = identity::init(context.config());
    // The installer's steps (install.rs) run and exit before anything else starts.
    let args: Vec<String> = std::env::args().collect();
    if let Some(code) = install::run(&args) {
        std::process::exit(code);
    }
    let embedded = context.set_assets(Box::new(theme::Empty));
    context.set_assets(Box::new(theme::Design { inner: embedded, preview: me.preview }));
    let app = tauri::Builder::default()
        // a second launch just shows the running window
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_window(app)))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            devices_list_live,
            devices_list_saved,
            devices_add,
            devices_remove,
            devices_reorder,
            devices_rename,
            devices_set_icon,
            devices_set_stale_alert,
            devices_set_alert,
            devices_set_hidden,
            devices_capture,
            devices_cancel_capture,
            devices_poll_now,
            settings_get,
            settings_set,
            app_version,
            app_check_updates,
            app_install_update,
            app_open_external,
            app_quit,
            support_run,
            support_device_report,
            support_works_report,
            support_mark_reported,
            support_is_unconfirmed,
            support_relay_available,
            support_send_direct,
            support_my_reports,
            support_reply,
            flyout_data,
            flyout_hide,
            flyout_open_app,
            window_minimize,
            window_close,
            window_drag,
            window_toggle_maximize,
            window_grid,
        ])
        .on_menu_event(|app, event| match event.id().as_ref() {
            tray::MENU_OPEN => tray_action(app, TrayAction::Open),
            tray::MENU_QUIT => quit_app(app),
            tray::MENU_UPDATE => updater::install_now(app),
            _ => {}
        })
        .on_tray_icon_event(|app, event| {
            // A click opens the small panel; a double-click opens the app itself. Electron's tray
            // click is the button going down (WM_LBUTTONDOWN), and the second press of a
            // double-click comes as WM_LBUTTONDBLCLK alone, so the panel opens once and the app's
            // window takes over. Taking the button going up instead would add a click after the
            // double-click and reopen the panel over the app.
            match event {
                TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Down, rect, .. } => {
                    tray_action(app, TrayAction::Toggle(rect));
                }
                TrayIconEvent::DoubleClick { button: MouseButton::Left, .. } => tray_action(app, TrayAction::Open),
                _ => {}
            }
        })
        .setup(setup)
        .build(context)
        .expect("error while starting Battery Hub");
    app.run(|app, event| match event {
        // With close-to-tray the window hides rather than closes: keep running in the tray.
        RunEvent::ExitRequested { api, code: None, .. } => api.prevent_exit(),
        // Also when Windows shuts down: what isn't saved yet is.
        RunEvent::Exit => {
            applog::info("the app ended");
            app.state::<Shared>().store.lock().unwrap().flush();
        }
        // Windows says the theme changed: the taskbar may have too.
        RunEvent::WindowEvent { event: WindowEvent::ThemeChanged(_), .. } => check_taskbar(app),
        _ => {}
    });
}

/// The timers' step.
const TICK: Duration = Duration::from_secs(5);

/// Whether the PC slept during one step: it took far longer than asked, by either clock (one of them
/// may stand still in sleep).
fn slept(running: Duration, wall: Duration) -> bool {
    running.max(wall) > TICK + Duration::from_secs(25)
}

/// tray.js checkTaskbarTheme: the registry read off the main thread, the repaint on it.
fn check_taskbar(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let light = taskbar::light();
        let h = app.clone();
        let _ = app.run_on_main_thread(move || {
            h.state::<Shared>().tray.lock().unwrap().set_light_taskbar(&h, light);
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_that_took_far_too_long_was_sleep() {
        let s = Duration::from_secs;
        assert!(!slept(s(5), s(5)));
        assert!(!slept(s(20), s(5)), "a busy PC");
        assert!(slept(s(5), s(3600)) && slept(s(3600), s(3600)));
    }

    /// The real pages in hidden windows of an app of its own (no tray, devices or settings): they load
    /// past the guard, a link to elsewhere doesn't, and the browser's keys are off.
    #[cfg(windows)]
    #[test]
    #[ignore = "starts WebView2"]
    fn the_real_pages_load_and_nothing_else_does() {
        use std::sync::mpsc;
        use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Settings3;
        use windows::core::Interface;
        let data = std::env::temp_dir().join(format!("battery-hub-page-test-{}", std::process::id()));
        let mut context = tauri::generate_context!();
        context.config_mut().identifier = "hub.battery.page-test".into();
        context.config_mut().app.windows.clear();
        let (tx, rx) = mpsc::channel::<(String, String)>();
        let app = tauri::Builder::default().any_thread().build(context).unwrap();
        for page in ["index", "flyout"] {
            let tx = tx.clone();
            WebviewWindowBuilder::new(&app, page, WebviewUrl::App(format!("{page}.html").into()))
                .visible(false)
                .focused(false)
                .data_directory(data.clone())
                .on_navigation(is_own_page)
                .on_page_load(move |win, load| {
                    if load.event() == tauri::webview::PageLoadEvent::Finished {
                        let _ = tx.send((win.label().to_string(), load.url().to_string()));
                    }
                })
                .build()
                .unwrap();
        }
        let handle = app.handle().clone();
        let watcher = std::thread::spawn(move || {
            let wait = Duration::from_secs(20);
            let mut loaded: Vec<_> = (0..2).filter_map(|_| rx.recv_timeout(wait).ok()).collect();
            loaded.sort();
            let win = handle.get_webview_window("index").unwrap();
            let (keys_tx, keys_rx) = mpsc::channel();
            let _ = win.with_webview(move |page| unsafe {
                let core = page.controller().CoreWebView2().unwrap();
                no_browser_keys(&core);
                let mut on = windows::core::BOOL(1);
                core.Settings().unwrap().cast::<ICoreWebView2Settings3>().unwrap().AreBrowserAcceleratorKeysEnabled(&mut on).unwrap();
                let _ = keys_tx.send(on.as_bool());
            });
            let keys = keys_rx.recv_timeout(wait);
            let _ = win.eval("location.href = 'https://example.invalid/'");
            let left = rx.recv_timeout(Duration::from_secs(3)).ok();
            let url = win.url().map(|u| u.to_string());
            handle.exit(0);
            (loaded, keys, left, url)
        });
        app.run_return(|_, _| {});
        let (loaded, keys, left, url) = watcher.join().unwrap();
        let _ = std::fs::remove_dir_all(&data);
        println!("{loaded:?} {keys:?} {left:?} {url:?}");
        assert_eq!(loaded.len(), 2, "{loaded:?}");
        assert_eq!(keys, Ok(false));
        // WebView2 reports a refused navigation as finished too, at the page that stays.
        assert!(left.is_none_or(|(_, url)| url.contains("tauri.localhost")));
        assert!(url.unwrap().contains("tauri.localhost"));
    }

    #[test]
    fn the_windows_only_show_the_apps_own_pages() {
        let own = |u: &str| is_own_page(&tauri::Url::parse(u).unwrap());
        assert!(own("http://tauri.localhost/index.html") && own("https://tauri.localhost/flyout.html") && own("tauri://localhost/index.html"));
        assert!(!own("https://github.com/") && !own("file:///C:/x.html") && !own("https://tauri.localhost.example.com/"));
    }
}
