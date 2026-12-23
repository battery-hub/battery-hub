//! Misiom headsets on their 2.4G dongles: Alpha Pro 39a5:3ff1 (issue #421) and Scorpio 3206:7015
//! (issue #451), as Misiom's O HUB 1.1.1 reads them (usbDevice.js, windowsUsbControl.js; read
//! 2026-12-10). Port of the Misiom part of batteries/SystemBatteries.cs (upgrade-electron dddee42
//! and eef765b), which the Windows scan ([`read_windows`](super::read_windows)) runs after the
//! Bluetooth devices and the Xbox controllers.
//!
//! Not over HID but through the "xmosctl" audio interface of Misiom's own driver
//! (shengmang-misiom.inf): DeviceIoControl 0x2214D3 with a 128-byte request, 23, 67, 23, 0x87 as
//! 32-bit words and 1 at offset 24. The answer is 87 <level>; 00 00 = off, 87 00 = not ready yet.
//! O HUB asks every 5 minutes; this asks at most once a minute. No charging state. Without
//! Misiom's driver the interface isn't there and nothing is listed. Not confirmed on hardware.
//!
//! Cards read this way have the id "audio:<vid>:<pid>" and the kind "misiom".

#![cfg_attr(not(windows), allow(dead_code))]

use std::cell::RefCell;
use std::time::{Duration, Instant};

use super::Found;

/// One row of SystemBatteries.cs `MISIOM`: a dongle's USB id (lower-case hex) and the headset's
/// name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Model {
    pub vid: &'static str,
    pub pid: &'static str,
    pub name: &'static str,
}

/// SystemBatteries.cs `MISIOM`, in its order (the order the entries are listed in).
pub(super) const MODELS: [Model; 5] = [
    Model { vid: "39a5", pid: "3ff1", name: "Misiom Alpha Pro" }, // issue #421
    Model { vid: "3206", pid: "7015", name: "Misiom Scorpio" },   // issue #451
    // the same request in Octans (misiom.c) (upgrade-electron 584ef59)
    Model { vid: "39a5", pid: "3d22", name: "Misiom Aries Ultra" },
    Model { vid: "39a5", pid: "3111", name: "Misiom Aries Ultra Base" },
    Model { vid: "3a95", pid: "3ee3", name: "Misiom Scorpio Base" },
];

impl Model {
    /// The card id: `"audio:" + vid + ":" + pid`.
    pub(super) fn id(&self) -> String {
        format!("audio:{}:{}", self.vid, self.pid)
    }
}

/// SystemBatteries.cs `MISIOM_IOCTL`.
pub(super) const IOCTL: u32 = 0x0022_14D3;
/// The request and reply are 128 bytes each.
const SIZE: usize = 128;
/// AskMisiom tries this many times...
const ATTEMPTS: usize = 3;
/// ...sleeping this long after each try that gave no answer (the last one too).
const RETRY_AFTER: Duration = Duration::from_millis(500);
/// A model is asked at most this often (`TimeSpan.FromSeconds(60)`).
pub(super) const ASK_EVERY: Duration = Duration::from_secs(60);

/// What one ask gave: SystemBatteries.cs `MisiomLevel` and `AskMisiom`'s int.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Answer {
    /// 87 <level>, 1-100.
    Level(u8),
    /// 00 00: the headset is off (0).
    Off,
    /// No answer (-1): anything else (87 00 is "not ready yet"), every try failed, or the
    /// interface didn't open.
    Nothing,
}

/// AskMisiom's request (`PutWord`, which is `BitConverter.GetBytes`: little-endian): 128 bytes,
/// the 32-bit words 23, 67, 23 and 0x87 at offsets 0, 4, 8 and 12, and 1 at offset 24.
pub(super) fn request() -> [u8; SIZE] {
    let mut request = [0u8; SIZE];
    for (offset, word) in [(0, 23u32), (4, 67), (8, 23), (12, 0x87), (24, 1)] {
        request[offset..offset + 4].copy_from_slice(&word.to_le_bytes());
    }
    request
}

/// SystemBatteries.cs `MisiomLevel(reply)`: 87 <level> as O HUB reads it; 00 00 is off; anything
/// else (shorter than two bytes, 87 00, a level over 100) is no answer.
pub(super) fn decode(reply: &[u8]) -> Answer {
    match reply {
        [0x00, 0x00, ..] => Answer::Off,
        [0x87, level @ 1..=100, ..] => Answer::Level(*level),
        _ => Answer::Nothing,
    }
}

/// The match in SystemBatteries.cs `MisiomPath(cls, vid, pid, xmosctl)`, on the path in lower case
/// (`ToLowerInvariant`; the patterns are lower case): it holds "vid_<vid>&pid_<pid>&mi_" (an
/// interface of the dongle's composite USB device), and, when `xmosctl` (the KSCATEGORY_AUDIO
/// look), it ends in "\xmosctl", the control interface of Misiom's driver.
pub(super) fn matches(path: &str, model: &Model, xmosctl: bool) -> bool {
    let path = path.to_lowercase();
    path.contains(&format!("vid_{}&pid_{}&mi_", model.vid, model.pid)) && (!xmosctl || path.ends_with("\\xmosctl"))
}

