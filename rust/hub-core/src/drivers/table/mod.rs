//! Devices with a simple request/response battery protocol, described as data: the port of
//! src/main/hid/drivers/table.js (`DEVICES`, `find`). The engine that runs these entries is
//! drivers/tabled.rs (tabled.js).
//!
//! Layout (this split exists so the table can be ported in parallel without conflicts):
//! - `mod.rs` (this file): the data model shared by everything below, `find`, `devices()`.
//! - `helpers.rs`: table.js lines 1-470 (OFFLINE, evisionPower, hidppVoltageStep, bragiStep, ...).
//! - `devices1.rs` .. `devices4.rs`: the `DEVICES` entries, in table.js order, split in four
//!   consecutive runs. `devices()` concatenates them in that order; order matters because
//!   `find` returns the first match (entries with a `product` pattern come before same-id ones).
//!
//! JS -> Rust mapping of an entry:
//!   { name, family?, kind, vendorId, productIds, product?: RegExp, wired?, channel?, steps,
//!     fallbackSteps?, fallbackOnRefusal?, wake? }
//! A step's `parse(frame, productId, reading)` returns null (keep waiting), {} or fields to merge
//! into the reading, or OFFLINE ({ offline: true }). Here it returns `Option<Part>`.

use std::collections::HashMap;

use regex::Regex;

use crate::LogicalDevice;

pub mod helpers;
mod devices1;
mod devices2;
mod devices3;
mod devices4;

/// What the JS parse returned: `{ offline: true }`, or fields to merge (`{}` = `Fields::default()`).
#[derive(Debug, Clone, PartialEq)]
pub enum Part {
    Offline,
    Fields(Fields),
}

/// Fields a step adds to the reading (JS `Object.assign(reading, part)`). `None` = key absent.
/// Keys starting with `_` (values passed from one step to the next, e.g. `_nuphyMode`) go in
/// `scratch`; they are not part of the final reading.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Fields {
    pub capacity: Option<u8>,
    pub charging: Option<bool>,
    pub voltage_mv: Option<u32>,
    pub scratch: Vec<(&'static str, i64)>,
}

impl Fields {
    pub fn level(capacity: u8) -> Self {
        Fields { capacity: Some(capacity), ..Default::default() }
    }
    pub fn new(capacity: u8, charging: bool) -> Self {
        Fields { capacity: Some(capacity), charging: Some(charging), ..Default::default() }
    }
}

/// The reading so far, as steps build it up (JS `reading`, which starts as `{ charging: null }`).
/// Passed to dynamic requests and to parsers.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Partial {
    pub capacity: Option<u8>,
    pub charging: Option<bool>,
    pub voltage_mv: Option<u32>,
    pub scratch: HashMap<&'static str, i64>,
}

impl Partial {
    /// JS `Object.assign(reading, part)` for the known keys.
    pub fn merge(&mut self, f: &Fields) {
        if f.capacity.is_some() {
            self.capacity = f.capacity;
        }
        if f.charging.is_some() {
            self.charging = f.charging;
        }
        if f.voltage_mv.is_some() {
            self.voltage_mv = f.voltage_mv;
        }
        for (k, v) in &f.scratch {
            self.scratch.insert(k, *v);
        }
    }
}

/// `parse(frame, productId, reading)`.
pub type ParseFn = Box<dyn Fn(&[u8], u16, &Partial) -> Option<Part> + Send + Sync>;
/// A request built fresh for each call (JS `request: (reading) => [...]`, e.g. a sequence number).
pub type RequestFn = Box<dyn Fn(&Partial) -> Vec<u8> + Send + Sync>;

pub enum Request {
    /// No request (a feature read that only reads).
    None,
    Bytes(Vec<u8>),
    Dynamic(RequestFn),
}

/// How a step talks to the device (JS `via`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Via {
    /// Default: write the request as an output report, read input reports.
    #[default]
    Exchange,
    /// `via: 'feature'`: send the request (if any) as a feature report, then read feature report
    /// `report_id` up to `tries` times, `wait` ms apart.
    Feature,
    /// `via: 'feature-input'`: send the request as a feature report, then read input reports.
    FeatureInput,
}

