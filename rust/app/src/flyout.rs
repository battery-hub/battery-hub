//! The small glass panel above the tray (port of src/main/flyout.js). Built on the first click and
//! hidden rather than closed, so the next clicks open it at once; a minute after it was last open
//! it is freed, and the click after that builds it again.
//!
//! Two rules keep the app from freezing (a WebView2 window is built by pumping the main thread):
//! - `toggle` builds the window, so it must not run on the main thread: the tray click hands it
//!   to a thread of its own (Tauri: building a window in an event handler or a sync command
//!   deadlocks on Windows).
//! - The panel's own state sits behind a short lock that is never held during a window call, so
//!   the main thread (its blur handler, a device update) never waits on a thread that is waiting
//!   for the main thread.
//! - A new panel is shown once its page has loaded (Electron's ready-to-show): shown earlier, the
//!   page misses the open event and Windows may hide the half-built window again.

use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, Rect, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use crate::tray::Info;

const LABEL: &str = "flyout";
// The design's tray panel (Figma 4:251): 320 wide; 16 padding, a 20 px header and 8 px gaps, each row
// 40 px (6 + 18 + 6 + 4 + 6) plus its gap, and the 1 px border.
const WIDTH: f64 = 320.0;
const ROW: f64 = 48.0;
const CHROME: f64 = 54.0;
const EXIT_MS: u64 = 90;
const EDGE: f64 = 12.0;
pub const FREE_AFTER: Duration = Duration::from_secs(60);

#[derive(Default)]
struct State {
    items: Vec<Info>,
    hidden_at: Option<Instant>,
    /// When it was hidden last, for freeing it a minute later.
    free_at: Option<Instant>,
    /// The page has loaded (it listens for the open event).
    ready: bool,
    /// An open waiting for the page to load (with motion or not).
    pending: Option<bool>,
}

#[derive(Default)]
pub struct Flyout {
    state: Mutex<State>,
    /// One build or show at a time (two quick clicks).
    opening: Mutex<()>,
}

impl Flyout {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn current(&self) -> Vec<Info> {
        self.state().items.clone()
    }

    /// Devices come in the cards' order (tray.list()).
    pub fn update(&self, app: &AppHandle, devices: Vec<Info>) {
        let items = {
            let mut s = self.state();
            s.items = devices;
            s.items.clone()
        };
        if app.get_webview_window(LABEL).is_some() {
            let _ = app.emit_to(LABEL, "flyout-data", &items);
        }
    }

    /// Show the panel above the tray icon (or leave it, right after a blur). Builds the window
    /// when needed, so never call this on the main thread.
    pub fn toggle(&self, app: &AppHandle, tray_rect: Rect, devices: Vec<Info>, reduce_motion: bool) {
        let _one = self.opening.lock().unwrap_or_else(|e| e.into_inner());
        let items = {
            let mut s = self.state();
            // Clicking the tray icon while open blurs the panel first; don't reopen on that click.
            if s.hidden_at.is_some_and(|t| t.elapsed() < Duration::from_millis(250)) {
                return;
            }
            s.items = devices;
            s.free_at = None;
            s.items.clone()
        };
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
        place(app, &win, tray_rect, items.len());
        let now = {
            let mut s = self.state();
            if !s.ready {
                s.pending = Some(reduce_motion);
            }
            s.ready
        };
        if now {
            open(app, &win, &items, reduce_motion);
        }
    }

    /// The page has loaded: an open that waited for it happens now.
    fn page_ready(&self, app: &AppHandle, win: &WebviewWindow) {
        let (pending, items) = {
            let mut s = self.state();
            s.ready = true;
            (s.pending.take(), s.items.clone())
        };
        if let Some(reduce_motion) = pending {
            open(app, win, &items, reduce_motion);
        }
    }