/// The choice in SystemBatteries.cs `MisiomPath(vid, pid)`:
/// `MisiomPath(KSCATEGORY_AUDIO, vid, pid, true) ?? MisiomPath(KSCATEGORY_DEVICECONTROL, vid, pid, false)`.
/// The first of `audio` (the KSCATEGORY_AUDIO interfaces, in the order Windows listed them) that
/// is the dongle's and ends in "\xmosctl"; else the first of the dongle's interfaces among
/// `devicecontrol` (KSCATEGORY_DEVICECONTROL, O HUB's second choice), whatever its name. As `??`
/// is lazy, `devicecontrol` is listed only when no AUDIO interface matched.
fn pick<I: AsRef<str>>(model: &Model, audio: Vec<I>, devicecontrol: impl FnOnce() -> Vec<I>) -> Option<I> {
    let first = |list: Vec<I>, xmosctl: bool| list.into_iter().find(|i| matches(i.as_ref(), model, xmosctl));
    first(audio, true).or_else(|| first(devicecontrol(), false))
}

/// SystemBatteries.cs `AskMisiom(path)` once the interface is open: up to three tries, each with a
/// fresh, zeroed 128-byte reply; the first that decodes to a level or off is the answer (the whole
/// reply buffer is decoded, whatever byte count the call returned). After a try that failed or gave
/// no answer it sleeps 500 ms, the last one included. `call` is one DeviceIoControl, true when it
/// succeeded; `sleep` is `Thread.Sleep`.
fn ask_with(mut call: impl FnMut(&[u8; SIZE], &mut [u8; SIZE]) -> bool, mut sleep: impl FnMut(Duration)) -> Answer {
    let request = request();
    for _ in 0..ATTEMPTS {
        let mut reply = [0u8; SIZE];
        if call(&request, &mut reply) {
            let answer = decode(&reply);
            if answer != Answer::Nothing {
                return answer;
            }
        }
        sleep(RETRY_AFTER);
    }
    Answer::Nothing
}

/// SystemBatteries.cs `Entry(id, model[2], "misiom", last, misiomOn[id])`: no type, and no charging
/// state (O HUB reads none).
fn entry(model: &Model, level: u8, on: bool) -> Found {
    Found {
        id: model.id(),
        name: model.name.into(),
        kind: "misiom".into(),
        capacity: level,
        connected: on,
        device_type: None,
        charging: None,
    }
}

/// What SystemBatteries.cs kept for one model between scans: `misiomAskedAt[id]`,
/// `misiomLevel[id]` and `misiomOn[id]`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Remembered {
    /// When it was last asked (set before asking, whatever the answer).
    asked_at: Option<Instant>,
    /// The last level read; dropped when the interface is gone.
    level: Option<u8>,
    /// On at the last answer that was a level or off.
    on: bool,
}

/// The Misiom statics of SystemBatteries.cs, one [`Remembered`] per row of [`MODELS`].
#[derive(Debug, Default)]
struct Memory {
    models: [Remembered; MODELS.len()],
}

impl Memory {
    /// SystemBatteries.cs `Misiom(found)`, for each model in turn:
    /// - its interface (`path_of`, MisiomPath) isn't there (unplugged, or no Misiom driver): its
    ///   last level is forgotten and nothing is listed. When it was last asked is kept, so a
    ///   dongle back within the minute is listed only after the next ask;
    /// - not asked yet, or last asked a minute ago or more: it is asked (`ask`, AskMisiom), the
    ///   time noted first. A level is remembered and the headset is on; off keeps the last level,
    ///   the headset off; no answer changes nothing (an "on" headset stays on);
    /// - between asks nothing is asked and the remembered entry is listed again;
    /// - listed when a level is remembered: off, it keeps its last level, as a Bluetooth device
    ///   that went away does. Before any level (off, or no answer, from the start) nothing is.
    ///
    /// `clock` is `DateTime.UtcNow`, read for each model once its interface is found (so after
    /// the asks of the models before it), as there.
    fn scan<P>(
        &mut self,
        found: &mut Vec<Found>,
        mut clock: impl FnMut() -> Instant,
        mut path_of: impl FnMut(&Model) -> Option<P>,
        mut ask: impl FnMut(&P) -> Answer,
    ) {
        for (model, memory) in MODELS.iter().zip(&mut self.models) {
            let Some(path) = path_of(model) else {
                memory.level = None;
                continue;
            };
            let now = clock();
            if memory.asked_at.is_none_or(|asked| now.saturating_duration_since(asked) >= ASK_EVERY) {
                memory.asked_at = Some(now);
                match ask(&path) {
                    Answer::Level(level) => {
                        memory.level = Some(level);
                        memory.on = true;
                    }
                    Answer::Off => memory.on = false,
                    Answer::Nothing => {}
                }
            }
            if let Some(level) = memory.level {
                found.push(entry(model, level, memory.on));
            }
        }
    }
}

