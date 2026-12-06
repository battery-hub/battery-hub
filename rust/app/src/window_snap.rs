//! The main window's width settles on whole device cards (the user's choice, 2026-12-06): a side
//! follows the pointer smoothly while it is dragged, and when it is let go the window glides to the
//! nearest width that holds whole cards (and their gaps), so the cards' row never ends in an empty
//! strip; the narrowest holds exactly two cards. The height is free.
//!
//! The cards' size and gap, and the rest of the window's width (the margins, the content area's
//! border and paddings, the scrollbar's space), come from the page (design.js measures them from
//! ui/styles.css), so they are set in one place; until the page says, the app starts from the same
//! numbers here (Grid::DETAILED / Grid::COMPACT).
//!
//! Windows tells the window when a drag of its sides starts and ends (WM_ENTERSIZEMOVE, WM_SIZING
//! with the side being dragged, WM_EXITSIZEMOVE): at the end the subclass below glides the dragged
//! side to the nearest whole-card width while the other side stays, rounding down instead when that
//! would take it past the screen's edge. Maximized, minimized, full screen and Snap layouts keep the
//! size Windows gives them; a change made meanwhile (the density, the scale) waits until the window
//! is back to its own size.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use tauri::{PhysicalSize, WebviewWindow};

/// The narrowest the window may be, whatever the density: the Devices header (its title, Add device,
/// Refresh and the gear) and the title bar fit. Two cards (566) or three compact ones (574).
pub const MIN_WIDTH: f64 = 560.0;
/// The cards in a row when the window opens: Figma's Devices page shows three.
const OPEN_COLUMNS: u32 = 3;

/// The cards' row, in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    /// One card's width.
    pub card: f64,
    /// The space between two cards.
    pub gap: f64,
    /// The window's width that isn't the row: the content area's margins, border and paddings and
    /// the scrollbar's space.
    pub chrome: f64,
}

impl Grid {
    /// ui/styles.css: 240 px cards 16 apart; the content area's 10 px margins, 1 px border, 24 px
    /// left padding, 14 px right padding and 10 px scrollbar space.
    pub const DETAILED: Grid = Grid { card: 240.0, gap: 16.0, chrome: 70.0 };
    /// body.density-compact: 160 px cards 12 apart.
    pub const COMPACT: Grid = Grid { card: 160.0, gap: 12.0, chrome: 70.0 };

    /// The numbers for the density setting ("compact" or "detailed").
    pub fn for_density(density: &str) -> Grid {
        if density == "compact" {
            Grid::COMPACT
        } else {
            Grid::DETAILED
        }
    }

    /// The page's numbers, if they make sense (a card, a gap and margins of a sane size).
    pub fn checked(card: f64, gap: f64, chrome: f64) -> Option<Grid> {
        let sane = |v: f64, lo: f64, hi: f64| v.is_finite() && v >= lo && v <= hi;
        if !(sane(card, 40.0, 1000.0) && sane(gap, 0.0, 200.0) && sane(chrome, 0.0, 600.0)) {
            return None;
        }
        // To a quarter pixel. The margins are measured at the window's scale, where WebView2 draws a
        // 1 px border or the scrollbar a fraction narrower (to whole screen pixels), so they round
        // up: a fraction too wide is never seen, a fraction too narrow wraps a card.
        let q = |v: f64| (v * 4.0).round() / 4.0;
        let up = |v: f64| (v * 4.0 - 1e-6).ceil() / 4.0;
        Some(Grid { card: q(card), gap: q(gap), chrome: up(chrome) })
    }

    /// The window's width (logical) whose row holds exactly `n` cards.
    pub fn width(&self, n: u32) -> f64 {
        self.chrome + f64::from(n) * self.card + f64::from(n.saturating_sub(1)) * self.gap
    }