pub struct Step {
    pub request: Request,
    pub parse: ParseFn,
    pub via: Via,
    /// `noReply: true`: write the request and wait `wait` ms; nothing is read.
    pub no_reply: bool,
    /// Feature report id to read (`via: 'feature'`).
    pub report_id: u8,
    /// `reportIds`: report ids to put in the request's first byte, tried in turn while Windows
    /// refuses the write.
    pub report_ids: Option<Vec<u8>>,
    /// Feature read length (`length`, default 0; the engine reads at least 65).
    pub length: usize,
    /// `wait` in ms (default 50).
    pub wait_ms: Option<u64>,
    /// `tries` (default 4).
    pub tries: Option<u32>,
    /// `timeoutMs` (default 1500).
    pub timeout_ms: Option<u64>,
}

impl Step {
    /// A default (exchange) step with a fixed request.
    pub fn new(request: Vec<u8>, parse: impl Fn(&[u8], u16, &Partial) -> Option<Part> + Send + Sync + 'static) -> Self {
        Step {
            request: Request::Bytes(request),
            parse: Box::new(parse),
            via: Via::Exchange,
            no_reply: false,
            report_id: 0,
            report_ids: None,
            length: 0,
            wait_ms: None,
            tries: None,
            timeout_ms: None,
        }
    }
}

/// `usage` in a channel rule: absent (any), `null` (a collection with no usage), or a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UsageRule {
    #[default]
    Any,
    /// JS `usage: null`: a collection Windows gives no usage for (usage 0 here).
    Absent,
    Is(u16),
}

/// One channel rule: `{ usagePage?, usage?, interface?, path?: RegExp }`.
#[derive(Debug, Clone, Default)]
pub struct Rule {
    pub usage_page: Option<u16>,
    pub usage: UsageRule,
    pub interface: Option<i32>,
    /// A pattern for the Windows device path (its "mi_03&col03" part).
    pub path: Option<Regex>,
}

/// `wake`: a request a silent receiver needs before it answers, sent to its own collection.
pub struct Wake {
    pub channel: Vec<Rule>,
    pub request: Vec<u8>,
    /// `waitMs` (default 200).
    pub wait_ms: Option<u64>,
}

pub struct Entry {
    pub name: String,
    /// `family`: pairs a "(cable)" entry with its wireless one (see cable.js).
    pub family: Option<String>,
    /// "mouse", "keyboard", "headset" or "controller"; also the start of "<kind> is off".
    pub kind: &'static str,
    pub vendor_id: u16,
    pub product_ids: Vec<u16>,
    /// `product`: a pattern for the HID product string (JS RegExp; write `(?i)` for `/.../i`).
    pub product: Option<Regex>,
    /// Reached over its cable: silence does not mean off.
    pub wired: bool,
    /// `channel`: a rule or a list of rules, tried rule by rule. `None` = every collection with
    /// usage page >= 0xFF00.
    pub channel: Option<Vec<Rule>>,
    pub steps: Vec<Step>,
    pub fallback_steps: Option<Vec<Step>>,
    pub fallback_on_refusal: bool,
    pub wake: Option<Wake>,
}

static DEVICES: std::sync::LazyLock<Vec<Entry>> = std::sync::LazyLock::new(|| {
    let mut all = devices1::entries();
    all.extend(devices2::entries());
    all.extend(devices3::entries());
    all.extend(devices4::entries());
    all
});

/// table.js `DEVICES`.
pub fn devices() -> &'static [Entry] {
    &DEVICES
}

/// table.js `find(logicalDevice)`: the first entry with this vendor and product id whose
/// `product` pattern (if any) matches the HID product string.
pub fn find(device: &LogicalDevice) -> Option<&'static Entry> {
    devices().iter().find(|e| {
        e.vendor_id == device.vendor_id
            && e.product_ids.contains(&device.product_id)
            && e.product.as_ref().is_none_or(|re| re.is_match(&device.product))
    })
}
