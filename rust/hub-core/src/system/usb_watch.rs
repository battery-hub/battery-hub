//! Windows' notice that a HID device came or went, so a device switching to its charging cable
//! (which shows up as a device of its own) is seen in a second or two instead of at the next USB
//! scan. Port of src/main/usb-watch.js and batteries/UsbWatch.cs: Windows calls back on its own
//! (CM_Register_Notification on the HID interface class); nothing is polled.
//!
//! The Electron app ran UsbWatch.cs as a program and read its "arrival <path>" / "removal <path>"
//! lines; here the notification is registered in-process and calls [`UsbWatch::start`]'s callback
//! once things settle, on a thread of the watch's own.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

/// One device brings several collections, one after another: the callback runs once no change
/// came for this long.
pub const SETTLE_MS: u64 = 1500;
/// A watch that couldn't start is tried again after this long (usb-watch.js restarted the
/// program when it stopped, which it only did if something went wrong)...
pub const RESTART_MS: u64 = 10_000;
/// ...at most this many times.
pub const MAX_RESTARTS: u32 = 5;

/// HID interfaces that came or went since the app started, and the notifications registered now.
static CHANGES: AtomicU64 = AtomicU64::new(0);
static WATCHES: AtomicUsize = AtomicUsize::new(0);

/// A number that is different once a HID device came or went (at once, not settled), so a list of
/// devices is only asked for again when it can have changed. `None` while Windows isn't reporting
/// changes to any [`UsbWatch`].
pub fn changes() -> Option<u64> {
    (WATCHES.load(Ordering::SeqCst) > 0).then(|| CHANGES.load(Ordering::SeqCst))
}

/// HID arrival and removal notifications, debounced (usb-watch.js `start`/`stop`). Stops when
/// dropped.
pub struct UsbWatch {
    shared: Arc<Shared>,
}

struct Shared {
    state: Mutex<State>,
    cv: Condvar,
    settle: Duration,
    restart: Duration,
    hooks: Arc<dyn Hooks>,
}

struct State {
    /// usb-watch.js `wanted`: until stop().
    wanted: bool,
    /// When the pending callback runs (usb-watch.js `settleTimer`).
    due: Option<Instant>,
    /// The live notification (usb-watch.js `child`).
    registration: Option<Registration>,
    /// When to try registering again.
    retry_at: Option<Instant>,
    restarts: u32,
}

/// A live notification: Windows' handle, and the reference to [`Shared`] Windows holds as the
/// callback's context, given back once unregistered.
struct Registration {
    handle: usize,
    context: usize,
}

/// Registering with Windows; tests use a fake.
trait Hooks: Send + Sync + 'static {
    /// `process.platform === 'win32'`.
    fn supported(&self) -> bool;
    fn register(&self, shared: &Arc<Shared>) -> Option<Registration>;
    fn unregister(&self, registration: Registration);
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl UsbWatch {
    /// Watch for HID devices coming and going; `on_change` runs (on the watch's thread) once no
    /// change came for [`SETTLE_MS`]. If Windows refuses the notification, it is tried again every
    /// [`RESTART_MS`], at most [`MAX_RESTARTS`] times. Not on Windows, nothing runs (the regular
    /// scans still see the change, only later).
    pub fn start(on_change: impl FnMut() + Send + 'static) -> UsbWatch {
        UsbWatch::start_with(
            Arc::new(Cm),
            on_change,
            Duration::from_millis(SETTLE_MS),
            Duration::from_millis(RESTART_MS),
        )
    }

    fn start_with(
        hooks: Arc<dyn Hooks>,
        on_change: impl FnMut() + Send + 'static,
        settle: Duration,
        restart: Duration,
    ) -> UsbWatch {
        let supported = hooks.supported();
        let state = State { wanted: true, due: None, registration: None, retry_at: None, restarts: 0 };
        let shared = Arc::new(Shared { state: Mutex::new(state), cv: Condvar::new(), settle, restart, hooks });
        let watch = UsbWatch { shared };
        if !supported {
            return watch;
        }
        Shared::connect(&watch.shared);
        let looper = watch.shared.clone();
        if thread::Builder::new().name("usb-watch".into()).spawn(move || looper.run(on_change)).is_err() {
            watch.stop(); // nothing would pass the changes on
        }
        watch
    }

    /// Whether Windows is reporting changes now.
    pub fn is_active(&self) -> bool {
        lock(&self.shared.state).registration.is_some()
    }

    /// Stop watching (usb-watch.js `stop`): a callback still waiting to run is dropped.
    pub fn stop(&self) {
        let registration = {
            let mut st = lock(&self.shared.state);
            st.wanted = false;
            st.due = None;
            st.retry_at = None;
            self.shared.cv.notify_all();
            st.registration.take()
        };
        // Not under the lock: unregistering waits for callbacks still running, which take it.
        if let Some(registration) = registration {
            self.shared.hooks.unregister(registration);
        }
    }
}

