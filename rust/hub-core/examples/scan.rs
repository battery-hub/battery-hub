//! Console check without the tray: lists HID devices and reads the supported ones once.
//!   cargo run -p hub-core --example scan            supported devices and their battery
//!   cargo run -p hub-core --example scan -- --all   every HID collection too, with its driver

use hub_core::{drivers, Hid, Monitor, Status};

fn main() {
    if std::env::args().any(|a| a == "--all") {
        let mut hid = Hid::new().expect("HID");
        for d in hid.list().expect("list") {
            let driver = drivers::detect(&d).map(|x| x.id()).unwrap_or("-");
            println!("{:04x}:{:04x} {} ({}) [{driver}]", d.vendor_id, d.product_id, d.product, d.manufacturer);
            for c in &d.channels {
                println!("    {:04x}:{:04x} if{} {}", c.usage_page, c.usage, c.interface, c.path_str());
            }
        }
        println!();
    }
    let mut monitor = Monitor::new().expect("HID");
    let started = std::time::Instant::now();
    let states = monitor.poll();
    if states.is_empty() {
        println!("No supported device found.");
    }
    for s in states {
        let status = match &s.status {
            Status::Live(r) => format!(
                "{}%{}{}",
                r.capacity,
                match r.charging {
                    Some(true) => ", charging",
                    Some(false) => "",
                    None => ", charging unknown",
                },
                r.voltage_mv.map(|v| format!(", {v} mV")).unwrap_or_default()
            ),
            Status::Off(m) => format!("away ({m})"),
            Status::Gone => "not connected".into(),
            Status::Error(m) => format!("error: {m}"),
        };
        println!("{:<40} [{}] {}", s.name, s.driver, status);
    }
    println!("(poll took {} ms)", started.elapsed().as_millis());
}