    /// Hide it (on blur, Escape or a click on a row). With motion on, the page plays its exit first.
    pub fn hide(&self, app: &AppHandle, reduce_motion: bool) {
        // flyout.js openAsked++: a panel still loading doesn't pop up after this (a tray
        // double-click opens the app right after its first click asked for the panel).
        self.state().pending = None;
        let Some(win) = app.get_webview_window(LABEL) else { return };
        if !win.is_visible().unwrap_or(false) {
            return;
        }
        {
            let mut s = self.state();
            s.hidden_at = Some(Instant::now());
            s.free_at = Some(Instant::now() + FREE_AFTER);
        }
        if reduce_motion {
            let _ = win.hide();
            return;
        }
        let _ = app.emit_to(LABEL, "flyout-close", ());
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(EXIT_MS));
            let _ = win.hide();
        });
    }

    /// Whether [`free_if_idle`](Self::free_if_idle) has something to free now.
    pub fn is_idle(&self) -> bool {
        self.state().free_at.is_some_and(|t| Instant::now() >= t)
    }

    /// Free a flyout hidden for a minute (its page holds memory). Called from a timer.
    pub fn free_if_idle(&self, app: &AppHandle) {
        let due = {
            let mut s = self.state();
            let due = s.free_at.is_some_and(|t| Instant::now() >= t);
            if due {
                s.free_at = None;
            }
            due
        };
        if due {
            if let Some(win) = app.get_webview_window(LABEL) {
                if !win.is_visible().unwrap_or(false) {
                    self.state().ready = false;
                    let _ = win.destroy();
                }
            }
        }
    }

    pub fn destroy(&self, app: &AppHandle) {
        self.state().ready = false;
        if let Some(win) = app.get_webview_window(LABEL) {
            let _ = win.destroy();
        }
    }
}

fn open(app: &AppHandle, win: &WebviewWindow, items: &[Info], reduce_motion: bool) {
    let _ = app.emit_to(LABEL, "flyout-data", items);
    let _ = app.emit_to(LABEL, "flyout-open", !reduce_motion);
    let _ = win.show();
    let _ = win.set_focus();
}

fn create(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    let win = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("flyout.html".into()))
        .title(crate::identity::get().name.as_str())
        .inner_size(WIDTH, CHROME + ROW)
        .decorations(false)
        .transparent(true)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .skip_taskbar(true)
        .always_on_top(true)
        // The panel draws its own rounded, solid surface (ui/flyout.css): no glass, and no window
        // shadow, which would be square around the rounded corners.
        .shadow(false)
        .visible(false)
        .theme(crate::theme_setting(app))
        .on_navigation(crate::is_own_page)
        .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
        .initialization_script(crate::BRIDGE)
        .initialization_script(crate::theme::flags_script())
        .initialization_script(crate::THEME)
        .on_page_load(|win, payload| {
            if payload.event() == tauri::webview::PageLoadEvent::Finished {
                let app = win.app_handle().clone();
                app.state::<crate::Shared>().flyout.page_ready(&app, &win);
            }
        })
        .build()?;
    #[cfg(windows)]
    let _ = win.with_webview(|page| {
        if let Ok(core) = unsafe { page.controller().CoreWebView2() } {
            crate::no_browser_keys(&core);
        }
    });
    let handle = app.clone();
    win.on_window_event(move |event| {
        if let tauri::WindowEvent::Focused(false) = event {
            // Only a panel on screen closes on blur. A new one gains and loses focus while its page
            // loads (seen in the log), which must not cancel the open waiting for that page.
            if handle.get_webview_window(LABEL).is_some_and(|w| w.is_visible().unwrap_or(false)) {
                let state = handle.state::<crate::Shared>();
                let reduce = state.setting_bool("reduceMotion");
                state.flyout.hide(&handle, reduce);
            }
        }
    });
    Ok(win)
}

/// (x, y, width, height).
type Area = (f64, f64, f64, f64);

/// Where the taskbar is: where the work area stops short of the display (flyout.js `taskbarEdge`).
fn taskbar_edge(bounds: Area, work: Area) -> &'static str {
    let ((bx, by, bw, _), (wx, wy, ww, _)) = (bounds, work);
    if wy > by {
        "top"
    } else if wx > bx {
        "left"
    } else if wx + ww < bx + bw {
        "right"
    } else {
        "bottom"
    }
}