impl Drop for UsbWatch {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Shared {
    /// Register with Windows (usb-watch.js spawning the program). When that fails it is tried
    /// again later, a few times (usb-watch.js `ended`).
    fn connect(shared: &Arc<Shared>) {
        let registration = shared.hooks.register(shared);
        let mut st = lock(&shared.state);
        match registration {
            Some(registration) if st.wanted => st.registration = Some(registration),
            Some(registration) => {
                drop(st); // stopped meanwhile
                shared.hooks.unregister(registration);
            }
            None if st.wanted => {
                // `wanted && restarts++ < MAX_RESTARTS`
                if st.restarts < MAX_RESTARTS {
                    st.retry_at = Some(Instant::now() + shared.restart);
                    shared.cv.notify_all();
                }
                st.restarts += 1;
            }
            None => {}
        }
    }

    /// A HID interface came or went (an "arrival"/"removal" line): the callback runs once nothing
    /// else came for the settle time (clearTimeout, then setTimeout).
    fn event(&self) {
        let mut st = lock(&self.state);
        if st.wanted {
            st.due = Some(Instant::now() + self.settle);
            self.cv.notify_all();
        }
    }

    /// The watch's thread: runs the settled callbacks and the retries, until stopped.
    fn run(self: Arc<Self>, mut on_change: impl FnMut()) {
        let mut st = lock(&self.state);
        loop {
            if !st.wanted {
                return;
            }
            let now = Instant::now();
            if st.retry_at.is_some_and(|at| at <= now) {
                st.retry_at = None;
                if st.registration.is_none() {
                    drop(st);
                    Shared::connect(&self);
                    st = lock(&self.state);
                }
                continue;
            }
            if st.due.is_some_and(|due| due <= now) {
                st.due = None;
                drop(st);
                on_change();
                st = lock(&self.state);
                continue;
            }
            st = match [st.due, st.retry_at].into_iter().flatten().min() {
                Some(at) => self.cv.wait_timeout(st, at - now).unwrap_or_else(PoisonError::into_inner).0,
                None => self.cv.wait(st).unwrap_or_else(PoisonError::into_inner),
            };
        }
    }
}

/// The real notification: CM_Register_Notification for GUID_DEVINTERFACE_HID.
struct Cm;

impl Hooks for Cm {
    fn supported(&self) -> bool {
        cfg!(windows)
    }

    #[cfg(windows)]
    fn register(&self, shared: &Arc<Shared>) -> Option<Registration> {
        cm::register(shared)
    }

    #[cfg(not(windows))]
    fn register(&self, _shared: &Arc<Shared>) -> Option<Registration> {
        None
    }

    #[cfg(windows)]
    fn unregister(&self, registration: Registration) {
        cm::unregister(registration)
    }

    #[cfg(not(windows))]
    fn unregister(&self, _registration: Registration) {}
}

#[cfg(windows)]
mod cm {
    use std::ffi::c_void;
    use std::sync::Arc;

    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        CM_Register_Notification, CM_Unregister_Notification, CM_NOTIFY_ACTION, CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL,
        CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL, CM_NOTIFY_EVENT_DATA, CM_NOTIFY_FILTER, CM_NOTIFY_FILTER_0_0,
        CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE, CR_SUCCESS, HCMNOTIFICATION,
    };
    use windows::Win32::Devices::HumanInterfaceDevice::GUID_DEVINTERFACE_HID;