    /// The fewest cards a row may hold: the first whole-card width that is at least MIN_WIDTH.
    pub fn min_columns(&self) -> u32 {
        (1..=64).find(|&n| self.width(n) >= MIN_WIDTH).unwrap_or(64)
    }

    /// The number of cards whose width is nearest to `width` (logical), at least min_columns.
    pub fn columns_near(&self, width: f64) -> u32 {
        let n = ((width - self.chrome + self.gap) / (self.card + self.gap)).round();
        let n = if n.is_finite() && n >= 1.0 { n.min(10_000.0) as u32 } else { 1 };
        n.max(self.min_columns())
    }

    /// The whole-card width for a window `inside` physical pixels wide at `scale`, in physical
    /// pixels: the nearest one, but not wider than `max` (its monitor's work area) unless even the
    /// narrowest is. Rounded up, so the row is never a fraction short of its last card (which would
    /// push that card down to the next row).
    pub fn snap_px(&self, inside: i32, scale: f64, max: Option<i32>) -> i32 {
        let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
        let px = |w: f64| (w * scale - 1e-6).ceil() as i32;
        let mut n = self.columns_near(f64::from(inside) / scale);
        if let Some(max) = max {
            while n > self.min_columns() && px(self.width(n)) > max {
                n -= 1;
            }
        }
        px(self.width(n))
    }
}

/// The numbers in use, the page's once it has said.
static GRID: Mutex<Grid> = Mutex::new(Grid::DETAILED);
/// A resnap that had to wait: asked for while the window was maximized, minimized or snapped.
static PENDING: AtomicBool = AtomicBool::new(false);
/// A side of the window is being dragged, or the window is gliding to its whole-card width after
/// one was: a resnap asked for meanwhile (the page's numbers changed) is left to the glide's end,
/// which measures once more with the latest numbers.
static DRAGGING: AtomicBool = AtomicBool::new(false);
static GLIDING: AtomicBool = AtomicBool::new(false);

fn grid() -> Grid {
    *GRID.lock().unwrap_or_else(|e| e.into_inner())
}

/// The width (logical) the main window opens at, for the density setting: three cards in a row
/// (the nearest whole-card width to that when compact). Also starts from that density's numbers.
pub fn opening_width(density: &str) -> f64 {
    let g = Grid::for_density(density);
    *GRID.lock().unwrap_or_else(|e| e.into_inner()) = g;
    let three = Grid::DETAILED.width(OPEN_COLUMNS);
    g.width(g.columns_near(three))
}

/// The page's numbers (design.js, at load and when the density changes them). The window's width
/// moves to the nearest whole-card width when they change.
pub fn set_grid(win: &WebviewWindow, card: f64, gap: f64, chrome: f64) {
    let Some(g) = Grid::checked(card, gap, chrome) else {
        return;
    };
    let changed = {
        let mut cur = GRID.lock().unwrap_or_else(|e| e.into_inner());
        let changed = *cur != g;
        *cur = g;
        changed
    };
    if changed {
        resnap(win);
    }
}

/// Whether Windows holds the window at a size of its own: maximized, minimized, full screen or
/// arranged by Snap (half the screen, a Snap layout).
fn held(win: &WebviewWindow) -> bool {
    win.is_maximized().unwrap_or(false) || win.is_minimized().unwrap_or(false) || win.is_fullscreen().unwrap_or(false) || arranged(win)
}

/// Moves the window's width to the nearest whole-card width (no wider than its screen) at once. The
/// height and the left side stay. When Windows holds the window at a size of its own (held), it waits until
/// the window is back to its own size (resized). Not limited by the space left to the screen's edge,
/// unlike a drag (room): this runs when the density or the scale changed, also while the window is
/// being moved across screens, and must not take cards away from it.
pub fn resnap(win: &WebviewWindow) {
    if DRAGGING.load(Ordering::SeqCst) || GLIDING.load(Ordering::SeqCst) {
        return;
    }
    if held(win) {
        PENDING.store(true, Ordering::SeqCst);
        return;
    }
    PENDING.store(false, Ordering::SeqCst);
    let (Ok(size), Ok(scale)) = (win.inner_size(), win.scale_factor()) else {
        return;
    };
    let max = win.current_monitor().ok().flatten().map(|m| i32::try_from(m.work_area().size.width).unwrap_or(i32::MAX));
    let inside = i32::try_from(size.width).unwrap_or(i32::MAX);
    let width = grid().snap_px(inside, scale, max);
    if width != inside && width > 0 {
        let _ = win.set_size(PhysicalSize::new(width as u32, size.height));
    }
}

