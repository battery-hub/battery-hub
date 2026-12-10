//! The real sources the poller is given: Windows batteries (system-batteries.js) and the
//! MCHOSE V9 Turbo+ listener (monitor.js), as [`WindowsSource`] and [`HeadsetSource`].

use std::collections::HashMap;
use std::sync::mpsc::Sender;

use crate::drivers::mchose::{spawn_reader, HeadsetEvent, ReaderHandle};
use crate::poller::{Command, HeadsetMsg, HeadsetSource, WinDevice, WindowsSource};
use crate::system::{Found, SystemBatteries};

fn win_device(f: Found) -> WinDevice {
    WinDevice { id: f.id, name: f.name, kind: f.kind, capacity: Some(f.capacity), connected: f.connected, device_type: f.device_type, charging: f.charging }
}

/// system-batteries.js through the process-wide [`SystemBatteries`].
pub struct SystemWindows;

impl WindowsSource for SystemWindows {
    fn has_scanned(&self) -> bool {
        SystemBatteries::global().has_scanned()
    }
    fn scan(&self) {
        SystemBatteries::global().scan();
    }
    fn list(&self) -> Vec<WinDevice> {
        SystemBatteries::global().list().into_iter().map(win_device).collect()
    }
    fn get(&self, id: &str) -> Option<WinDevice> {
        SystemBatteries::global().get(id).map(win_device)
    }
    fn start_watching(&self, ble_macs: Vec<String>) {
        SystemBatteries::global().start_watching(ble_macs);
    }
    fn stop_watching(&self) {
        SystemBatteries::global().stop_watching();
    }
}

/// monitor.js: one MCHOSE reader thread per card, its events passed to the poller as
/// [`Command::Headset`] the way monitor.js called onReading / onStatus. The Python launcher
/// fallbacks (and "python-missing") are gone: the reader is part of the app now.
#[derive(Default)]
pub struct MchoseHeadsets {
    active: HashMap<String, ReaderHandle>,
}

/// One reader event as the poller's message; `None` for "ready", which monitor.js only noted.
pub fn headset_msg(event: HeadsetEvent) -> Option<HeadsetMsg> {
    match event {
        HeadsetEvent::Ready => None,
        HeadsetEvent::Battery { capacity, charging, .. } => Some(HeadsetMsg::Reading { capacity, charging: Some(charging) }),
        HeadsetEvent::Status(state) => Some(HeadsetMsg::Status(state)),
    }
}

impl HeadsetSource for MchoseHeadsets {
    fn is_active(&self, id: &str) -> bool {
        // A reader that ended ("unavailable") no longer counts, like monitor.js's exit handler.
        self.active.get(id).is_some_and(ReaderHandle::is_running)
    }

    fn start(&mut self, id: &str, events: Sender<Command>) {
        if self.is_active(id) {
            return;
        }
        if let Some(old) = self.active.remove(id) {
            old.stop();
        }
        let card = id.to_string();
        let reader = spawn_reader(move |event| {
            if let Some(msg) = headset_msg(event) {
                let _ = events.send(Command::Headset { id: card.clone(), msg });
            }
        });
        self.active.insert(id.to_string(), reader);
    }

    fn stop_all(&mut self) {
        for (_, reader) in self.active.drain() {
            reader.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reader_events_become_poller_messages_like_monitor_js() {
        assert_eq!(headset_msg(HeadsetEvent::Ready), None);
        assert_eq!(
            headset_msg(HeadsetEvent::Battery { capacity: 95, charging: false, full: false }),
            Some(HeadsetMsg::Reading { capacity: 95, charging: Some(false) })
        );
        assert_eq!(
            headset_msg(HeadsetEvent::Battery { capacity: 100, charging: false, full: true }),
            Some(HeadsetMsg::Reading { capacity: 100, charging: Some(false) })
        );
        assert_eq!(headset_msg(HeadsetEvent::Status("off".into())), Some(HeadsetMsg::Status("off".into())));
    }
}
