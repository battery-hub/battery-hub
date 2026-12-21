//! Where the engine's messages go. The app points this at battery-hub.log ([`set_sink`]); without
//! that (tests, the examples) errors go to stderr.

use std::sync::OnceLock;

/// `(tag, message)`: "INFO" or "ERROR".
type Sink = fn(&str, &str);

static SINK: OnceLock<Sink> = OnceLock::new();

pub fn set_sink(sink: Sink) {
    let _ = SINK.set(sink);
}

pub fn info(msg: &str) {
    if let Some(sink) = SINK.get() {
        sink("INFO", msg);
    }
}

pub fn error(msg: &str) {
    match SINK.get() {
        Some(sink) => sink("ERROR", msg),
        None => eprintln!("{msg}"),
    }
}
