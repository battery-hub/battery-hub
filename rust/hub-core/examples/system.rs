//! Console check of the batteries read through Windows rather than HID: one device-manager and
//! XInput scan, one Bluetooth LE Battery Service read, then a few seconds of HID arrival/removal
//! notifications.
//!   cargo run -p hub-core --example system                       scan, LE read, 5 s of USB notices
//!   cargo run -p hub-core --example system -- --all              LE read of devices Windows has a level for too
//!   cargo run -p hub-core --example system -- --only D228599C0140   LE read of just these MACs
//!   cargo run -p hub-core --example system -- --watch 30         watch USB notices for 30 s

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use hub_core::system::{read_ble, read_windows, Found, SystemBatteries, UsbWatch};

fn print(list: &[Found]) {
    if list.is_empty() {
        println!("  (none)");
    }
    for d in list {
        println!(
            "  {:<70} {:<28} {:>3}%  {}  [{}]{}",
            d.id,
            d.name,
            d.capacity,
            if d.connected { "connected" } else { "not connected" },
            d.kind,
            d.device_type.as_deref().map(|t| format!(" type: {t}")).unwrap_or_default()
        );
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let all = args.iter().any(|a| a == "--all");
    let only: Option<Vec<String>> = args
        .iter()
        .position(|a| a == "--only")
        .and_then(|i| args.get(i + 1))
        .map(|list| list.split(',').map(str::to_string).collect());
    let watch_s: u64 = args
        .iter()
        .position(|a| a == "--watch")
        .and_then(|i| args.get(i + 1))
        .and_then(|s| s.parse().ok())
        .unwrap_or(5);

    let started = Instant::now();
    let windows = read_windows();
    println!("Windows scan (cfgmgr32 + XInput), {} ms:", started.elapsed().as_millis());
    print(&windows);

    let started = Instant::now();
    let ble = read_ble(only.as_deref(), all);
    println!("\nBluetooth LE Battery Service read, {} ms:", started.elapsed().as_millis());
    print(&ble);

    let system = SystemBatteries::new();
    match system.self_test() {
        Ok(n) => println!("\nSelf test: ok, {n} level(s) from Windows"),
        Err(e) => println!("\nSelf test failed: {e}"),
    }

    let changes = Arc::new(AtomicU32::new(0));
    let counted = changes.clone();
    let watch = UsbWatch::start(move || {
        let n = counted.fetch_add(1, Ordering::SeqCst) + 1;
        println!("  USB change #{n} (settled)");
    });
    println!(
        "\nUSB notifications {} for {watch_s} s (plug or unplug a HID device)...",
        if watch.is_active() { "registered" } else { "NOT registered" }
    );
    std::thread::sleep(Duration::from_secs(watch_s));
    watch.stop();
    println!("{} settled change(s).", changes.load(Ordering::SeqCst));
}