thread_local! {
    /// SystemBatteries.cs kept the Misiom state in statics of its process. The watcher
    /// (`--every 10`) was one long-running process, so it kept them from scan to scan; each
    /// one-off scan (Add device, the support check) was a new process that started empty and so
    /// asked at once. Here each is a thread: the watcher scans on one thread of its own for as
    /// long as it runs, and each one-off scan on a new thread, so per-thread state behaves as
    /// those processes did (and a one-off scan never waits on the watcher's ask).
    static MEMORY: RefCell<Memory> = RefCell::new(Memory::default());
}

/// SystemBatteries.cs `Misiom(found)`: adds an entry per Misiom headset whose dongle and driver are
/// there and whose level has been read ("audio:<vid>:<pid>", kind "misiom", connected while on).
/// Asks each at most once a minute (see [`Memory::scan`]); an ask that gets no answer from an
/// interface that opened takes 1.5 s (three tries, 500 ms apart). Nothing on a system without
/// Windows.
pub(super) fn read(found: &mut Vec<Found>) {
    MEMORY.with_borrow_mut(|memory| memory.scan(found, Instant::now, imp::path_of, imp::ask));
}

#[cfg(windows)]
mod imp {
    use std::iter;
    use std::ptr::addr_of_mut;
    use std::thread;

    use windows::core::{GUID, PCWSTR};
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        CM_Get_Device_Interface_ListW, CM_Get_Device_Interface_List_SizeW, CM_GET_DEVICE_INTERFACE_LIST_PRESENT,
        CR_SUCCESS,
    };
    use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows::Win32::System::IO::DeviceIoControl;

    use super::{ask_with, pick, Answer, Model, IOCTL, SIZE};

    /// SystemBatteries.cs `KSCATEGORY_AUDIO` {6994AD04-93EF-11D0-A3CC-00A0C9223196}, where O HUB
    /// looks first. (The windows crate has it under Win32_Media_KernelStreaming, which this crate
    /// doesn't enable.)
    pub(super) const KSCATEGORY_AUDIO: GUID = GUID::from_u128(0x6994ad04_93ef_11d0_a3cc_00a0c9223196);
    /// SystemBatteries.cs `KSCATEGORY_DEVICECONTROL` {50894FA4-9206-4A91-8728-CF6F268F271D}: O HUB's
    /// second choice. (Not in the windows crate.)
    pub(super) const KSCATEGORY_DEVICECONTROL: GUID = GUID::from_u128(0x50894fa4_9206_4a91_8728_cf6f268f271d);

    /// A device interface: its path as Windows listed it, NUL-terminated UTF-16 (for CreateFileW),
    /// and as text (for the match).
    pub struct Interface {
        wide: Vec<u16>,
        pub(super) text: String,
    }

    /// The interface list SystemBatteries.cs `MisiomPath(cls, ...)` reads: every present interface
    /// of the class, of any device (flags 0, no device id). Empty when either call fails or the
    /// list is empty (a length of 1 or less), as there.
    pub(super) fn interfaces(class: &GUID) -> Vec<Interface> {
        let mut length = 0u32;
        // SAFETY: `class` and `length` are valid for the call; a null device id means every device.
        let sized = unsafe {
            CM_Get_Device_Interface_List_SizeW(&mut length, class, PCWSTR::null(), CM_GET_DEVICE_INTERFACE_LIST_PRESENT)
        };
        if sized != CR_SUCCESS || length <= 1 {
            return Vec::new();
        }
        let mut buffer = vec![0u16; length as usize];
        // SAFETY: the wrapper passes the slice's own pointer and length.
        if unsafe { CM_Get_Device_Interface_ListW(class, PCWSTR::null(), &mut buffer, CM_GET_DEVICE_INTERFACE_LIST_PRESENT) }
            != CR_SUCCESS
        {
            return Vec::new();
        }
        // NUL-separated, empty entries dropped (C# `Split('\0', RemoveEmptyEntries)`).
        buffer
            .split(|&c| c == 0)
            .filter(|path| !path.is_empty())
            .map(|path| Interface {
                text: String::from_utf16_lossy(path),
                wide: path.iter().copied().chain(iter::once(0)).collect(),
            })
            .collect()
    }

    /// The match ([`pick`]) is on the path's text.
    impl AsRef<str> for Interface {
        fn as_ref(&self) -> &str {
            &self.text
        }
    }

    /// SystemBatteries.cs `MisiomPath(vid, pid)`: the first of the dongle's interfaces ending in
    /// "\xmosctl" among the KSCATEGORY_AUDIO ones; else (O HUB's second choice) the first of its
    /// interfaces among the KSCATEGORY_DEVICECONTROL ones, whatever its name, that list read only
    /// then ([`pick`]).
    pub fn path_of(model: &Model) -> Option<Interface> {
        pick(model, interfaces(&KSCATEGORY_AUDIO), || interfaces(&KSCATEGORY_DEVICECONTROL))
    }

    /// The open interface, closed when dropped (C#'s `using`).
    struct Handle(HANDLE);

    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: the handle is open and owned here.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    /// SystemBatteries.cs `AskMisiom(path)`: `CreateFileW(path, 0xC0000000, 3, null, 3, 0, null)`,
    /// read and write access, sharing read and write, OPEN_EXISTING, no flags (so each call is
    /// synchronous, with no timeout of its own, as there). An interface that doesn't open is no
    /// answer at once, with no retry. Then up to three DeviceIoControl 0x2214D3 calls
    /// ([`ask_with`]).
    pub fn ask(interface: &Interface) -> Answer {
        // SAFETY: `interface.wide` is NUL-terminated and outlives the call.
        let opened = unsafe {
            CreateFileW(
                PCWSTR(interface.wide.as_ptr()),
                GENERIC_READ.0 | GENERIC_WRITE.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            )
        };
        let Ok(handle) = opened else { return Answer::Nothing };
        let handle = Handle(handle);
        let call = |request: &[u8; SIZE], reply: &mut [u8; SIZE]| {
            let mut returned = 0u32;
            // SAFETY: the handle is open and synchronous; both buffers are SIZE bytes and outlive
            // the call.
            unsafe {
                DeviceIoControl(
                    handle.0,
                    IOCTL,
                    Some(request.as_ptr().cast()),
                    SIZE as u32,
                    Some(reply.as_mut_ptr().cast()),
                    SIZE as u32,
                    Some(addr_of_mut!(returned)),
                    None,
                )
            }
            .is_ok()
        };
        ask_with(call, thread::sleep)
    }
}