    use super::{Ordering, Registration, Shared, CHANGES, WATCHES};

    // Zeroed first, then set: a union literal would leave the rest of the 400-byte union unset.
    #[allow(clippy::field_reassign_with_default)]
    pub(super) fn register(shared: &Arc<Shared>) -> Option<Registration> {
        // Four DWORDs, then a union whose largest member is WCHAR[200]: 416 bytes, zeroed.
        let mut filter = CM_NOTIFY_FILTER::default();
        filter.cbSize = size_of::<CM_NOTIFY_FILTER>() as u32;
        filter.FilterType = CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE;
        filter.u.DeviceInterface = CM_NOTIFY_FILTER_0_0 { ClassGuid: GUID_DEVINTERFACE_HID };
        let context = Arc::into_raw(shared.clone());
        let mut handle = HCMNOTIFICATION(std::ptr::null_mut());
        // SAFETY: `filter` and `handle` are valid for the call; `context` stays alive until
        // `unregister` gives it back.
        let result =
            unsafe { CM_Register_Notification(&filter, Some(context.cast()), Some(callback), &mut handle) };
        if result != CR_SUCCESS {
            // SAFETY: Windows didn't keep the context.
            unsafe { drop(Arc::from_raw(context)) };
            return None;
        }
        CHANGES.fetch_add(1, Ordering::SeqCst); // what came or went before this wasn't seen
        WATCHES.fetch_add(1, Ordering::SeqCst);
        Some(Registration { handle: handle.0 as usize, context: context as usize })
    }

    pub(super) fn unregister(registration: Registration) {
        WATCHES.fetch_sub(1, Ordering::SeqCst);
        // SAFETY: both came from `register`. CM_Unregister_Notification waits for callbacks still
        // running (it must not be called from one), so the context can be released after it.
        unsafe {
            let _ = CM_Unregister_Notification(HCMNOTIFICATION(registration.handle as *mut c_void));
            drop(Arc::from_raw(registration.context as *const Shared));
        }
    }