/// flyout.js `placement`: the panel sits next to the taskbar, wherever it is (issue #567: with the
/// taskbar at the top it opened at the bottom of the screen), centred on the tray icon along it.
/// `tray` is the icon's (x, y, width, height); returns the panel's top-left. (upgrade-electron 778b37d)
fn placement(tray: Area, width: f64, height: f64, edge: f64, bounds: Area, work: Area) -> (f64, f64) {
    let (wx, wy, ww, wh) = work;
    let clamp = |v: f64, lo: f64, hi: f64| v.min(hi).max(lo);
    let along_x = clamp(tray.0 + tray.2 / 2.0 - width / 2.0, wx + edge, wx + ww - width - edge);
    let along_y = clamp(tray.1 + tray.3 / 2.0 - height / 2.0, wy + edge, wy + wh - height - edge);
    match taskbar_edge(bounds, work) {
        "top" => (along_x, wy + edge),
        "left" => (wx + edge, along_y),
        "right" => (wx + ww - width - edge, along_y),
        _ => (along_x, wy + wh - height - edge),
    }
}

/// Next to the tray icon, on the taskbar's side of the work area of the screen it is on.
fn place(app: &AppHandle, win: &WebviewWindow, tray: Rect, rows: usize) {
    // The scale of the screen the icon is on: the hidden panel can still be on another one.
    let own = win.scale_factor().unwrap_or(1.0);
    let at: PhysicalPosition<f64> = tray.position.to_physical(own);
    let scale = app.monitor_from_point(at.x, at.y).ok().flatten().map_or(own, |m| m.scale_factor());
    let pos: PhysicalPosition<f64> = tray.position.to_physical(scale);
    let size: PhysicalSize<f64> = tray.size.to_physical(scale);
    let width = WIDTH * scale;
    let edge = EDGE * scale;
    let (bounds, work) = match app.monitor_from_point(pos.x, pos.y).ok().flatten() {
        Some(m) => {
            let area = m.work_area();
            let work = (area.position.x as f64, area.position.y as f64, area.size.width as f64, area.size.height as f64);
            let bounds = (m.position().x as f64, m.position().y as f64, m.size().width as f64, m.size().height as f64);
            (bounds, work)
        }
        None => ((0.0, 0.0, 1920.0 * scale, 1080.0 * scale), (0.0, 0.0, 1920.0 * scale, 1040.0 * scale)),
    };
    // Many devices: no higher than the screen, the rows then scroll.
    let height = ((CHROME + ROW * rows.max(1) as f64) * scale).min(work.3 - 2.0 * edge);
    let (x, y) = placement((pos.x, pos.y, size.width, size.height), width, height, edge, bounds, work);
    // The place first: moving to a screen with another scale makes Windows resize the panel.
    let _ = win.set_position(PhysicalPosition::new(x.round() as i32, y.round() as i32));
    let _ = win.set_size(PhysicalSize::new(width.round() as u32, height.round() as u32));
}

#[cfg(test)]
mod placement_tests {
    use super::*;

    const SCREEN: Area = (0.0, 0.0, 1920.0, 1080.0);

    // test/check-1219: the flyout's placement beside a bottom, top, left or right taskbar (#567)
    #[test]
    fn the_panel_sits_beside_the_taskbar_wherever_it_is() {
        let at = |tray: Area, work: Area| placement(tray, 320.0, 200.0, 12.0, SCREEN, work);
        // bottom (the usual): above the icon
        assert_eq!(at((1800.0, 1050.0, 24.0, 24.0), (0.0, 0.0, 1920.0, 1040.0)), (1588.0, 828.0));
        // top: under the taskbar, not at the bottom of the screen
        assert_eq!(at((1800.0, 8.0, 24.0, 24.0), (0.0, 40.0, 1920.0, 1040.0)), (1588.0, 52.0));
        // left and right: beside it, centred on the icon
        assert_eq!(at((8.0, 900.0, 24.0, 24.0), (48.0, 0.0, 1872.0, 1080.0)), (60.0, 812.0));
        assert_eq!(at((1888.0, 900.0, 24.0, 24.0), (0.0, 0.0, 1872.0, 1080.0)), (1540.0, 812.0));
        // a centred icon stays centred
        assert_eq!(at((948.0, 1050.0, 24.0, 24.0), (0.0, 0.0, 1920.0, 1040.0)).0, 800.0);
        assert_eq!(taskbar_edge(SCREEN, SCREEN), "bottom", "an auto-hidden taskbar");
    }
}