#[cfg(not(windows))]
mod imp {
    use super::{Answer, Model};

    /// Without Windows there is no Misiom driver: no interface is ever found, nothing is asked.
    pub enum Interface {}

    pub fn path_of(_model: &Model) -> Option<Interface> {
        None
    }

    pub fn ask(interface: &Interface) -> Answer {
        match *interface {}
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    const ALPHA_PRO: &str = r"\\?\USB#VID_39A5&PID_3FF1&MI_00#7&2a5c1e3&0&0000#{6994ad04-93ef-11d0-a3cc-00a0c9223196}\xmosctl";
    const SCORPIO: &str = r"\\?\USB#VID_3206&PID_7015&MI_00#7&1b2c3d4&0&0000#{6994ad04-93ef-11d0-a3cc-00a0c9223196}\xmosctl";

    fn ids(list: &[Found]) -> Vec<&str> {
        list.iter().map(|d| d.id.as_str()).collect()
    }

    /// One scan at `now` (the clock doesn't move during it) with the given models' interfaces
    /// present, each ask answered by `answer`; returns the entries and which models were asked.
    fn scan(memory: &mut Memory, now: Instant, present: &[&str], answer: impl Fn(&str) -> Answer) -> (Vec<Found>, Vec<String>) {
        let mut found = Vec::new();
        let mut asked = Vec::new();
        memory.scan(
            &mut found,
            || now,
            |model| present.contains(&model.pid).then(|| model.id()),
            |id: &String| {
                asked.push(id.clone());
                answer(id.as_str())
            },
        );
        (found, asked)
    }

    // dddee42 / eef765b: SystemBatteries.cs MISIOM
    #[test]
    fn the_models_are_the_five_dongles_with_this_request() {
        assert_eq!(
            MODELS,
            [
                Model { vid: "39a5", pid: "3ff1", name: "Misiom Alpha Pro" },
                Model { vid: "3206", pid: "7015", name: "Misiom Scorpio" },
                Model { vid: "39a5", pid: "3d22", name: "Misiom Aries Ultra" },
                Model { vid: "39a5", pid: "3111", name: "Misiom Aries Ultra Base" },
                Model { vid: "3a95", pid: "3ee3", name: "Misiom Scorpio Base" },
            ]
        );
        assert_eq!(MODELS.map(|m| m.id()), ["audio:39a5:3ff1", "audio:3206:7015", "audio:39a5:3d22", "audio:39a5:3111", "audio:3a95:3ee3"]);
        for model in MODELS {
            assert!(super::super::is_system_id(&model.id()), "a Windows route: {model:?}");
        }
    }

    // research-1210.test.js: MISIOM_IOCTL = 0x002214D3
    #[test]
    fn the_request_is_four_words_and_a_one_at_offset_24() {
        assert_eq!(IOCTL, 0x002214D3);
        let request = request();
        assert_eq!(request.len(), 128);
        #[rustfmt::skip]
        let start: [u8; 28] = [
            23, 0, 0, 0,  67, 0, 0, 0,  23, 0, 0, 0,  0x87, 0, 0, 0,
            0, 0, 0, 0,   0, 0, 0, 0,   1, 0, 0, 0,
        ];
        assert_eq!(request[..28], start);
        assert!(request[28..].iter().all(|&b| b == 0));
    }

    #[test]
    fn a_reply_is_87_and_the_level_or_00_00_for_off() {
        assert_eq!(decode(&[0x87, 80]), Answer::Level(80));
        assert_eq!(decode(&[0x87, 1, 0xff, 0xff]), Answer::Level(1));
        assert_eq!(decode(&[0x87, 100]), Answer::Level(100));
        assert_eq!(decode(&[0x00, 0x00, 0x87]), Answer::Off);
        assert_eq!(decode(&[0u8; 128]), Answer::Off, "an untouched reply buffer reads as off, as in the C#");
        // 87 00 is "not ready yet"; over 100, another first byte or too short is no answer
        assert_eq!(decode(&[0x87, 0]), Answer::Nothing);
        assert_eq!(decode(&[0x87, 101]), Answer::Nothing);
        assert_eq!(decode(&[0x87, 0xff]), Answer::Nothing);
        assert_eq!(decode(&[0x86, 50]), Answer::Nothing);
        assert_eq!(decode(&[0x00, 50]), Answer::Nothing);
        assert_eq!(decode(&[0x87]), Answer::Nothing);
        assert_eq!(decode(&[]), Answer::Nothing);
    }

    #[test]
    fn the_interface_is_the_dongles_xmosctl_in_any_case() {
        let [alpha, scorpio, ..] = MODELS;
        assert!(matches(ALPHA_PRO, &alpha, true));
        assert!(matches(SCORPIO, &scorpio, true));
        assert!(!matches(ALPHA_PRO, &scorpio, true));
        assert!(!matches(SCORPIO, &alpha, true));
        // compared in lower case, as ToLowerInvariant
        assert!(matches(&ALPHA_PRO.to_uppercase(), &alpha, true));
        assert!(matches(r"\\?\usb#vid_39a5&pid_3ff1&mi_03#x#{guid}\XmosCtl", &alpha, true));
        // another interface of the dongle: not under KSCATEGORY_AUDIO, but any one does under
        // KSCATEGORY_DEVICECONTROL
        let wave = r"\\?\USB#VID_39A5&PID_3FF1&MI_00#7&2a5c1e3&0&0000#{6994ad04-93ef-11d0-a3cc-00a0c9223196}\wave";
        assert!(!matches(wave, &alpha, true));
        assert!(matches(wave, &alpha, false));
        assert!(!matches(&format!("{ALPHA_PRO}\\"), &alpha, true), "it must end in \\xmosctl");
        assert!(!matches(r"\\?\USB#VID_39A5&PID_3FF1&MI_00#x#{guid}xmosctl", &alpha, true));
        // an interface of the composite device only (&mi_), and that exact id
        assert!(!matches(r"\\?\USB#VID_39A5&PID_3FF1#123#{guid}\xmosctl", &alpha, true));
        assert!(!matches(r"\\?\USB#VID_39A5&PID_3FF1#123#{guid}\xmosctl", &alpha, false));
        assert!(!matches(r"\\?\USB#VID_39A5&PID_3FF10&MI_00#x#{guid}\xmosctl", &alpha, true));
        assert!(!matches(r"\\?\USB#VID_39A5&PID_3FF2&MI_00#x#{guid}\xmosctl", &alpha, true));
        assert!(!matches("", &alpha, false));
    }

    // e3a9270 SystemBatteries.cs MisiomPath(vid, pid):
    // MisiomPath(KSCATEGORY_AUDIO, vid, pid, true) ?? MisiomPath(KSCATEGORY_DEVICECONTROL, vid, pid, false)
    #[test]
    fn the_audio_xmosctl_interface_comes_first_then_any_devicecontrol_one() {
        let [alpha, scorpio, ..] = MODELS;
        let wave = r"\\?\USB#VID_39A5&PID_3FF1&MI_00#7&2a5c1e3&0&0000#{6994ad04-93ef-11d0-a3cc-00a0c9223196}\wave";
        let second = r"\\?\USB#VID_39A5&PID_3FF1&MI_02#7&2a5c1e3&0&0002#{6994ad04-93ef-11d0-a3cc-00a0c9223196}\xmosctl";
        let control = r"\\?\USB#VID_39A5&PID_3FF1&MI_03#7&2a5c1e3&0&0003#{50894fa4-9206-4a91-8728-cf6f268f271d}\global";
        let control2 = r"\\?\USB#VID_39A5&PID_3FF1&MI_04#7&2a5c1e3&0&0004#{50894fa4-9206-4a91-8728-cf6f268f271d}\xmosctl";
        let scorpio_control = r"\\?\USB#VID_3206&PID_7015&MI_03#7&1b2c3d4&0&0003#{50894fa4-9206-4a91-8728-cf6f268f271d}\global";
        let unread = || -> Vec<&'static str> { panic!("KSCATEGORY_DEVICECONTROL listed after an AUDIO match") };

        // an AUDIO \xmosctl interface wins, and the DEVICECONTROL list isn't even read
        assert_eq!(pick(&alpha, vec![ALPHA_PRO], unread), Some(ALPHA_PRO));
        // the first match in list order, past other interfaces of the dongle and other models'
        assert_eq!(pick(&alpha, vec![wave, SCORPIO, ALPHA_PRO, second], unread), Some(ALPHA_PRO));
        assert_eq!(pick(&alpha, vec![second, ALPHA_PRO], unread), Some(second));
        assert_eq!(pick(&scorpio, vec![ALPHA_PRO, SCORPIO], unread), Some(SCORPIO));

        // no AUDIO \xmosctl (the dongle's \wave doesn't count): the DEVICECONTROL list is read
        let read = &Cell::new(0);
        let devicecontrol = move |list: Vec<&'static str>| {
            move || {
                read.set(read.get() + 1);
                list
            }
        };
        assert_eq!(pick(&alpha, vec![wave], devicecontrol(vec![control])), Some(control));
        assert_eq!(read.get(), 1);
        assert_eq!(pick(&alpha, Vec::new(), devicecontrol(vec![control])), Some(control));
        // any of the dongle's DEVICECONTROL interfaces counts, whatever its name; the first wins
        assert_eq!(pick(&alpha, vec![wave], devicecontrol(vec![scorpio_control, control, control2])), Some(control));
        assert_eq!(pick(&alpha, vec![wave], devicecontrol(vec![control2, control])), Some(control2));
        assert_eq!(read.get(), 4);

        // another model's interfaces are never taken, in either list
        assert_eq!(pick(&alpha, vec![SCORPIO], devicecontrol(vec![scorpio_control])), None);
        assert_eq!(pick(&scorpio, vec![ALPHA_PRO, wave], devicecontrol(vec![control, control2])), None);
        assert_eq!(pick(&alpha, Vec::new(), devicecontrol(Vec::new())), None);
        assert_eq!(read.get(), 7);
    }