/// The window's size changed (WindowEvent::Resized): a resnap that waited for it to leave
/// maximized, minimized or Snap is done now (from a thread of its own, after Windows has finished).
pub fn resized(win: &WebviewWindow) {
    if PENDING.load(Ordering::SeqCst) {
        resnap_later(win);
    }
}

/// After the window moved to a monitor of another scale: Windows scales its size, which can land a
/// fraction of a pixel off a whole-card width. Done from a thread of its own, after Windows (and
/// tao) have finished resizing it for the new scale.
pub fn resnap_later(win: &WebviewWindow) {
    let win = win.clone();
    let _ = std::thread::Builder::new().name("window-snap".into()).spawn(move || resnap(&win));
}

#[cfg(windows)]
mod imp {
    use std::sync::atomic::Ordering;
    use std::sync::Mutex;
    use std::time::Instant;

    use tauri::WebviewWindow;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClientRect, GetWindowPlacement, GetWindowRect, IsIconic, IsZoomed, KillTimer, SetTimer, SetWindowPos,
        SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOZORDER, WINDOWPLACEMENT, WMSZ_BOTTOMLEFT, WMSZ_BOTTOMRIGHT, WMSZ_LEFT,
        WMSZ_RIGHT, WMSZ_TOPLEFT, WMSZ_TOPRIGHT, WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE, WM_NCDESTROY, WM_SIZING, WM_TIMER,
    };

    use super::{Side, DRAGGING, GLIDING, PENDING};
    use crate::applog;

    /// Our subclass of the main window, next to tao's own.
    const SUBCLASS_ID: usize = 0x4248_534e;
    /// The glide's timer on the main window.
    const GLIDE_TIMER: usize = 0x4248_5347;
    /// A frame of the glide, in milliseconds (Windows' timers come at its own pace, about 60 a
    /// second; the glide goes by the clock, not by the frames).
    const FRAME_MS: u32 = 10;

    /// The side being dragged (WM_SIZING), until the drag ends.
    static EDGE: Mutex<Side> = Mutex::new(Side::Neither);
    /// The glide under way.
    static GLIDE: Mutex<Option<Glide>> = Mutex::new(None);

    #[derive(Clone, Copy)]
    struct Glide {
        /// The window's rectangle when the side was let go, and where it goes.
        from: RECT,
        to: RECT,
        since: Instant,
        side: Side,
        /// The window's scale then, and its rectangle as the glide last left it: if either has
        /// changed, something else moved or resized the window on the way.
        dpi: u32,
        last: RECT,
    }

    /// Follows the main window's resizing, to glide it to whole cards when a side is let go.
    pub fn install(win: &WebviewWindow) {
        let hwnd = match win.hwnd() {
            Ok(h) => h.0 as isize,
            Err(e) => {
                applog::error(&format!("window snap: no window handle: {e}"));
                return;
            }
        };
        // A subclass is set on the window's own thread, the main one.
        let _ = win.run_on_main_thread(move || {
            // SAFETY: the handle is the main window's, alive until WM_NCDESTROY removes the subclass.
            let ok = unsafe { SetWindowSubclass(HWND(hwnd as _), Some(subclass), SUBCLASS_ID, 0) };
            if !ok.as_bool() {
                applog::error("window snap: can't follow the window's resizing");
            }
        });
    }

    /// Whether Snap arranged the window (half the screen, a Snap layout): its size then isn't its
    /// own, which Windows keeps as its "normal" size to go back to.
    pub fn arranged(win: &WebviewWindow) -> bool {
        win.hwnd().map(|h| arranged_hwnd(HWND(h.0 as _))).unwrap_or(false)
    }

    fn arranged_hwnd(hwnd: HWND) -> bool {
        let mut place = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        let mut now = RECT::default();
        // SAFETY: plain queries of the window, into our own structures (`place` with its size set).
        if unsafe { GetWindowPlacement(hwnd, &mut place) }.is_err() || unsafe { GetWindowRect(hwnd, &mut now) }.is_err() {
            return false;
        }
        let normal = place.rcNormalPosition;
        (normal.right - normal.left) != (now.right - now.left) || (normal.bottom - normal.top) != (now.bottom - now.top)
    }

    /// Maximized, minimized or arranged by Snap: Windows' size, not ours to change.
    fn held(hwnd: HWND) -> bool {
        // SAFETY: plain queries of the window.
        let windows_size = unsafe { IsZoomed(hwnd).as_bool() || IsIconic(hwnd).as_bool() };
        windows_size || arranged_hwnd(hwnd)
    }

    fn side_of(edge: u32) -> Side {
        match edge {
            WMSZ_LEFT | WMSZ_TOPLEFT | WMSZ_BOTTOMLEFT => Side::Left,
            WMSZ_RIGHT | WMSZ_TOPRIGHT | WMSZ_BOTTOMRIGHT => Side::Right,
            // The top or the bottom: only the height changed.
            _ => Side::Neither,
        }
    }

    fn rect_of(hwnd: HWND) -> Option<RECT> {
        let mut r = RECT::default();
        // SAFETY: plain query of the window, into our own rectangle.
        unsafe { GetWindowRect(hwnd, &mut r) }.ok().map(|()| r)
    }

    fn dpi_of(hwnd: HWND) -> u32 {
        // SAFETY: plain query of the window.
        unsafe { GetDpiForWindow(hwnd) }
    }

    /// The window's rectangle now, and where it settles after `side` was dragged: the nearest
    /// whole-card width, the dragged side moving and the other staying (super::settle).
    fn target(hwnd: HWND, side: Side) -> Option<(RECT, RECT)> {
        let mut outer = RECT::default();
        let mut inner = RECT::default();
        // SAFETY: plain queries of the window, into our own rectangles.
        if unsafe { GetWindowRect(hwnd, &mut outer) }.is_err() || unsafe { GetClientRect(hwnd, &mut inner) }.is_err() {
            return None;
        }
        // The window's invisible resize borders (tao keeps them outside its inside area).
        let frame = ((outer.right - outer.left) - (inner.right - inner.left)).max(0);
        let dpi = dpi_of(hwnd);
        let scale = if dpi == 0 { 1.0 } else { f64::from(dpi) / 96.0 };
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        // SAFETY: plain queries; `info` is ours, with its size set.
        let on_monitor = unsafe { GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info) }.as_bool();
        let monitor = on_monitor.then_some(((info.rcWork.left, info.rcWork.right), (info.rcMonitor.left, info.rcMonitor.right)));
        let (left, right) = super::settle(outer.left, outer.right, frame, scale, monitor, side, &super::grid());
        Some((outer, RECT { left, right, ..outer }))
    }

    fn place(hwnd: HWND, r: &RECT) {
        // SAFETY: moves our own window, on its thread; no change to its order or focus.
        let _ = unsafe {
            SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER)
        };
    }

    fn stop_glide(hwnd: HWND) {
        *GLIDE.lock().unwrap_or_else(|e| e.into_inner()) = None;
        // SAFETY: our own timer on our own window (no harm if it isn't running).
        let _ = unsafe { KillTimer(Some(hwnd), GLIDE_TIMER) };
        GLIDING.store(false, Ordering::SeqCst);
    }

    /// A side was let go: glides the window to its whole-card width.
    fn settle_after_drag(hwnd: HWND, side: Side) {
        if held(hwnd) {
            // A change the page asked for during the drag waits until the window is its own size.
            PENDING.store(true, Ordering::SeqCst);
            return;
        }
        let Some((from, to)) = target(hwnd, side) else {
            return;
        };
        if from == to {
            return;
        }
        GLIDING.store(true, Ordering::SeqCst);
        let glide = Glide { from, to, since: Instant::now(), side, dpi: dpi_of(hwnd), last: from };
        *GLIDE.lock().unwrap_or_else(|e| e.into_inner()) = Some(glide);
        // SAFETY: a timer on our own window; its WM_TIMER comes to the subclass below.
        if unsafe { SetTimer(Some(hwnd), GLIDE_TIMER, FRAME_MS, None) } == 0 {
            // No timer: straight there.
            stop_glide(hwnd);
            place(hwnd, &to);
        }
    }

    /// The glide is over (or gives way): the window settles from where it is now, at once. The
    /// page's numbers may have changed on the way (a resnap waited for the glide), or something
    /// else moved the window (onto a screen of another scale, a shortcut): measured once more.
    fn finish(hwnd: HWND, side: Side) {
        stop_glide(hwnd);
        if held(hwnd) {
            // Maximized or minimized on the way: Windows' size; its own later.
            PENDING.store(true, Ordering::SeqCst);
            return;
        }
        if let Some((now, to)) = target(hwnd, side) {
            if now != to {
                place(hwnd, &to);
            }
        }
    }

    /// A frame of the glide (WM_TIMER). It only ever moves the window on from where it left it:
    /// when anything else has moved or resized it meanwhile, or the frame took it onto a screen
    /// of another scale (where tao resizes it for that scale), the glide gives way (finish).
    fn glide_frame(hwnd: HWND) {
        // (The lock is let go before stop_glide takes it again.)
        let glide = *GLIDE.lock().unwrap_or_else(|e| e.into_inner());
        let Some(g) = glide else {
            stop_glide(hwnd);
            return;
        };
        let Some(now) = rect_of(hwnd) else {
            stop_glide(hwnd);
            return;
        };
        if held(hwnd) || now != g.last || dpi_of(hwnd) != g.dpi {
            finish(hwnd, g.side);
            return;
        }
        let t = g.since.elapsed().as_secs_f64() / super::GLIDE_SECONDS;
        let (left, right) = (super::eased(g.from.left, g.to.left, t), super::eased(g.from.right, g.to.right, t));
        place(hwnd, &RECT { left, right, ..now });
        if t >= 1.0 || dpi_of(hwnd) != g.dpi {
            finish(hwnd, g.side);
            return;
        }
        if let (Some(last), Some(cur)) = (rect_of(hwnd), GLIDE.lock().unwrap_or_else(|e| e.into_inner()).as_mut()) {
            cur.last = last;
        }
    }

    unsafe extern "system" fn subclass(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, _id: usize, _data: usize) -> LRESULT {
        match msg {
            WM_ENTERSIZEMOVE => {
                // A new drag (or a move) takes over from a glide still under way; the window still
                // settles when it ends, even if only moved.
                let gliding = GLIDE.lock().unwrap_or_else(|e| e.into_inner()).map(|g| g.side);
                stop_glide(hwnd);
                *EDGE.lock().unwrap_or_else(|e| e.into_inner()) = gliding.unwrap_or(Side::Neither);
                DRAGGING.store(gliding.is_some(), Ordering::SeqCst);
            }
            WM_SIZING => {
                // The drag follows the pointer; only the side is noted, for the end. The top or
                // the bottom keeps a side already noted (from a glide this drag interrupted), so
                // that side still finishes and the other stays.
                let side = side_of(wparam.0 as u32);
                if side != Side::Neither {
                    *EDGE.lock().unwrap_or_else(|e| e.into_inner()) = side;
                }
                DRAGGING.store(true, Ordering::SeqCst);
            }
            WM_EXITSIZEMOVE => {
                if DRAGGING.load(Ordering::SeqCst) {
                    let side = std::mem::replace(&mut *EDGE.lock().unwrap_or_else(|e| e.into_inner()), Side::Neither);
                    settle_after_drag(hwnd, side);
                    DRAGGING.store(false, Ordering::SeqCst);
                }
            }
            WM_TIMER if wparam.0 == GLIDE_TIMER => {
                glide_frame(hwnd);
                return LRESULT(0);
            }
            WM_NCDESTROY => {
                stop_glide(hwnd);
                DRAGGING.store(false, Ordering::SeqCst);
                // The window is freed (hidden for a while) or the app quits; a new one installs again.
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
pub use imp::{arranged, install};

/// Elsewhere the window resizes freely; only its width at a density change settles (resnap).
#[cfg(not(windows))]
pub fn install(_win: &WebviewWindow) {}
#[cfg(not(windows))]
fn arranged(_win: &WebviewWindow) -> bool {
    false
}

/// The side of the window that was dragged.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(not(windows), allow(dead_code))]
enum Side {
    Left,
    Right,
    /// The top or the bottom (only the height changed).
    Neither,
}

/// How long the window takes to glide to its whole-card width once a side is let go.
#[cfg_attr(not(windows), allow(dead_code))]
const GLIDE_SECONDS: f64 = 0.18;

/// Where the window's left and right sides (its rectangle, with its invisible resize borders,
/// `frame` in all) settle once `side` was let go: the nearest whole-card width (Grid::snap_px),
/// the dragged side moving and the other staying; the left side stays when only the height was
/// dragged. Near the screen's edge on the dragged side it rounds down rather than past the edge
/// (room); otherwise no wider than the work area. `monitor` is its screen's work area and the
/// whole screen, left and right.
#[cfg_attr(not(windows), allow(dead_code))]
fn settle(left: i32, right: i32, frame: i32, scale: f64, monitor: Option<((i32, i32), (i32, i32))>, side: Side, g: &Grid) -> (i32, i32) {
    let inside = right - left - frame;
    let max = monitor.and_then(|(work, screen)| match side {
        Side::Left => room(left, right, frame, work, screen, true),
        Side::Right => room(left, right, frame, work, screen, false),
        Side::Neither => Some(work.1 - work.0),
    });
    let width = g.snap_px(inside, scale, max) + frame;
    if side == Side::Left {
        (right - width, right)
    } else {
        (left, left + width)
    }
}

/// A side's place `t` of the way through the glide (0 to 1): fast at first, easing in to its
/// place (a cubic ease-out), never past it.
#[cfg_attr(not(windows), allow(dead_code))]
fn eased(from: i32, to: i32, t: f64) -> i32 {
    let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 1.0 };
    let e = 1.0 - (1.0 - t).powi(3);
    from + (f64::from(to - from) * e).round() as i32
}

/// The widest (physical, inside) the window may settle at after one side was dragged: up to the
/// work area's edge on the dragged side (the screen's edge, or a taskbar along it) while that side
/// is still on this screen, so near the edge the width rounds down rather than past it (where the
/// pointer stopped); no limit once the side has been dragged onto another screen. `left` / `right`
/// are the window's rectangle with its invisible resize borders (`frame` in all, half on each
/// side); `work` is its screen's work area and `screen` the whole screen, left and right.
fn room(left: i32, right: i32, frame: i32, work: (i32, i32), screen: (i32, i32), from_left: bool) -> Option<i32> {
    let half = frame / 2;
    let widest = work.1 - work.0;
    if from_left {
        let side = left + half;
        (side >= screen.0).then(|| ((right - half) - work.0).min(widest))
    } else {
        let side = right - half;
        (side <= screen.1).then(|| (work.1 - (left + half)).min(widest))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widths_hold_whole_cards() {
        let g = Grid::DETAILED;
        assert_eq!(g.width(2), 566.0);
        assert_eq!(g.width(3), 822.0);
        assert_eq!(g.width(4), 1078.0);
        let c = Grid::COMPACT;
        assert_eq!(c.width(3), 574.0);
        assert_eq!(c.width(4), 746.0);
    }

    #[test]
    fn narrowest_is_two_cards_or_three_compact() {
        assert_eq!(Grid::DETAILED.min_columns(), 2);
        assert_eq!(Grid::COMPACT.min_columns(), 3);
        assert!(Grid::DETAILED.width(2) >= MIN_WIDTH && Grid::COMPACT.width(3) >= MIN_WIDTH);
    }

    #[test]
    fn snaps_to_the_nearest_card_at_every_scale() {
        let g = Grid::DETAILED;
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0, 106.0 / 96.0] {
            let px = |w: f64| (w * scale).round() as i32;
            // The 720 px window of the user's recording: three cards are nearer than two.
            assert_eq!(g.snap_px(px(720.0), scale, None), (822.0 * scale - 1e-6).ceil() as i32);
            // Dragged in past the narrowest: two cards, never fewer.
            assert_eq!(g.snap_px(px(300.0), scale, None), (566.0 * scale - 1e-6).ceil() as i32);
            assert_eq!(g.snap_px(px(690.0), scale, None), (566.0 * scale - 1e-6).ceil() as i32);
            assert_eq!(g.snap_px(px(700.0), scale, None), (822.0 * scale - 1e-6).ceil() as i32);
            // A snapped width stays put, and its row is never short of its last card.
            for n in 2..=8 {
                let w = g.snap_px(px(g.width(n)), scale, None);
                assert_eq!(g.snap_px(w, scale, None), w, "scale {scale}, {n} cards");
                assert!(f64::from(w) / scale >= g.width(n) - 1e-9, "scale {scale}, {n} cards");
                assert_eq!(g.columns_near(f64::from(w) / scale), n);
            }
        }
    }

    #[test]
    fn stays_inside_the_monitor() {
        let g = Grid::DETAILED;
        // 1200 px of work area: four cards (1078) fit, five (1334) don't, even when nearer.
        assert_eq!(g.snap_px(1300, 1.0, Some(1200)), 1078);
        // Never under the narrowest, even on a tiny screen.
        assert_eq!(g.snap_px(500, 1.0, Some(400)), 566);
    }

    #[test]
    fn rounds_down_at_the_screen_edge() {
        let g = Grid::DETAILED;
        // A 1920 px screen, the window's left side at 900 (16 px of invisible borders, 8 a side):
        // dragged to the edge (pointer stopped at 1919), 1019 px inside is nearer four cards
        // (1078), which would end past the edge; three (822) fit.
        let (left, frame) = (900 - 8, 16);
        let right = 1919 + 8;
        let max = room(left, right, frame, (0, 1920), (0, 1920), false);
        assert_eq!(max, Some(1020));
        assert_eq!(g.snap_px(right - left - frame, 1.0, max), 822);
        // The same from the left side: the right side at 1000, dragged to the screen's left edge.
        let max = room(-8, 1000 + 8, frame, (0, 1920), (0, 1920), true);
        assert_eq!(max, Some(1000));
        assert_eq!(g.snap_px(1000, 1.0, max), 822);
        // With room for the nearest, it stays the nearest.
        assert_eq!(g.snap_px(1100, 1.0, Some(1100)), 1078);
        // Dragged on past the edge onto another screen: no limit, the nearest.
        assert_eq!(room(892, 2400, frame, (0, 1920), (0, 1920), false), None);
        assert_eq!(g.snap_px(1300, 1.0, None), 1334);
        // A screen at negative coordinates (left of the main one).
        assert_eq!(room(-1080 + 100, -1080 + 700, frame, (-1080, 0), (-1080, 0), false), Some(1080 - 108));
        // A taskbar along the right side (work area to 1872 of 1920): dragged over it (pointer at
        // 1880, still this screen), the window stops at the taskbar, three cards.
        let max = room(892, 1880 + 8, frame, (0, 1872), (0, 1920), false);
        assert_eq!(max, Some(972));
        assert_eq!(g.snap_px(1880 - 900, 1.0, max), 822);
        // And along the left side (work area from 48): the left side dragged over it.
        assert_eq!(room(20 - 8, 1000 + 8, frame, (48, 1920), (0, 1920), true), Some(952));
    }

    #[test]
    fn settles_on_the_dragged_side() {
        let g = Grid::DETAILED;
        let frame = 16;
        let screen = Some(((0, 1920), (0, 1920)));
        // The user's recording: 720 inside, let go; three cards are nearer than two.
        let (l, r) = (200 - 8, 200 + 720 + 8);
        assert_eq!(settle(l, r, frame, 1.0, screen, Side::Right, &g), (l, l + 822 + frame));
        // The left side dragged: the right side stays.
        assert_eq!(settle(l, r, frame, 1.0, screen, Side::Left, &g), (r - 822 - frame, r));
        // Only the height dragged: the left side stays.
        assert_eq!(settle(l, r, frame, 1.0, screen, Side::Neither, &g), (l, l + 822 + frame));
        // Already whole: stays put.
        let r = l + 566 + frame;
        assert_eq!(settle(l, r, frame, 1.0, screen, Side::Right, &g), (l, r));
        // Let go at the screen's right edge, nearer four cards: three, inside the screen.
        let (l, r) = (900 - 8, 1919 + 8);
        assert_eq!(settle(l, r, frame, 1.0, screen, Side::Right, &g), (l, l + 822 + frame));
        // At 125%: physical pixels, rounded up.
        let (l, r) = (0, 900 + 20);
        let w = (822.0f64 * 1.25 - 1e-6).ceil() as i32;
        assert_eq!(settle(l, r, 20, 1.25, None, Side::Right, &g), (0, w + 20));
    }

    #[test]
    fn glides_without_overshooting() {
        assert_eq!(eased(100, 300, 0.0), 100);
        assert_eq!(eased(100, 300, 1.0), 300);
        assert_eq!(eased(100, 300, 2.0), 300);
        assert_eq!(eased(300, 100, 1.0), 100);
        assert_eq!(eased(100, 300, f64::NAN), 300);
        let mut last = 100;
        for i in 0..=20 {
            let x = eased(100, 300, f64::from(i) / 20.0);
            assert!(x >= last && x <= 300);
            last = x;
        }
        // Fast at first: past half way in the first third.
        assert!(eased(0, 1000, 1.0 / 3.0) > 500);
    }

    #[test]
    fn opens_with_three_cards() {
        assert_eq!(opening_width("detailed"), 822.0);
        // Compact: the nearest whole compact row to that (four cards, 746).
        assert_eq!(opening_width("compact"), 746.0);
        opening_width("detailed");
    }

    #[test]
    fn page_numbers_are_checked() {
        assert_eq!(Grid::checked(240.0, 16.0, 69.99), Some(Grid::DETAILED));
        // A fraction narrower margin (a 0.8 px border at 125%) rounds up, never down.
        assert_eq!(Grid::checked(240.0, 16.0, 69.6).map(|g| g.chrome), Some(69.75));
        assert_eq!(Grid::checked(f64::NAN, 16.0, 70.0), None);
        assert_eq!(Grid::checked(0.0, 16.0, 70.0), None);
        assert_eq!(Grid::checked(240.0, -1.0, 70.0), None);
    }
}
