//! Whether the frosted main window is active, passed on to its page (theme.js).
//!
//! Windows draws the acrylic only while the window is active and paints a solid color in its
//! place otherwise; the page then goes back to its solid colors (html.solid in ui/styles.css).
//! WebView2 doesn't reliably tell the page that the window stopped being active (seen on the real
//! window, 2026-12-06: document.hasFocus() stayed true with another app in front, so the window
//! kept its see-through colors), so the page is told from the window itself: WM_NCACTIVATE, the
//! message Windows switches the backdrop with.

#[cfg(windows)]
mod imp {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{channel, Sender};
    use std::sync::OnceLock;

    use tauri::{AppHandle, Manager, WebviewWindow};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, WM_NCACTIVATE, WM_NCDESTROY};

    use crate::{applog, MAIN};

    /// Whether the main window is active, as Windows last said.
    static ACTIVE: AtomicBool = AtomicBool::new(false);
    /// To the thread that tells the page (see watch).
    static TELL: OnceLock<Sender<bool>> = OnceLock::new();
    /// Our subclass of the main window, next to tao's own.
    const SUBCLASS_ID: usize = 0x4248_4653;

    /// Follows the main window's activation and tells its page whenever it changes. The page is told
    /// from a thread of its own: the window procedure runs inside Windows' own calls (show, focus,
    /// ...), where calling back into Tauri on the main thread could re-enter it.
    pub fn watch(app: &AppHandle, win: &WebviewWindow) {
        TELL.get_or_init(|| {
            let (tx, rx) = channel::<bool>();
            let app = app.clone();
            let spawned = std::thread::Builder::new().name("frost-active".into()).spawn(move || {
                for active in rx {
                    if let Some(w) = app.get_webview_window(MAIN) {
                        let _ = w.eval(format!("window.__batteryHubWindowActive && window.__batteryHubWindowActive({active})"));
                    }
                }
            });
            if let Err(e) = spawned {
                applog::error(&format!("frosted window: {e}"));
            }
            tx
        });
        let hwnd = match win.hwnd() {
            Ok(h) => h.0 as isize,
            Err(e) => {
                applog::error(&format!("frosted window: no window handle: {e}"));
                return;
            }
        };
        // A subclass is set on the window's own thread, the main one.
        let _ = win.run_on_main_thread(move || {
            let hwnd = HWND(hwnd as _);
            // SAFETY: the handle is the main window's, alive until WM_NCDESTROY removes the subclass.
            let ok = unsafe { SetWindowSubclass(hwnd, Some(subclass), SUBCLASS_ID, 0) };
            if !ok.as_bool() {
                applog::error("frosted window: can't follow its activation");
                return;
            }
            // WebView2 focuses the window while it is built, still hidden, which can activate it
            // before this subclass is there to see it (opened from the tray menu or the panel, with
            // the app in front); so start from Windows' own state. Both run on this thread, so no
            // activation can slip in between.
            // SAFETY: plain query, no arguments.
            let active = unsafe { GetForegroundWindow() } == hwnd;
            if ACTIVE.swap(active, Ordering::SeqCst) != active {
                if let Some(tx) = TELL.get() {
                    let _ = tx.send(active);
                }
            }
        });
    }

    /// The page has (re)loaded: tell it what Windows last said, as nothing changed since to tell it.
    pub fn page_loaded() {
        if let Some(tx) = TELL.get() {
            let _ = tx.send(ACTIVE.load(Ordering::SeqCst));
        }
    }

    unsafe extern "system" fn subclass(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, _id: usize, _data: usize) -> LRESULT {
        match msg {
            WM_NCACTIVATE => {
                let active = wparam.0 != 0;
                if ACTIVE.swap(active, Ordering::SeqCst) != active {
                    if let Some(tx) = TELL.get() {
                        let _ = tx.send(active);
                    }
                }
            }
            WM_NCDESTROY => {
                // The window is freed (hidden for a while) or the app quits; a new one starts inactive.
                ACTIVE.store(false, Ordering::SeqCst);
                // SAFETY: removing our own subclass from the window it was set on.
                let _ = unsafe { RemoveWindowSubclass(hwnd, Some(subclass), SUBCLASS_ID) };
            }
            _ => {}
        }
        // SAFETY: passes the message on to tao's procedure, unchanged.
        unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
    }
}
#[cfg(windows)]
pub use imp::{page_loaded, watch};

// The acrylic window is Windows 11 only (main.rs frosted()).
#[cfg(not(windows))]
pub fn watch(_app: &tauri::AppHandle, _win: &tauri::WebviewWindow) {}
#[cfg(not(windows))]
pub fn page_loaded() {}