    #[test]
    fn an_ask_tries_three_times_half_a_second_apart() {
        let sleeps = RefCell::new(Vec::new());
        let calls = Cell::new(0);
        // nothing works: three tries, a sleep after each (the untouched 00 00 of a failed call is
        // not off)
        let answer = ask_with(|_, _| {
            calls.set(calls.get() + 1);
            false
        }, |d| sleeps.borrow_mut().push(d));
        assert_eq!(answer, Answer::Nothing);
        assert_eq!(calls.get(), 3);
        assert_eq!(*sleeps.borrow(), [Duration::from_millis(500); 3]);

        // a failed call's reply is never decoded, whatever it holds (C#: MisiomLevel only inside
        // `if (DeviceIoControl(...))`)
        calls.set(0);
        sleeps.borrow_mut().clear();
        let answer = ask_with(|_, reply| {
            calls.set(calls.get() + 1);
            reply[..2].copy_from_slice(&[0x87, 0x50]);
            false
        }, |d| sleeps.borrow_mut().push(d));
        assert_eq!((answer, calls.get()), (Answer::Nothing, 3));
        assert_eq!(*sleeps.borrow(), [Duration::from_millis(500); 3]);
        // a failed call with 87 50, then one that succeeds with 87 60: the second one's level
        let replies = RefCell::new(vec![(false, [0x87, 0x50]), (true, [0x87, 0x60])]);
        sleeps.borrow_mut().clear();
        let answer = ask_with(|_, reply| {
            let (ok, next) = replies.borrow_mut().remove(0);
            reply[..2].copy_from_slice(&next);
            ok
        }, |d| sleeps.borrow_mut().push(d));
        assert_eq!(answer, Answer::Level(0x60));
        assert_eq!(*sleeps.borrow(), [Duration::from_millis(500)]);

        // the request goes out each time; 87 00 (not ready) then a level
        let replies = RefCell::new(vec![vec![0x87, 0x00], vec![0x87, 64]]);
        sleeps.borrow_mut().clear();
        let answer = ask_with(|request, reply| {
            assert_eq!(*request, super::request());
            let next = replies.borrow_mut().remove(0);
            reply[..next.len()].copy_from_slice(&next);
            true
        }, |d| sleeps.borrow_mut().push(d));
        assert_eq!(answer, Answer::Level(64));
        assert_eq!(sleeps.borrow().len(), 1);

        // off is an answer: no retry
        sleeps.borrow_mut().clear();
        let answer = ask_with(|_, _| true, |d| sleeps.borrow_mut().push(d));
        assert_eq!(answer, Answer::Off, "a call that succeeds without writing reads as 00 00");
        assert!(sleeps.borrow().is_empty());

        // each try starts from a zeroed reply
        let tries = Cell::new(0);
        let answer = ask_with(|_, reply| {
            assert!(reply.iter().all(|&b| b == 0));
            tries.set(tries.get() + 1);
            reply[0] = 0x87;
            reply[1] = 0xC8;
            true
        }, |_| {});
        assert_eq!((answer, tries.get()), (Answer::Nothing, 3));
    }

