//! The small glass panel above the tray (port of src/main/flyout.js). Built on the first click and
//! hidden rather than closed, so the next clicks open it at once; a minute after it was last open
//! it is freed, and the click after that builds it again.

use std::time::{Duration, Instant};

use tauri::window::{Effect, EffectsBuilder};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, Rect, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use crate::tray::Info;

const LABEL: &str = "flyout";
const WIDTH: f64 = 300.0;
const ROW: f64 = 45.0;
const CHROME: f64 = 62.0;
const EXIT_MS: u64 = 90;
const EDGE: f64 = 12.0;
pub const FREE_AFTER: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct Flyout {
    items: Vec<Info>,
    hidden_at: Option<Instant>,
    /// When it was hidden last, for freeing it a minute later.
    free_at: Option<Instant>,
}

impl Flyout {
    pub fn current(&self) -> Vec<Info> {
        self.items.clone()
    }

    /// Devices come in the cards' order (tray.list()).
    pub fn update(&mut self, app: &AppHandle, devices: Vec<Info>) {
        self.items = devices;
        if app.get_webview_window(LABEL).is_some() {
            let _ = app.emit_to(LABEL, "flyout-data", &self.items);
        }
    }

    pub fn toggle(&mut self, app: &AppHandle, tray_rect: Rect, devices: Vec<Info>, reduce_motion: bool) {
        // Clicking the tray icon while open blurs the panel first; don't reopen on that same click.
        if self.hidden_at.is_some_and(|t| t.elapsed() < Duration::from_millis(250)) {
            return;
        }
        let win = match app.get_webview_window(LABEL) {
            Some(w) => w,
            None => match create(app) {
                Ok(w) => w,
                Err(e) => {
                    crate::applog::error(&format!("flyout failed: {e}"));
                    return;
                }
            },
        };
        self.update(app, devices);
        place(app, &win, tray_rect, self.items.len());
        self.free_at = None;
        let _ = app.emit_to(LABEL, "flyout-open", !reduce_motion);
        let _ = win.show();
        let _ = win.set_focus();
    }

    /// Hide it (on blur, Escape or a click on a row). With motion on, the page plays its exit first.
    pub fn hide(&mut self, app: &AppHandle, reduce_motion: bool) {
        let Some(win) = app.get_webview_window(LABEL) else { return };
        if !win.is_visible().unwrap_or(false) {
            return;
        }
        self.hidden_at = Some(Instant::now());
        self.free_at = Some(Instant::now() + FREE_AFTER);
        if reduce_motion {
            let _ = win.hide();
            return;
        }
        let _ = app.emit_to(LABEL, "flyout-close", ());
        let w = win.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(EXIT_MS));
            let _ = w.hide();
        });
    }

    /// Free a flyout hidden for a minute (its page holds memory). Called from a timer.
    pub fn free_if_idle(&mut self, app: &AppHandle) {
        if self.free_at.is_some_and(|t| Instant::now() >= t) {
            self.free_at = None;
            if let Some(win) = app.get_webview_window(LABEL) {
                if !win.is_visible().unwrap_or(false) {
                    let _ = win.destroy();
                }
            }
        }
    }

    pub fn destroy(&mut self, app: &AppHandle) {
        if let Some(win) = app.get_webview_window(LABEL) {
            let _ = win.destroy();
        }
    }
}

fn create(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    let win = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("flyout.html".into()))
        .title("Battery Hub (Rust)")
        .inner_size(WIDTH, CHROME + ROW)
        .decorations(false)
        .transparent(true)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .shadow(true)
        .visible(false)
        .effects(EffectsBuilder::new().effect(Effect::Acrylic).build())
        .initialization_script(crate::BRIDGE)
        .initialization_script(crate::THEME)
        .build()?;
    let handle = app.clone();
    win.on_window_event(move |event| {
        if let tauri::WindowEvent::Focused(false) = event {
            let state = handle.state::<crate::Shared>();
            let reduce = state.store.lock().unwrap().setting_bool("reduceMotion");
            state.flyout.lock().unwrap().hide(&handle, reduce);
        }
    });
    Ok(win)
}

/// Above the tray icon, at the bottom of the work area of the screen it is on.
fn place(app: &AppHandle, win: &WebviewWindow, tray: Rect, rows: usize) {
    let scale = win.scale_factor().unwrap_or(1.0);
    let pos: PhysicalPosition<f64> = tray.position.to_physical(scale);
    let size: PhysicalSize<f64> = tray.size.to_physical(scale);
    let width = WIDTH * scale;
    let height = (CHROME + ROW * rows.max(1) as f64) * scale;
    let edge = EDGE * scale;
    let (wx, wy, ww, wh) = match app.monitor_from_point(pos.x, pos.y).ok().flatten() {
        Some(m) => {
            let area = m.work_area();
            (area.position.x as f64, area.position.y as f64, area.size.width as f64, area.size.height as f64)
        }
        None => (0.0, 0.0, 1920.0 * scale, 1040.0 * scale),
    };
    let x = (pos.x + size.width / 2.0 - width / 2.0).min(wx + ww - width - edge).max(wx + edge);
    let y = wy + wh - height - edge;
    let _ = win.set_size(PhysicalSize::new(width.round() as u32, height.round() as u32));
    let _ = win.set_position(PhysicalPosition::new(x.round() as i32, y.round() as i32));
}
