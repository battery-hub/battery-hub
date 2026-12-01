//! A USB dongle's virtual COM port: port of src/main/hid/serial-exchange.ps1 (upgrade-electron),
//! which drivers::atk_serial and drivers::kraken_serial ran through PowerShell, for headsets whose
//! dongle answers there instead of over HID. Step by step, as the script did it:
//!
//! 1. Find the port by the device's vendor and product id: the `PortName` under
//!    `Device Parameters` of every instance of every `HKLM\SYSTEM\CurrentControlSet\Enum\USB` key
//!    whose name starts `VID_xxxx&PID_xxxx` (ignoring case), the first one that is present now,
//!    i.e. listed under `HKLM\HARDWARE\DEVICEMAP\SERIALCOMM` (.NET's SerialPort.GetPortNames).
//!    None: [`Failure::NoPort`] (exit code 4).
//! 2. Open it as .NET's `System.IO.Ports.SerialPort` does: `baud`, 8 data bits, no parity, one stop
//!    bit, no handshake, read timeout 100 ms, write timeout 500 ms, DTR and RTS raised only with
//!    `dtr`. Any failure: [`Failure::Busy`] (exit code 5: the vendor's own app holds the port).
//! 3. For each request: drop what came in before, write it as one `frame_length`-byte frame, then
//!    collect what comes back (looking every 20 ms) until [`reply_complete`] or `timeout_ms`.
//! 4. Close it as .NET does: DTR dropped, both buffers purged.
//!
//! Any other failure, or going over the 8 s the JS gave the script, is [`Failure::Failed`], which
//! the drivers report as "headset is not answering".

// The DCB helpers below are only used by the Windows code.
#![cfg_attr(not(windows), allow(dead_code))]

use std::time::Duration;

/// The script's parameters (`-Vid`, `-ProductId`, `-Requests`, `-Baud`, `-TimeoutMs`,
/// `-FrameLength`, `-ReplyPrefix`, `-ReplyLength`, `-Dtr`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exchange {
    /// The USB device whose port to use.
    pub vid: u16,
    pub pid: u16,
    /// Sent one at a time, in order, each as one frame.
    pub requests: Vec<Vec<u8>>,
    /// Default 9600.
    pub baud: u32,
    /// How long each request waits for its reply. Default 800 ms.
    pub timeout_ms: u64,
    /// Requests are zero-filled (or cut) to this many bytes. Default 64.
    pub frame_length: usize,
    /// None by default: replies are 64-byte frames echoing the request (see [`reply_complete`]).
    pub reply_prefix: Vec<u8>,
    /// Default 64.
    pub reply_length: usize,
    /// Raise DTR and RTS before writing.
    pub dtr: bool,
}

impl Exchange {
    /// The script's defaults, for the device `vid:pid`.
    pub fn new(vid: u16, pid: u16, requests: Vec<Vec<u8>>) -> Self {
        Exchange {
            vid,
            pid,
            requests,
            baud: 9600,
            timeout_ms: 800,
            frame_length: 64,
            reply_prefix: Vec::new(),
            reply_length: 64,
            dtr: false,
        }
    }
}

/// How an exchange failed: the cases the drivers turn into different messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// Exit code 4: no present COM port belongs to the device.
    NoPort,
    /// Exit code 5: the port wouldn't open (another program, usually the vendor's app, holds it).
    Busy,
    /// Anything else: the script failed, or ran past the 8 s the JS allowed it.
    Failed,
}

/// The JS killed the script after this long (execFile timeout), which it read as a failure.
pub const BUDGET: Duration = Duration::from_millis(8000);

/// What came back for each request, in order (empty when nothing did).
pub fn exchange(x: &Exchange) -> Result<Vec<Vec<u8>>, Failure> {
    imp::exchange(x)
}

/// A request as the script wrote it: `frame_length` bytes, the request's own first.
pub fn frame(request: &[u8], frame_length: usize) -> Vec<u8> {
    let mut f = vec![0u8; frame_length];
    let n = request.len().min(frame_length);
    f[..n].copy_from_slice(&request[..n]);
    f
}