    #[test]
    fn entries_look_like_the_helpers_json() {
        let d = entry(&MODELS[0], 80, true);
        let line = r#"{"id":"audio:39a5:3ff1","name":"Misiom Alpha Pro","kind":"misiom","capacity":80,"connected":true}"#;
        assert_eq!(serde_json::to_string(&d).unwrap(), line);
        assert_eq!(super::super::parse_scan(line), Some(vec![d]));
        let off = entry(&MODELS[1], 35, false);
        assert_eq!(
            serde_json::to_string(&off).unwrap(),
            r#"{"id":"audio:3206:7015","name":"Misiom Scorpio","kind":"misiom","capacity":35,"connected":false}"#
        );
        assert_eq!((off.device_type, off.charging), (None, None));
    }

    #[test]
    fn a_headset_is_asked_at_most_once_a_minute_and_listed_from_memory_between() {
        let mut memory = Memory::default();
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        let never = |id: &str| -> Answer { panic!("{id} asked between asks") };

        // asked at once
        let (found, asked) = scan(&mut memory, at(0), &["3ff1"], |_| Answer::Level(80));
        assert_eq!(asked, ["audio:39a5:3ff1"]);
        assert_eq!(found, [entry(&MODELS[0], 80, true)]);
        // the watcher's next scans within the minute: the remembered entry, nothing asked
        let (found, _) = scan(&mut memory, at(10), &["3ff1"], never);
        assert_eq!(found, [entry(&MODELS[0], 80, true)]);
        let (found, _) = scan(&mut memory, at(0) + Duration::from_millis(59_999), &["3ff1"], never);
        assert_eq!(found, [entry(&MODELS[0], 80, true)]);
        // a minute on: asked again; off keeps the last level, not connected
        let (found, asked) = scan(&mut memory, at(60), &["3ff1"], |_| Answer::Off);
        assert_eq!(asked.len(), 1);
        assert_eq!(found, [entry(&MODELS[0], 80, false)]);
        // no answer changes nothing
        let (found, _) = scan(&mut memory, at(120), &["3ff1"], |_| Answer::Nothing);
        assert_eq!(found, [entry(&MODELS[0], 80, false)]);
        let (found, _) = scan(&mut memory, at(180), &["3ff1"], |_| Answer::Level(75));
        assert_eq!(found, [entry(&MODELS[0], 75, true)]);
        let (found, _) = scan(&mut memory, at(240), &["3ff1"], |_| Answer::Nothing);
        assert_eq!(found, [entry(&MODELS[0], 75, true)], "a failed ask leaves an on headset on");
        // the minute counts from the ask, not from the last level
        let (_, asked) = scan(&mut memory, at(299), &["3ff1"], never);
        assert!(asked.is_empty());
    }