    /// Windows calls this on a thread of its own for each HID interface that comes or goes.
    unsafe extern "system" fn callback(
        _notify: HCMNOTIFICATION,
        context: *const c_void,
        action: CM_NOTIFY_ACTION,
        _event: *const CM_NOTIFY_EVENT_DATA,
        _event_size: u32,
    ) -> u32 {
        if action == CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL || action == CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL {
            CHANGES.fetch_add(1, Ordering::SeqCst);
            // SAFETY: the context is the `Shared` registered with this callback, alive until
            // unregistered.
            if let Some(shared) = unsafe { context.cast::<Shared>().as_ref() } {
                shared.event();
            }
        }
        0 // ERROR_SUCCESS
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;

    /// Registration that fails a given number of times, then works.
    #[derive(Default)]
    struct Fake {
        failures: AtomicU32,
        attempts: AtomicU32,
        unregistered: AtomicU32,
    }

    impl Hooks for Fake {
        fn supported(&self) -> bool {
            true
        }
        fn register(&self, _shared: &Arc<Shared>) -> Option<Registration> {
            self.attempts.fetch_add(1, Ordering::SeqCst);
            let mut failing = false;
            let mut left = self.failures.load(Ordering::SeqCst);
            while let Some(fewer) = left.checked_sub(1) {
                match self.failures.compare_exchange(left, fewer, Ordering::SeqCst, Ordering::SeqCst) {
                    Ok(_) => {
                        failing = true;
                        break;
                    }
                    Err(now) => left = now,
                }
            }
            (!failing).then_some(Registration { handle: 1, context: 0 })
        }
        fn unregister(&self, _registration: Registration) {
            self.unregistered.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn fake(failures: u32) -> Arc<Fake> {
        let fake = Fake::default();
        fake.failures.store(failures, Ordering::SeqCst);
        Arc::new(fake)
    }

    fn counter() -> (Arc<AtomicU32>, impl FnMut() + Send + 'static) {
        let calls = Arc::new(AtomicU32::new(0));
        let c = calls.clone();
        (calls, move || {
            c.fetch_add(1, Ordering::SeqCst);
        })
    }

    fn wait_until(what: impl Fn() -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if what() {
                return true;
            }
            thread::sleep(Duration::from_millis(5));
        }
        false
    }

    #[test]
    fn changes_are_reported_once_they_settle() {
        let settle = Duration::from_millis(200);
        let (calls, on_change) = counter();
        let watch = UsbWatch::start_with(fake(0), on_change, settle, Duration::from_secs(10));
        assert!(watch.is_active());
        // one device brings several collections, one after another
        for _ in 0..2 {
            watch.shared.event();
            thread::sleep(Duration::from_millis(50));
        }
        let last = Instant::now();
        watch.shared.event();
        thread::sleep(Duration::from_millis(50));
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert!(wait_until(|| calls.load(Ordering::SeqCst) == 1));
        assert!(last.elapsed() >= settle);
        thread::sleep(settle + Duration::from_millis(100));
        assert_eq!(calls.load(Ordering::SeqCst), 1); // once for the burst
        watch.shared.event();
        assert!(wait_until(|| calls.load(Ordering::SeqCst) == 2));
    }

    #[test]
    fn nothing_is_reported_after_stop() {
        let hooks = fake(0);
        let (calls, on_change) = counter();
        let watch = UsbWatch::start_with(hooks.clone(), on_change, Duration::from_millis(100), Duration::from_secs(10));
        watch.shared.event();
        watch.stop();
        assert!(!watch.is_active());
        assert_eq!(hooks.unregistered.load(Ordering::SeqCst), 1);
        watch.shared.event(); // a late one from Windows
        thread::sleep(Duration::from_millis(300));
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        drop(watch); // stopping twice unregisters once
        assert_eq!(hooks.unregistered.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_watch_that_cannot_start_is_tried_again_five_times() {
        let hooks = fake(u32::MAX);
        let (_, on_change) = counter();
        let watch = UsbWatch::start_with(hooks.clone(), on_change, Duration::from_millis(100), Duration::from_millis(20));
        assert!(wait_until(|| hooks.attempts.load(Ordering::SeqCst) == 1 + MAX_RESTARTS));
        thread::sleep(Duration::from_millis(200));
        assert_eq!(hooks.attempts.load(Ordering::SeqCst), 1 + MAX_RESTARTS);
        assert!(!watch.is_active());
    }

    #[test]
    fn a_retry_that_works_starts_the_watch() {
        let hooks = fake(2);
        let (calls, on_change) = counter();
        let watch = UsbWatch::start_with(hooks.clone(), on_change, Duration::from_millis(50), Duration::from_millis(20));
        assert!(!watch.is_active());
        assert!(wait_until(|| watch.is_active()));
        assert_eq!(hooks.attempts.load(Ordering::SeqCst), 3);
        watch.shared.event();
        assert!(wait_until(|| calls.load(Ordering::SeqCst) == 1));
    }

    #[test]
    fn nothing_runs_where_it_is_not_supported() {
        struct Elsewhere;
        impl Hooks for Elsewhere {
            fn supported(&self) -> bool {
                false
            }
            fn register(&self, _shared: &Arc<Shared>) -> Option<Registration> {
                panic!("not registered")
            }
            fn unregister(&self, _registration: Registration) {}
        }
        let (_, on_change) = counter();
        let watch = UsbWatch::start_with(Arc::new(Elsewhere), on_change, Duration::from_millis(50), Duration::from_millis(20));
        assert!(!watch.is_active());
    }

    #[cfg(windows)]
    #[test]
    fn the_filter_is_the_size_windows_expects() {
        use windows::Win32::Devices::DeviceAndDriverInstallation::CM_NOTIFY_FILTER;
        assert_eq!(size_of::<CM_NOTIFY_FILTER>(), 416);
    }

    /// Registers with Windows for real (nothing is sent to any device), then stops.
    #[cfg(windows)]
    #[test]
    fn windows_accepts_the_hid_notification() {
        let watch = UsbWatch::start(|| {});
        assert!(watch.is_active());
        watch.stop();
        assert!(!watch.is_active());
    }
}