/// Whether the bytes `got` so far hold the reply to `frame`:
/// - with a `prefix`: it starts at some byte with room for a whole `reply_length`-byte reply after
///   it (the Razer Kraken V3 Pro's HCI-style replies, which Windows may hand over in pieces);
/// - without: one of the 64-byte frames from the start echoes the request's two bytes after its
///   lead byte (bytes 1 and 2), whatever its own lead byte is.
pub fn reply_complete(got: &[u8], frame: &[u8], prefix: &[u8], reply_length: usize) -> bool {
    if prefix.is_empty() {
        return got.chunks_exact(64).any(|f| Some(&f[1]) == frame.get(1) && Some(&f[2]) == frame.get(2));
    }
    if got.len() < reply_length {
        return false;
    }
    (0..=got.len() - reply_length).any(|at| prefix.iter().enumerate().all(|(k, b)| got.get(at + k) == Some(b)))
}

/// Whether a key under Enum\USB is the device's: `VID_xxxx&PID_xxxx` and anything after it
/// (`&MI_02` for one interface), ignoring case as PowerShell's `-like` does.
pub fn is_device_key(name: &str, vid: u16, pid: u16) -> bool {
    let want = format!("VID_{vid:04X}&PID_{pid:04X}");
    name.len() >= want.len() && name.as_bytes()[..want.len()].eq_ignore_ascii_case(want.as_bytes())
}

/// The first of the device's ports (registry order) that is present now; names compare ignoring
/// case, as PowerShell's `-contains` does.
pub fn choose_port(candidates: &[String], present: &[String]) -> Option<String> {
    candidates.iter().find(|c| present.iter().any(|p| p.eq_ignore_ascii_case(c))).cloned()
}

// The DCB bit field (winbase.h), with the bit numbers .NET's SerialStream uses (NativeMethods).
// Only the Windows code uses them; they live out here so their tests run everywhere.
const F_BINARY: u32 = 0;
const F_PARITY: u32 = 1;
const F_OUTX_CTS_FLOW: u32 = 2;
const F_OUTX_DSR_FLOW: u32 = 3;
const F_DTR_CONTROL: u32 = 4;
const F_DSR_SENSITIVITY: u32 = 6;
const F_OUTX: u32 = 8;
const F_INX: u32 = 9;
const F_ERROR_CHAR: u32 = 10;
const F_NULL: u32 = 11;
const F_RTS_CONTROL: u32 = 12;
const F_ABORT_ON_ERROR: u32 = 14;
const DTR_CONTROL_DISABLE: u32 = 0;
const DTR_CONTROL_ENABLE: u32 = 1;
const RTS_CONTROL_DISABLE: u32 = 0;
const RTS_CONTROL_ENABLE: u32 = 1;
const RTS_CONTROL_HANDSHAKE: u32 = 2;

/// SerialStream.SetDcbFlag: fDtrControl and fRtsControl are two bits wide, the rest one.
fn set_dcb_flag(bits: u32, which: u32, setting: u32) -> u32 {
    let mask = if which == F_DTR_CONTROL || which == F_RTS_CONTROL { 0x3 } else { 0x1 };
    (bits & !(mask << which)) | ((setting & mask) << which)
}

fn get_dcb_flag(bits: u32, which: u32) -> u32 {
    let mask = if which == F_DTR_CONTROL || which == F_RTS_CONTROL { 0x3 } else { 0x1 };
    (bits >> which) & mask
}

/// The flags SerialStream.InitializeDCB sets for no parity, no handshake and NULs kept; the
/// others keep what GetCommState returned. An RTS left in handshake mode is turned off.
fn init_dcb_bits(bits: u32) -> u32 {
    let mut b = bits;
    for (flag, setting) in [
        (F_PARITY, 0),
        (F_BINARY, 1),
        (F_OUTX_CTS_FLOW, 0),
        (F_OUTX_DSR_FLOW, 0),
        (F_DTR_CONTROL, DTR_CONTROL_DISABLE),
        (F_DSR_SENSITIVITY, 0),
        (F_INX, 0),
        (F_OUTX, 0),
        (F_ERROR_CHAR, 0),
        (F_NULL, 0),
        (F_ABORT_ON_ERROR, 0),
    ] {
        b = set_dcb_flag(b, flag, setting);
    }
    if get_dcb_flag(b, F_RTS_CONTROL) == RTS_CONTROL_HANDSHAKE {
        b = set_dcb_flag(b, F_RTS_CONTROL, RTS_CONTROL_DISABLE);
    }
    b
}