    #[test]
    fn a_dongle_that_goes_away_is_forgotten_and_back_within_the_minute_waits_for_the_next_ask() {
        let mut memory = Memory::default();
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        let never = |id: &str| -> Answer { panic!("{id} asked") };

        scan(&mut memory, at(0), &["3ff1"], |_| Answer::Level(80));
        // unplugged (or Misiom's driver gone): nothing listed, nothing asked
        let (found, asked) = scan(&mut memory, at(10), &[], never);
        assert!(found.is_empty() && asked.is_empty());
        // back before the minute is up: still nothing (its level was dropped, its ask time kept)
        let (found, _) = scan(&mut memory, at(20), &["3ff1"], never);
        assert!(found.is_empty());
        // the next ask lists it again
        let (found, asked) = scan(&mut memory, at(60), &["3ff1"], |_| Answer::Level(70));
        assert_eq!(asked.len(), 1);
        assert_eq!(found, [entry(&MODELS[0], 70, true)]);
        // back, but off: not listed until a level is read
        scan(&mut memory, at(70), &[], never);
        let (found, _) = scan(&mut memory, at(120), &["3ff1"], |_| Answer::Off);
        assert!(found.is_empty());
    }

    #[test]
    fn nothing_is_listed_before_a_level_is_read() {
        let t0 = Instant::now();
        // off from the start
        let mut memory = Memory::default();
        let (found, asked) = scan(&mut memory, t0, &["3ff1"], |_| Answer::Off);
        assert_eq!((found.len(), asked.len()), (0, 1));
        // no answer from the start: not asked again for a minute
        let mut memory = Memory::default();
        let (found, _) = scan(&mut memory, t0, &["3ff1"], |_| Answer::Nothing);
        assert!(found.is_empty());
        let (found, asked) = scan(&mut memory, t0 + Duration::from_secs(30), &["3ff1"], |_| Answer::Level(50));
        assert!(found.is_empty() && asked.is_empty());
        let (found, _) = scan(&mut memory, t0 + Duration::from_secs(60), &["3ff1"], |_| Answer::Level(50));
        assert_eq!(found, [entry(&MODELS[0], 50, true)]);
    }

