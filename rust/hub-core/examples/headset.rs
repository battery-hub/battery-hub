//! Console check of the MCHOSE V9 Turbo+ headset reader: runs it for a while and prints what it
//! says, with the time since the start.
//!   cargo run -p hub-core --example headset            20 seconds
//!   cargo run -p hub-core --example headset -- 90      90 seconds
//!
//! The reader looks for the dongle (3837:600a) by itself, asks the headset for its battery on the
//! 0xFF90 collection at once and then every minute, and says "off" after two questions in a row go
//! unanswered (about 11 s with the headset switched off).

use std::time::{Duration, Instant};

use hub_core::drivers::mchose::{spawn_reader, HeadsetEvent};

fn main() {
    let seconds: u64 = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(20);
    println!("Listening to the MCHOSE V9 Turbo+ reader for {seconds} s...");
    let start = Instant::now();
    let reader = spawn_reader(move |event| {
        let t = start.elapsed().as_secs_f64();
        match event {
            HeadsetEvent::Ready => println!("{t:6.2} s  ready"),
            HeadsetEvent::Battery { capacity, charging, full } => println!(
                "{t:6.2} s  battery {capacity}%{}{}",
                if charging { ", charging" } else { "" },
                if full { ", full" } else { "" }
            ),
            HeadsetEvent::Status(state) => println!("{t:6.2} s  status: {state}"),
        }
    });
    std::thread::sleep(Duration::from_secs(seconds));
    println!("{:6.2} s  still running: {}", start.elapsed().as_secs_f64(), reader.is_running());
    let asked = Instant::now();
    reader.stop();
    println!("stopped in {} ms, still running: {}", asked.elapsed().as_millis(), reader.is_running());
}