#[cfg(windows)]
mod imp {
    use std::time::{Duration, Instant};

    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Devices::Communication::{
        ClearCommError, EscapeCommFunction, GetCommModemStatus, GetCommProperties, GetCommState, PurgeComm,
        SetCommState, SetCommTimeouts, SetupComm, CLEAR_COMM_ERROR_FLAGS, CLRDTR, CLRRTS, COMMPROP, COMMTIMEOUTS,
        COMSTAT, DCB, MODEM_STATUS_FLAGS, NOPARITY, ONESTOPBIT, PURGE_COMM_FLAGS, PURGE_RXABORT, PURGE_RXCLEAR,
        PURGE_TXABORT, PURGE_TXCLEAR, SETDTR, SETRTS,
    };
    use windows::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS, GENERIC_READ, GENERIC_WRITE};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FlushFileBuffers, GetFileType, FILE_FLAG_OVERLAPPED, FILE_SHARE_NONE, FILE_TYPE_CHAR,
        FILE_TYPE_UNKNOWN, OPEN_EXISTING,
    };
    use windows::Win32::System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegEnumValueW, RegGetValueW, RegOpenKeyExW, RegQueryInfoKeyW, HKEY,
        HKEY_LOCAL_MACHINE, KEY_READ, REG_EXPAND_SZ, REG_SZ, RRF_RT_REG_SZ,
    };

    use super::*;
    use crate::win::overlapped::{Io, OverlappedFile};
    use crate::win::{from_wide, wide};

    const ENUM_USB: &str = r"SYSTEM\CurrentControlSet\Enum\USB";
    const SERIALCOMM: &str = r"HARDWARE\DEVICEMAP\SERIALCOMM";
    /// `$sp.ReadTimeout = 100`.
    const READ_TIMEOUT_MS: u32 = 100;
    /// `$sp.WriteTimeout = 500`.
    const WRITE_TIMEOUT_MS: u32 = 500;
    /// SerialPort's default ReadBufferSize and WriteBufferSize (SetupComm).
    const READ_BUFFER: u32 = 4096;
    const WRITE_BUFFER: u32 = 2048;
    /// `Start-Sleep -Milliseconds 20` while nothing has come in.
    const POLL: Duration = Duration::from_millis(20);
    // SerialStream's DCB characters (NativeMethods DEFAULTXONCHAR, DEFAULTXOFFCHAR, EOFCHAR).
    const XON: i8 = 0x11;
    const XOFF: i8 = 0x13;
    const EOF: i8 = 0x1a;

    pub fn exchange(x: &Exchange) -> Result<Vec<Vec<u8>>, Failure> {
        let budget = Instant::now() + BUDGET;
        let name = choose_port(&usb_port_names(x.vid, x.pid), &present_ports()).ok_or(Failure::NoPort)?;
        let port = Port::open(&name, x.baud, x.dtr)?;
        // try { ... } finally { $sp.Close() }: a failed close fails the script too.
        let replies = port.run(x, budget);
        let closed = port.close();
        let replies = replies?;
        closed?;
        Ok(replies)
    }

    /// Milliseconds left until `deadline` (0 once it has passed).
    fn left(deadline: Instant) -> u32 {
        u32::try_from(deadline.saturating_duration_since(Instant::now()).as_millis()).unwrap_or(u32::MAX)
    }

    fn ok(r: windows::core::Result<()>) -> Result<(), Failure> {
        r.map_err(|_| Failure::Failed)
    }

    struct Port {
        file: OverlappedFile,
    }

    impl Port {
        /// `New-Object System.IO.Ports.SerialPort $port, $Baud, None, 8, One` then `$sp.Open()`.
        fn open(name: &str, baud: u32, dtr: bool) -> Result<Port, Failure> {
            // SerialPort refuses a `\\` name when it's made, before the script's try around Open.
            if name.starts_with(r"\\") {
                return Err(Failure::Failed);
            }
            // SerialStream takes only COM names.
            if !name.get(..3).is_some_and(|p| p.eq_ignore_ascii_case("COM")) {
                return Err(Failure::Busy);
            }
            let path = wide(&format!(r"\\.\{name}"));
            // read and write, not shared (comm ports are exclusive), overlapped, as SerialStream opens it
            let handle = unsafe {
                CreateFileW(
                    PCWSTR(path.as_ptr()),
                    GENERIC_READ.0 | GENERIC_WRITE.0,
                    FILE_SHARE_NONE,
                    None,
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED,
                    None,
                )
            }
            .map_err(|_| Failure::Busy)?;
            let port = Port { file: OverlappedFile::new(handle).ok_or(Failure::Busy)? };
            port.setup(baud, dtr).map_err(|_| Failure::Busy)?; // dropping `port` closes it
            Ok(port)
        }

        /// The rest of the SerialStream constructor, then SerialPort.Open's SetupComm.
        fn setup(&self, baud: u32, dtr: bool) -> Result<(), Failure> {
            let h = self.file.handle();
            unsafe {
                let kind = GetFileType(h);
                if kind != FILE_TYPE_CHAR && kind != FILE_TYPE_UNKNOWN {
                    return Err(Failure::Failed);
                }
                let mut prop = COMMPROP::default();
                let mut modem = MODEM_STATUS_FLAGS::default();
                ok(GetCommProperties(h, &mut prop))?;
                ok(GetCommModemStatus(h, &mut modem))?;
                // .NET compares the rate with dwMaxBaud as a number
                if prop.dwMaxBaud != 0 && baud > prop.dwMaxBaud {
                    return Err(Failure::Failed);
                }

                // InitializeDCB
                let mut dcb = DCB::default();
                ok(GetCommState(h, &mut dcb))?;
                dcb.DCBlength = std::mem::size_of::<DCB>() as u32;
                dcb.BaudRate = baud;
                dcb.ByteSize = 8;
                dcb.StopBits = ONESTOPBIT;
                dcb.Parity = NOPARITY;
                dcb._bitfield = init_dcb_bits(dcb._bitfield);
                dcb.ErrorChar = 0;
                dcb.XonChar = XON;
                dcb.XoffChar = XOFF;
                dcb.XonLim = (prop.dwCurrentRxQueue / 4) as u16;
                dcb.XoffLim = dcb.XonLim;
                dcb.EofChar = EOF;
                dcb.EvtChar = EOF;
                ok(SetCommState(h, &dcb))?;

                // DtrEnable: always set, line and DCB
                let dtr_control = if dtr { DTR_CONTROL_ENABLE } else { DTR_CONTROL_DISABLE };
                dcb._bitfield = set_dcb_flag(dcb._bitfield, F_DTR_CONTROL, dtr_control);
                ok(SetCommState(h, &dcb))?;
                ok(EscapeCommFunction(h, if dtr { SETDTR } else { CLRDTR }))?;

                // RtsEnable: set only when it differs from what the DCB has now
                if (get_dcb_flag(dcb._bitfield, F_RTS_CONTROL) == RTS_CONTROL_ENABLE) != dtr {
                    let rts_control = if dtr { RTS_CONTROL_ENABLE } else { RTS_CONTROL_DISABLE };
                    dcb._bitfield = set_dcb_flag(dcb._bitfield, F_RTS_CONTROL, rts_control);
                    ok(SetCommState(h, &dcb))?;
                    ok(EscapeCommFunction(h, if dtr { SETRTS } else { CLRRTS }))?;
                }

                // a read returns at once with what has come in, or after 100 ms with nothing
                let timeouts = COMMTIMEOUTS {
                    ReadIntervalTimeout: u32::MAX,
                    ReadTotalTimeoutMultiplier: u32::MAX,
                    ReadTotalTimeoutConstant: READ_TIMEOUT_MS,
                    WriteTotalTimeoutMultiplier: 0,
                    WriteTotalTimeoutConstant: WRITE_TIMEOUT_MS,
                };
                ok(SetCommTimeouts(h, &timeouts))?;
                // (SerialStream also starts a WaitCommEvent loop for its events; nothing here uses them.)
                ok(SetupComm(h, READ_BUFFER, WRITE_BUFFER))?;
            }
            Ok(())
        }

        /// The script's `foreach ($hex in $Requests.Split(','))`.
        fn run(&self, x: &Exchange, budget: Instant) -> Result<Vec<Vec<u8>>, Failure> {
            let mut replies = Vec::new();
            for request in &x.requests {
                let frame = frame(request, x.frame_length);
                self.purge(PURGE_RXCLEAR | PURGE_RXABORT)?; // $sp.DiscardInBuffer()
                self.write(&frame, budget)?;
                let mut got = Vec::new();
                let stop_at = Instant::now() + Duration::from_millis(x.timeout_ms);
                let mut done = false;
                while !done && Instant::now() < stop_at {
                    if Instant::now() >= budget {
                        return Err(Failure::Failed);
                    }
                    let n = self.bytes_to_read()?;
                    if n == 0 {
                        std::thread::sleep(POLL);
                        continue;
                    }
                    got.extend(self.read(n, budget)?);
                    done = reply_complete(&got, &frame, &x.reply_prefix, x.reply_length);
                }
                replies.push(got);
            }
            Ok(replies)
        }

        /// `$sp.BytesToRead`: ClearCommError's count of bytes waiting.
        fn bytes_to_read(&self) -> Result<usize, Failure> {
            let mut errors = CLEAR_COMM_ERROR_FLAGS::default();
            let mut stat = COMSTAT::default();
            ok(unsafe { ClearCommError(self.file.handle(), Some(&mut errors), Some(&mut stat)) })?;
            Ok(stat.cbInQue as usize)
        }

        /// `$sp.Read($buf, 0, $n)`. With the timeouts above it returns at once with what is there;
        /// nothing at all is SerialStream's TimeoutException.
        fn read(&self, n: usize, budget: Instant) -> Result<Vec<u8>, Failure> {
            match self.file.read(n, left(budget)) {
                (Io::Done(got), bytes) if got > 0 => Ok(bytes),
                _ => Err(Failure::Failed),
            }
        }

        /// `$sp.Write($frame, 0, $FrameLength)`. Nothing written within the 500 ms write timeout is
        /// SerialStream's TimeoutException; part of it is accepted as .NET accepts it.
        fn write(&self, frame: &[u8], budget: Instant) -> Result<(), Failure> {
            if frame.is_empty() {
                return Ok(()); // SerialStream.Write returns at once for 0 bytes
            }
            match self.file.write(frame, left(budget)) {
                Io::Done(written) if written > 0 => Ok(()),
                _ => Err(Failure::Failed),
            }
        }

        fn purge(&self, flags: PURGE_COMM_FLAGS) -> Result<(), Failure> {
            ok(unsafe { PurgeComm(self.file.handle(), flags) })
        }

        /// `$sp.Close()`: SerialPort.Dispose flushes, then SerialStream.Dispose drops DTR, flushes,
        /// purges the input and output buffers and closes the handle. A step that fails (dropping
        /// DTR fails when the dongle was pulled out) throws there, which failed the script.
        fn close(self) -> Result<(), Failure> {
            let h = self.file.handle();
            let closed = unsafe {
                let _ = FlushFileBuffers(h);
                EscapeCommFunction(h, CLRDTR).is_ok() && {
                    let _ = FlushFileBuffers(h);
                    PurgeComm(h, PURGE_RXCLEAR | PURGE_RXABORT).is_ok() && PurgeComm(h, PURGE_TXCLEAR | PURGE_TXABORT).is_ok()
                }
            };
            drop(self.file); // CloseHandle
            if closed {
                Ok(())
            } else {
                Err(Failure::Failed)
            }
        }
    }

    /// Every `PortName` the device ever had: `Enum\USB\VID_xxxx&PID_xxxx*\<instance>\Device
    /// Parameters`, in registry order (each instance key is kept for unplugged devices too).
    fn usb_port_names(vid: u16, pid: u16) -> Vec<String> {
        let mut ports = Vec::new();
        let Some(usb) = Key::open(HKEY_LOCAL_MACHINE, ENUM_USB) else { return ports };
        for name in usb.subkeys().into_iter().filter(|k| is_device_key(k, vid, pid)) {
            let Some(device) = Key::open(usb.0, &name) else { continue };
            for instance in device.subkeys() {
                if let Some(port) = device.string(&format!(r"{instance}\Device Parameters"), "PortName") {
                    if !port.is_empty() {
                        ports.push(port);
                    }
                }
            }
        }
        ports
    }

    /// The COM ports present now: the values under `HARDWARE\DEVICEMAP\SERIALCOMM`.
    fn present_ports() -> Vec<String> {
        Key::open(HKEY_LOCAL_MACHINE, SERIALCOMM).map(|k| k.string_values()).unwrap_or_default()
    }

    /// An open registry key, closed when dropped.
    struct Key(HKEY);

    impl Key {
        fn open(parent: HKEY, path: &str) -> Option<Key> {
            let path = wide(path);
            let mut key = HKEY(std::ptr::null_mut());
            let r = unsafe { RegOpenKeyExW(parent, PCWSTR(path.as_ptr()), None, KEY_READ, &mut key) };
            (r == ERROR_SUCCESS).then_some(Key(key))
        }

        /// The names of the subkeys, in registry order.
        fn subkeys(&self) -> Vec<String> {
            let mut names = Vec::new();
            let mut buf = [0u16; 256]; // a key name is at most 255 characters
            for index in 0u32.. {
                let mut len = buf.len() as u32;
                let r = unsafe { RegEnumKeyExW(self.0, index, Some(PWSTR(buf.as_mut_ptr())), &mut len, None, None, None, None) };
                if r != ERROR_SUCCESS {
                    break;
                }
                names.push(String::from_utf16_lossy(&buf[..(len as usize).min(buf.len())]));
            }
            names
        }

        /// The string value `value` of the subkey `sub`, if it is one.
        fn string(&self, sub: &str, value: &str) -> Option<String> {
            let (sub, value) = (wide(sub), wide(value));
            let (sub, value) = (PCWSTR(sub.as_ptr()), PCWSTR(value.as_ptr()));
            let mut size = 0u32;
            let r = unsafe { RegGetValueW(self.0, sub, value, RRF_RT_REG_SZ, None, None, Some(&mut size)) };
            if r != ERROR_SUCCESS {
                return None;
            }
            let mut buf = vec![0u16; size as usize / 2 + 1];
            let mut size = (buf.len() * 2) as u32;
            let r = unsafe { RegGetValueW(self.0, sub, value, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut size)) };
            (r == ERROR_SUCCESS).then(|| from_wide(&buf))
        }

        /// The data of every string value, in registry order.
        fn string_values(&self) -> Vec<String> {
            let mut out = Vec::new();
            let (mut max_name, mut max_data) = (0u32, 0u32);
            let r = unsafe {
                RegQueryInfoKeyW(self.0, None, None, None, None, None, None, None, Some(&mut max_name), Some(&mut max_data), None, None)
            };
            if r != ERROR_SUCCESS {
                return out;
            }
            let mut name = vec![0u16; max_name as usize + 1];
            let mut data = vec![0u8; max_data as usize + 2];
            for index in 0u32.. {
                let mut name_len = name.len() as u32;
                let mut data_len = data.len() as u32;
                let mut kind = 0u32;
                let r = unsafe {
                    RegEnumValueW(
                        self.0,
                        index,
                        Some(PWSTR(name.as_mut_ptr())),
                        &mut name_len,
                        None,
                        Some(&mut kind),
                        Some(data.as_mut_ptr()),
                        Some(&mut data_len),
                    )
                };
                if r == ERROR_MORE_DATA {
                    continue; // it grew since RegQueryInfoKey; a port name never does
                }
                if r != ERROR_SUCCESS {
                    break;
                }
                if kind == REG_SZ.0 || kind == REG_EXPAND_SZ.0 {
                    let units: Vec<u16> = data[..(data_len as usize).min(data.len())]
                        .chunks_exact(2)
                        .map(|c| u16::from_le_bytes([c[0], c[1]]))
                        .collect();
                    out.push(from_wide(&units));
                }
            }
            out
        }
    }

    impl Drop for Key {
        fn drop(&mut self) {
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_device_without_a_port_is_no_port() {
            // No USB device has vendor id 0000; only the registry is read.
            assert!(usb_port_names(0x0000, 0x0001).is_empty());
            let present = present_ports();
            assert!(present.iter().all(|p| !p.is_empty()), "{present:?}");
            assert_eq!(exchange(&Exchange::new(0x0000, 0x0001, vec![vec![0x02, 0x00, 0x04]])), Err(Failure::NoPort));
        }

        #[test]
        #[ignore]
        fn temp_print_registry() {
            eprintln!("present: {:?}", present_ports());
            let usb = Key::open(HKEY_LOCAL_MACHINE, ENUM_USB).unwrap();
            let keys = usb.subkeys();
            eprintln!("{} usb keys, first {:?}", keys.len(), &keys[..keys.len().min(5)]);
            for name in keys.iter().filter(|k| is_device_key(k, 0x3554, 0xf58a)) {
                let device = Key::open(usb.0, name).unwrap();
                for instance in device.subkeys() {
                    let p = device.string(&format!(r"{instance}\Device Parameters"), "SymbolicName");
                    eprintln!("{name}\\{instance}: SymbolicName {p:?}");
                }
            }
            eprintln!("vxe ports: {:?}", usb_port_names(0x3554, 0xf58a));
        }

        #[test]
        fn names_that_are_not_com_ports_are_refused_before_opening() {
            assert_eq!(Port::open(r"\\.\COM1", 9600, false).err(), Some(Failure::Failed));
            assert_eq!(Port::open("LPT1", 9600, false).err(), Some(Failure::Busy));
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;

    /// Without Windows powershell.exe never started, which the drivers read as not answering.
    pub fn exchange(_x: &Exchange) -> Result<Vec<Vec<u8>>, Failure> {
        Err(Failure::Failed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_become_whole_frames() {
        assert_eq!(frame(&[0x02, 0x00, 0x04], 64).len(), 64);
        assert_eq!(&frame(&[0x02, 0x00, 0x04], 64)[..4], &[0x02, 0x00, 0x04, 0x00]);
        assert_eq!(frame(&[1, 2, 3, 4], 2), vec![1, 2]);
        let kraken = frame(&[0x01, 0xf3, 0xff, 0x18, 0x02, 0x20, 0x24], 28);
        assert_eq!(kraken.len(), 28);
        assert!(kraken[7..].iter().all(|&b| b == 0));
    }

    #[test]
    fn a_64_byte_frame_echoing_the_request_completes_it() {
        let request = frame(&[0x02, 0x00, 0x03], 64);
        let reply = |cmd: u8, sub: u8| {
            let mut f = vec![0u8; 64];
            f[0] = 0x5a; // the lead byte isn't checked
            f[1] = cmd;
            f[2] = sub;
            f
        };
        assert!(!reply_complete(&[], &request, &[], 64));
        assert!(!reply_complete(&reply(0x00, 0x03)[..63], &request, &[], 64), "not a whole frame yet");
        assert!(reply_complete(&reply(0x00, 0x03), &request, &[], 64));
        assert!(!reply_complete(&reply(0x00, 0x04), &request, &[], 64));
        let both = [reply(0x11, 0x01), reply(0x00, 0x03)].concat();
        assert!(reply_complete(&both, &request, &[], 64));
        // frames are counted from the start: one byte off, it isn't seen
        let shifted = [vec![0u8], reply(0x00, 0x03)].concat();
        assert!(!reply_complete(&shifted, &request, &[], 64));
    }

    #[test]
    fn a_prefixed_reply_completes_once_whole() {
        let prefix = [0x04, 0x0e, 0x1c, 0x01, 0xf3, 0xff, 0x00, 0x02, 0x20, 0x24];
        let request = frame(&[0x01, 0xf3, 0xff, 0x18, 0x02, 0x20, 0x24], 28);
        let mut reply = prefix.to_vec();
        reply.resize(31, 0);
        assert!(reply_complete(&reply, &request, &prefix, 31));
        assert!(!reply_complete(&reply[..30], &request, &prefix, 31), "cut off");
        // anywhere in what came, e.g. after an unrelated event
        let late = [vec![0x04, 0xff, 0x01, 0xe8], reply.clone()].concat();
        assert!(reply_complete(&late, &request, &prefix, 31));
        // the prefix near the end with no room for the rest of the reply doesn't count
        let early = [vec![0u8; 25], prefix.to_vec()].concat();
        assert!(!reply_complete(&early, &request, &prefix, 31));
    }

    #[test]
    fn device_keys_and_ports() {
        assert!(is_device_key("VID_373B&PID_11CB", 0x373b, 0x11cb));
        assert!(is_device_key("VID_373B&PID_11CB&MI_02", 0x373b, 0x11cb));
        assert!(is_device_key("vid_1532&pid_052c&mi_04", 0x1532, 0x052c));
        assert!(!is_device_key("VID_373B&PID_11CA", 0x373b, 0x11cb));
        assert!(!is_device_key("VID_373B", 0x373b, 0x11cb));
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(choose_port(&s(&["COM7", "COM5"]), &s(&["COM1", "COM5", "COM7"])), Some("COM7".into()));
        assert_eq!(choose_port(&s(&["COM7", "COM5"]), &s(&["COM1", "com5"])), Some("COM5".into()));
        assert_eq!(choose_port(&s(&["COM7"]), &s(&["COM1"])), None);
        assert_eq!(choose_port(&[], &s(&["COM1"])), None);
    }

    #[test]
    fn dcb_flags_as_dotnet_sets_them() {
        // everything set, RTS in handshake mode: what InitializeDCB leaves
        let all = 0xffff_ffff;
        let b = init_dcb_bits(all);
        assert_eq!(get_dcb_flag(b, F_BINARY), 1);
        for f in [F_PARITY, F_OUTX_CTS_FLOW, F_OUTX_DSR_FLOW, F_DSR_SENSITIVITY, F_OUTX, F_INX, F_ERROR_CHAR, F_NULL, F_ABORT_ON_ERROR] {
            assert_eq!(get_dcb_flag(b, f), 0, "flag {f}");
        }
        assert_eq!(get_dcb_flag(b, F_DTR_CONTROL), DTR_CONTROL_DISABLE);
        assert_eq!(get_dcb_flag(b, F_RTS_CONTROL), 3, "RTS toggle mode is left alone");
        assert_eq!(b & (1 << 7), 1 << 7, "fTXContinueOnXoff keeps its value");
        assert_eq!(b >> 15, all >> 15, "the reserved bits keep theirs");
        let handshake = set_dcb_flag(0, F_RTS_CONTROL, RTS_CONTROL_HANDSHAKE);
        assert_eq!(get_dcb_flag(init_dcb_bits(handshake), F_RTS_CONTROL), RTS_CONTROL_DISABLE);
        let enabled = set_dcb_flag(0, F_RTS_CONTROL, RTS_CONTROL_ENABLE);
        assert_eq!(get_dcb_flag(init_dcb_bits(enabled), F_RTS_CONTROL), RTS_CONTROL_ENABLE);
        assert_eq!(init_dcb_bits(0), 1, "only fBinary");
        assert_eq!(set_dcb_flag(0, F_DTR_CONTROL, DTR_CONTROL_ENABLE), 0x10);
        assert_eq!(set_dcb_flag(0x30, F_DTR_CONTROL, DTR_CONTROL_ENABLE), 0x10);
        assert_eq!(set_dcb_flag(0, F_RTS_CONTROL, RTS_CONTROL_ENABLE), 0x1000);
    }
}