    #[test]
    fn each_model_has_its_own_minute_and_they_are_listed_in_order() {
        let mut memory = Memory::default();
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        let level = |id: &str| Answer::Level(if id == "audio:39a5:3ff1" { 90 } else { 40 });

        let (found, asked) = scan(&mut memory, at(0), &["7015"], level);
        assert_eq!(asked, ["audio:3206:7015"]);
        assert_eq!(found, [entry(&MODELS[1], 40, true)]);
        // the Alpha Pro's dongle comes: asked at once, the Scorpio not yet
        let (found, asked) = scan(&mut memory, at(30), &["3ff1", "7015"], level);
        assert_eq!(asked, ["audio:39a5:3ff1"]);
        assert_eq!(ids(&found), ["audio:39a5:3ff1", "audio:3206:7015"]);
        let (_, asked) = scan(&mut memory, at(60), &["3ff1", "7015"], level);
        assert_eq!(asked, ["audio:3206:7015"]);
        let (found, asked) = scan(&mut memory, at(90), &["3ff1", "7015"], level);
        assert_eq!(asked, ["audio:39a5:3ff1"]);
        assert_eq!(found, [entry(&MODELS[0], 90, true), entry(&MODELS[1], 40, true)]);
    }

    #[test]
    fn each_model_notes_the_time_it_is_asked_after_the_asks_before_it() {
        // C# reads DateTime.UtcNow per model, so the Scorpio's ask time comes after the Alpha
        // Pro's ask (up to 1.5 s when it gets no answer).
        let mut memory = Memory::default();
        let t0 = Instant::now();
        let clock = Cell::new(t0);
        let mut found = Vec::new();
        let mut reads = Vec::new();
        memory.scan(
            &mut found,
            || {
                reads.push(clock.get());
                clock.get()
            },
            |model| MODELS[..2].contains(model).then(|| model.id()),
            |id: &String| {
                if id == "audio:39a5:3ff1" {
                    clock.set(clock.get() + Duration::from_millis(1500)); // three tries, no answer
                    Answer::Nothing
                } else {
                    Answer::Level(40)
                }
            },
        );
        assert_eq!(reads, [t0, t0 + Duration::from_millis(1500)]);
        assert_eq!(found, [entry(&MODELS[1], 40, true)]);
        assert_eq!(memory.models[0].asked_at, Some(t0));
        assert_eq!(memory.models[1].asked_at, Some(t0 + Duration::from_millis(1500)));
        // a model whose interface isn't there doesn't read the clock
        let mut reads = 0;
        memory.scan(
            &mut Vec::new(),
            || {
                reads += 1;
                t0
            },
            |_| None::<String>,
            |_| panic!("nothing to ask"),
        );
        assert_eq!(reads, 0);
        // a minute after the Alpha Pro's ask but not yet after the Scorpio's: only it is asked
        let (_, asked) = scan(&mut memory, t0 + Duration::from_secs(61), &["3ff1", "7015"], |_| Answer::Level(50));
        assert_eq!(asked, ["audio:39a5:3ff1"]);
    }

    #[test]
    fn a_new_scan_thread_starts_with_nothing_remembered() {
        MEMORY.with_borrow_mut(|memory| memory.models[0].level = Some(80));
        let fresh = std::thread::spawn(|| MEMORY.with_borrow(|memory| memory.models[0])).join().unwrap();
        assert_eq!(fresh, Remembered::default());
        assert_eq!(MEMORY.with_borrow(|memory| memory.models[0].level), Some(80));
    }

    #[cfg(windows)]
    #[test]
    fn the_interface_classes_are_the_csharp_ones() {
        assert_eq!(format!("{:?}", imp::KSCATEGORY_AUDIO).to_lowercase(), "6994ad04-93ef-11d0-a3cc-00a0c9223196");
        assert_eq!(format!("{:?}", imp::KSCATEGORY_DEVICECONTROL).to_lowercase(), "50894fa4-9206-4a91-8728-cf6f268f271d");
    }

    /// Lists this PC's audio interfaces and reads any Misiom headset there (a Misiom dongle with
    /// Misiom's driver is asked for its level, as O HUB asks it; nothing else is opened).
    #[cfg(windows)]
    #[test]
    fn a_real_read_lists_only_misiom_headsets() {
        for i in imp::interfaces(&imp::KSCATEGORY_AUDIO) {
            assert!(!i.text.is_empty() && !i.text.contains('\0'));
        }
        let mut found = Vec::new();
        std::thread::spawn(move || {
            read(&mut found);
            found
        })
        .join()
        .unwrap()
        .iter()
        .for_each(|d| assert!(d.id.starts_with("audio:") && d.kind == "misiom" && (1..=100).contains(&d.capacity), "{d:?}"));
    }
}
