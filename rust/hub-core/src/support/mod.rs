//! Support: the check behind Settings > Help ("Check for problems"), the device report, the
//! "It works" report, the install-file check and sending reports without a GitHub account.
//! Ports of src/main/diagnostics.js, src/main/package-check.js and src/main/relay.js
//! (upgrade-electron 8edc981).
//!
//! - [`diagnostics`]: the checks, the verdict, the reports and the GitHub links they fill in.
//! - [`package`]: the install's file list and its test.
//! - [`relay`]: reports for people without a GitHub account (off until its address is set, as in
//!   the Electron app).
//! - [`http`]: the requests to GitHub and the relay, through WinHTTP.
//! - [`js`]: the JavaScript conversions the ported code relies on (also for the window's
//!   command arguments, which main.js converted with `Number(x)` and `String(x)`).
//!
//! Nothing here sends anything by itself: the checks only read (GitHub's latest release and its
//! issue search), and a report only becomes an issue when the person submits it on GitHub, or
//! sends it through the relay.

pub mod diagnostics;
pub mod http;
pub mod js;
pub mod package;
pub mod relay;
mod sha256;

pub use diagnostics::{device_report, run_checks, works_report, Deps, LiveChannel, System};
pub use package::write_manifest;
