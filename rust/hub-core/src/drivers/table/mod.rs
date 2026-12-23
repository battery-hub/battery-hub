//! Devices with a simple request/response battery protocol, described as data: the port of
//! src/main/hid/drivers/table.js (`DEVICES`, `find`). The engine that runs these entries is
//! drivers/tabled.rs (tabled.js).
//!
//! Layout (this split exists so the table can be ported in parallel without conflicts):
//! - `mod.rs` (this file): the data model shared by everything below, `find`, `devices()`.
//! - `helpers.rs`: table.js lines 1-470 (OFFLINE, evisionPower, hidppVoltageStep, bragiStep, ...).
//!   Its top has the guide for writing entries.
//! - `table_more.rs`, `table_audio.rs`: table-more.js and table-audio.js, the last entries of `DEVICES`.
//! - `devices1.rs` .. `devices4.rs`: the `DEVICES` entries, in table.js order, split in four
//!   consecutive runs. `devices()` concatenates them in that order; order matters because
//!   `find` returns the first match (entries with a `product` pattern come before same-id ones).
//!
//! JS -> Rust mapping of an entry:
//!   { name, family?, kind, vendorId, productIds, product?: RegExp, wired?, channel?, steps,
//!     fallbackSteps?, fallbackOnRefusal?, wake? }
//! A step's `parse(frame, productId, reading)` returns null (keep waiting), {} or fields to merge
//! into the reading, or OFFLINE ({ offline: true }). Here it returns `Option<Part>`.
//!
//! Besides the types, this file has small builders (`Entry::new`, `Step::feature`, `Rule::page`,
//! `Part::new`, `re`, ...) so an entry reads close to its JS object; see helpers.rs.

use std::collections::HashMap;

use regex::Regex;

use crate::LogicalDevice;

pub mod helpers;
mod devices1;
mod devices2;
mod devices3;
mod devices4;
mod table_audio;
mod table_more;

/// What the JS parse returned: `{ offline: true }`, or fields to merge (`{}` = `Fields::default()`),
/// or `Fail` for a parse that threw: the answer is understood and the read fails with that message
/// (tabled.js lets the error out of the exchange at once).
#[derive(Debug, Clone, PartialEq)]
pub enum Part {
    Offline,
    Fields(Fields),
    Fail(String),
}

impl Part {
    /// JS `{}`: the answer is there and adds nothing (a link check that passed).
    pub fn empty() -> Self {
        Part::Fields(Fields::default())
    }

    /// JS `{ capacity }`.
    pub fn level(capacity: u8) -> Self {
        Part::Fields(Fields::level(capacity))
    }

    /// JS `{ capacity, charging }`.
    pub fn new(capacity: u8, charging: bool) -> Self {
        Part::Fields(Fields::new(capacity, charging))
    }

    /// JS `{ charging }`.
    pub fn charging(charging: bool) -> Self {
        Part::Fields(Fields::charging(charging))
    }

    /// JS `part.offline`.
    pub fn is_offline(&self) -> bool {
        matches!(self, Part::Offline)
    }

    /// JS `throw new Error(message)` inside a parse.
    pub fn fail(message: impl Into<String>) -> Self {
        Part::Fail(message.into())
    }

    /// The fields, or `None` for `Offline` and `Fail`.
    pub fn fields(&self) -> Option<&Fields> {
        match self {
            Part::Offline | Part::Fail(_) => None,
            Part::Fields(f) => Some(f),
        }
    }
}

impl From<Fields> for Part {
    fn from(f: Fields) -> Self {
        Part::Fields(f)
    }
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
    /// Noted, not the answer: the step merges these fields into the reading its parser sees and keeps
    /// listening (JS: a parser that writes `reading._x` and returns null).
    pub keep_listening: bool,
}

impl Fields {
    /// JS `reading._key = value; return null`: remembered for the step's next frames, which it keeps
    /// reading.
    pub fn note(key: &'static str, value: i64) -> Self {
        Fields { scratch: vec![(key, value)], keep_listening: true, ..Default::default() }
    }
    pub fn level(capacity: u8) -> Self {
        Fields { capacity: Some(capacity), ..Default::default() }
    }
    pub fn new(capacity: u8, charging: bool) -> Self {
        Fields { capacity: Some(capacity), charging: Some(charging), ..Default::default() }
    }
    /// JS `{ charging }`.
    pub fn charging(charging: bool) -> Self {
        Fields { charging: Some(charging), ..Default::default() }
    }
    /// Adds `voltageMv`.
    pub fn with_voltage(mut self, mv: u32) -> Self {
        self.voltage_mv = Some(mv);
        self
    }
    /// Adds a `_` key for the next steps (JS `{ _nuphyMode: 1 }`); keep the JS key text.
    pub fn with_scratch(mut self, key: &'static str, value: i64) -> Self {
        self.scratch.push((key, value));
        self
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

    /// JS `reading._key` (`None` when a step never set it).
    pub fn scratch_value(&self, key: &str) -> Option<i64> {
        self.scratch.get(key).copied()
    }
}

/// `parse(frame, productId, reading)`.
pub type ParseFn = Box<dyn Fn(&[u8], u16, &Partial) -> Option<Part> + Send + Sync>;
/// A request built fresh for each call (JS `request: (reading) => [...]`, e.g. a sequence number).
pub type RequestFn = Box<dyn Fn(&Partial) -> Vec<u8> + Send + Sync>;
/// A request function that may return `None` (JS `null`): the step is skipped, as one the earlier
/// steps made needless.
pub type SkippableFn = Box<dyn Fn(&Partial) -> Option<Vec<u8>> + Send + Sync>;

#[derive(Default)]
pub enum Request {
    /// No request (a feature read that only reads).
    #[default]
    None,
    Bytes(Vec<u8>),
    Dynamic(RequestFn),
    Skippable(SkippableFn),
}

impl Request {
    /// tabled.js runStep `if (request === null) return {}`: a request function said to skip.
    pub fn skips(&self, reading: &Partial) -> bool {
        matches!(self, Request::Skippable(make) if make(reading).is_none())
    }

    /// What tabled.js runStep sends: `typeof step.request === 'function' ? step.request(reading)
    /// : step.request` (`None` for no request).
    pub fn build(&self, reading: &Partial) -> Option<Vec<u8>> {
        match self {
            Request::None => None,
            Request::Bytes(bytes) => Some(bytes.clone()),
            Request::Dynamic(make) => Some(make(reading)),
            Request::Skippable(make) => make(reading),
        }
    }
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
    /// `via: 'listen'`: ask nothing: the newest report the device sent by itself since the last read,
    /// else one that comes within `timeout_ms`.
    Listen,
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
    /// `againMs`: ask again that often while waiting, for a device that misses most questions.
    pub again_ms: Option<u64>,
    /// `optional: true`: the step may stay unanswered or be refused; what the other steps read still
    /// counts, and an "off" it answers after the level is known doesn't undo that level.
    pub optional: bool,
    /// `silentIsOff: true`: no answer means the device is off, so no other collection is asked for it.
    pub silent_is_off: bool,
    /// A `_` key an earlier step may have left: the device is off, said only now (JS: a request function that
    /// throws "<kind> is off").
    pub off_if: Option<&'static str>,
}

impl Default for Step {
    /// An exchange step with no request and a parser that never accepts (JS `parse: () => null`),
    /// every option at its JS default: the base for `Step { .., ..Step::default() }`.
    fn default() -> Self {
        Step {
            request: Request::None,
            parse: Box::new(|_, _, _| None),
            via: Via::Exchange,
            no_reply: false,
            report_id: 0,
            report_ids: None,
            length: 0,
            wait_ms: None,
            tries: None,
            timeout_ms: None,
            again_ms: None,
            optional: false,
            silent_is_off: false,
            off_if: None,
        }
    }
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
            again_ms: None,
            optional: false,
            silent_is_off: false,
            off_if: None,
        }
    }

    /// An exchange step whose request is made fresh for each read from the reading so far
    /// (JS `request: (reading) => [...]`).
    pub fn dynamic(
        request: impl Fn(&Partial) -> Vec<u8> + Send + Sync + 'static,
        parse: impl Fn(&[u8], u16, &Partial) -> Option<Part> + Send + Sync + 'static,
    ) -> Self {
        Step { request: Request::Dynamic(Box::new(request)), parse: Box::new(parse), ..Step::default() }
    }

    /// An exchange step whose request function may return `None` to skip the step (JS
    /// `request: (reading) => (... ? [...] : null)`).
    pub fn skippable(
        request: impl Fn(&Partial) -> Option<Vec<u8>> + Send + Sync + 'static,
        parse: impl Fn(&[u8], u16, &Partial) -> Option<Part> + Send + Sync + 'static,
    ) -> Self {
        Step { request: Request::Skippable(Box::new(request)), parse: Box::new(parse), ..Step::default() }
    }

    /// `{ via: 'feature', reportId, length, parse }` with no request: only reads feature report
    /// `report_id`. Add `.with_request(..)` for a feature step that sends first.
    pub fn feature(report_id: u8, length: usize, parse: impl Fn(&[u8], u16, &Partial) -> Option<Part> + Send + Sync + 'static) -> Self {
        Step { via: Via::Feature, report_id, length, parse: Box::new(parse), ..Step::default() }
    }

    /// `{ noReply: true, wait, request, parse: () => null }`: a setup frame, nothing to read.
    pub fn no_reply(request: Vec<u8>, wait_ms: u64) -> Self {
        Step { request: Request::Bytes(request), no_reply: true, wait_ms: Some(wait_ms), ..Step::default() }
    }

    /// `{ via: 'listen', parse }`: a device that only sends its level by itself.
    pub fn listen(parse: impl Fn(&[u8], u16, &Partial) -> Option<Part> + Send + Sync + 'static) -> Self {
        Step { via: Via::Listen, parse: Box::new(parse), ..Step::default() }
    }

    /// Sets a fixed `request`.
    pub fn with_request(mut self, request: Vec<u8>) -> Self {
        self.request = Request::Bytes(request);
        self
    }

    /// Sets `via`.
    pub fn with_via(mut self, via: Via) -> Self {
        self.via = via;
        self
    }

    /// Sets `wait` (ms).
    pub fn with_wait(mut self, wait_ms: u64) -> Self {
        self.wait_ms = Some(wait_ms);
        self
    }

    /// Sets `tries`.
    pub fn with_tries(mut self, tries: u32) -> Self {
        self.tries = Some(tries);
        self
    }

    /// Sets `timeoutMs`.
    pub fn with_timeout(mut self, timeout_ms: u64) -> Self {
        self.timeout_ms = Some(timeout_ms);
        self
    }

    /// Sets `againMs`.
    pub fn with_again(mut self, again_ms: u64) -> Self {
        self.again_ms = Some(again_ms);
        self
    }

    /// `silentIsOff: true`.
    pub fn silent_is_off(mut self) -> Self {
        self.silent_is_off = true;
        self
    }

    /// `optional: true`.
    pub fn optional(mut self) -> Self {
        self.optional = true;
        self
    }

    /// Sets `length` (feature reads).
    pub fn with_length(mut self, length: usize) -> Self {
        self.length = length;
        self
    }

    /// Sets `reportId` (feature reads).
    pub fn with_report_id(mut self, report_id: u8) -> Self {
        self.report_id = report_id;
        self
    }

    /// Sets `reportIds`.
    pub fn with_report_ids(mut self, report_ids: Vec<u8>) -> Self {
        self.report_ids = Some(report_ids);
        self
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

impl Rule {
    /// `{}`: every collection.
    pub fn any() -> Self {
        Rule::default()
    }

    /// `{ usagePage }`.
    pub fn page(usage_page: u16) -> Self {
        Rule { usage_page: Some(usage_page), ..Default::default() }
    }

    /// `{ path: /pattern/ }`; write `(?i)` for `/.../i`.
    pub fn path(pattern: &str) -> Self {
        Rule { path: Some(re(pattern)), ..Default::default() }
    }

    /// Adds `usage`.
    pub fn usage(mut self, usage: u16) -> Self {
        self.usage = UsageRule::Is(usage);
        self
    }

    /// Adds `usage: null` (the collection Windows gives no usage for).
    pub fn no_usage(mut self) -> Self {
        self.usage = UsageRule::Absent;
        self
    }

    /// Adds `interface`.
    pub fn interface(mut self, interface: i32) -> Self {
        self.interface = Some(interface);
        self
    }
}

/// `wake`: a request a silent receiver needs before it answers, sent to its own collection.
#[derive(Default)]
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
    /// `manyModels`: a cable id many keyboards share, wired-only ones too (see cable.rs).
    pub many_models: bool,
    /// `channel`: a rule or a list of rules, tried rule by rule. `None` = every collection with
    /// usage page >= 0xFF00.
    pub channel: Option<Vec<Rule>>,
    pub steps: Vec<Step>,
    pub fallback_steps: Option<Vec<Step>>,
    pub fallback_on_refusal: bool,
    /// `stepsOn`: (usage page, steps) for a collection the maker reads another way, in place of `steps`
    /// and `fallback_steps`.
    pub steps_on: Vec<(u16, Vec<Step>)>,
    pub wake: Option<Wake>,
}

impl Default for Entry {
    fn default() -> Self {
        Entry {
            name: String::new(),
            family: None,
            kind: "",
            vendor_id: 0,
            product_ids: Vec::new(),
            product: None,
            wired: false,
            many_models: false,
            channel: None,
            steps: Vec::new(),
            fallback_steps: None,
            fallback_on_refusal: false,
            steps_on: Vec::new(),
            wake: None,
        }
    }
}

impl Entry {
    /// `{ name, kind, vendorId, productIds }` with everything else at its JS default; fill the
    /// rest with struct update syntax: `Entry { steps: vec![..], ..Entry::new(..) }`.
    pub fn new(name: &str, kind: &'static str, vendor_id: u16, product_ids: &[u16]) -> Self {
        Entry { name: name.to_string(), kind, vendor_id, product_ids: product_ids.to_vec(), ..Default::default() }
    }
}

/// A JS RegExp literal as a `Regex`: `/^2\.4G$/i` is `re(r"(?i)^2\.4G$")`. The patterns are
/// fixed in the source, so a bad one is a programming error (the tests build every entry).
pub fn re(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap_or_else(|e| panic!("bad pattern {pattern:?}: {e}"))
}

static DEVICES: std::sync::LazyLock<Vec<Entry>> = std::sync::LazyLock::new(|| {
    let mut all = devices1::entries();
    all.extend(devices2::entries());
    all.extend(devices3::entries());
    all.extend(devices4::entries());
    all.extend(table_more::entries());
    all.extend(table_audio::entries());
    all
});

/// table.js `DEVICES`.
pub fn devices() -> &'static [Entry] {
    &DEVICES
}

/// table.js `find(logicalDevice)`: the first entry with this vendor and product id whose
/// `product` pattern (if any) matches the HID product string.
pub fn find(device: &LogicalDevice) -> Option<&'static Entry> {
    find_in(devices(), device)
}

/// table.js `iconKind(logicalDevice)`: the card's icon type for a device this table reads (issue
/// #499: an AULA F75 dongle named "2.4G ..." got the plug icon); `None` when the entry says nothing
/// the icons know. (upgrade-electron 0e45be5)
pub fn icon_kind(device: &LogicalDevice) -> Option<&'static str> {
    const ICON_KINDS: [&str; 4] = ["mouse", "keyboard", "headset", "controller"];
    find(device).map(|e| e.kind).filter(|k| ICON_KINDS.contains(k))
}

/// The device type a table entry knows, for devices the table reader reads (main.js `tableKindOf`).
pub fn table_kind_of(device: &LogicalDevice) -> Option<&'static str> {
    if crate::drivers::detect(device).is_some_and(|d| d.id() == "tabled") {
        icon_kind(device)
    } else {
        None
    }
}

/// `find` over any list of entries (tests, and the entry runs before they join `DEVICES`).
pub fn find_in<'a>(entries: &'a [Entry], device: &LogicalDevice) -> Option<&'a Entry> {
    entries.iter().find(|e| {
        e.vendor_id == device.vendor_id
            && e.product_ids.contains(&device.product_id)
            && e.product.as_ref().is_none_or(|re| re.is_match(&device.product))
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::device::test_device;

    fn rules_json(rules: &[Rule]) -> serde_json::Value {
        let one = |r: &Rule| {
            let usage = match r.usage {
                UsageRule::Any => json!("any"),
                UsageRule::Absent | UsageRule::Is(0) => json!("none"),
                UsageRule::Is(u) => json!(u),
            };
            json!({ "page": r.usage_page, "usage": usage, "interface": r.interface, "path": r.path.as_ref().map(Regex::as_str) })
        };
        rules.iter().map(one).collect()
    }

    fn steps_json(steps: &[Step]) -> serde_json::Value {
        let one = |s: &Step| {
            let request = match &s.request {
                Request::None => json!(null),
                Request::Bytes(b) => json!(b),
                made => {
                    let (a, b) = (made.build(&Partial::default()), made.build(&Partial::default()));
                    if a != b { json!("changes") } else { a.map_or(json!("skipped"), |a| json!(a)) }
                }
            };
            let via = match s.via {
                Via::Exchange => "exchange",
                Via::Feature => "feature",
                Via::FeatureInput => "feature-input",
                Via::Listen => "listen",
            };
            json!({
                "via": via, "request": request, "noReply": s.no_reply, "reportId": s.report_id, "reportIds": s.report_ids, "length": s.length,
                "wait": s.wait_ms.unwrap_or(50), "tries": s.tries.filter(|t| *t != 0).unwrap_or(4), "timeout": s.timeout_ms.filter(|t| *t != 0).unwrap_or(1500),
                "optional": s.optional, "again": s.again_ms, "silentIsOff": s.silent_is_off,
            })
        };
        steps.iter().map(one).collect()
    }

    /// Every entry says what the Electron app's table says, in the same order: ids, collections,
    /// requests and times (the parsers have tests of their own). electron-table.json is written by
    /// rust/scripts/export-table.js; run it with every port of a table change.
    #[test]
    fn the_table_is_the_electron_apps() {
        let theirs: Vec<serde_json::Value> = serde_json::from_str(include_str!("electron-table.json")).unwrap();
        let mut wrong = Vec::new();
        for (i, (js, e)) in theirs.iter().zip(devices()).enumerate() {
            let ours = json!({
                "name": e.name, "family": e.family, "kind": e.kind, "vendorId": e.vendor_id, "productIds": e.product_ids,
                "product": e.product.as_ref().map(Regex::as_str), "wired": e.wired, "manyModels": e.many_models, "channel": e.channel.as_deref().map(rules_json),
                "steps": steps_json(&e.steps), "fallbackSteps": e.fallback_steps.as_deref().map(steps_json),
                "fallbackOnRefusal": e.fallback_on_refusal,
                "stepsOn": e.steps_on.iter().map(|(page, steps)| json!({ "page": page, "steps": steps_json(steps) })).collect::<Vec<_>>(),
                "wake": e.wake.as_ref().map(|w| json!({ "channel": rules_json(&w.channel), "request": w.request, "wait": w.wait_ms.unwrap_or(200) })),
            });
            for (key, js) in js.as_object().unwrap() {
                if &ours[key] != js {
                    wrong.push(format!("#{i} {}: {key}\n  electron {js}\n  rust     {}", e.name, ours[key]));
                }
            }
        }
        assert!(wrong.is_empty(), "{} differences:\n{}", wrong.len(), wrong.join("\n"));
        assert_eq!(theirs.len(), devices().len());
    }

    fn named(vendor_id: u16, product_id: u16, product: &str) -> LogicalDevice {
        test_device(vendor_id, product_id, product, &[(0xff60, 0x61)])
    }

    // test/check-1212.test.js 'a device the table reads gets its entry's type for the icon (#499)'
    #[test]
    fn a_device_the_table_reads_gets_its_entrys_type_for_the_icon() {
        let kb = devices().iter().find(|e| e.kind == "keyboard" && e.product.is_none()).unwrap();
        assert_eq!(icon_kind(&named(kb.vendor_id, kb.product_ids[0], "2.4G Dongle")), Some("keyboard"));
        let mouse = devices().iter().find(|e| e.kind == "mouse" && e.product.is_none()).unwrap();
        assert_eq!(icon_kind(&named(mouse.vendor_id, mouse.product_ids[0], "")), Some("mouse"));
        assert_eq!(icon_kind(&named(0x1234, 0x5678, "")), None);
    }

    // test/tabled.test.js 'a product-gated entry only claims a device with that name', on entries
    // shaped like the AULA F108 Pro and Lofree ones that share Apple's 05ac:024f.
    #[test]
    fn a_product_gated_entry_only_claims_a_device_with_that_name() {
        let entries = vec![
            Entry { product: Some(re(r"(?i)^2\.4G Wireless Receiver$")), ..Entry::new("Lofree Flow Lite84", "keyboard", 0x05ac, &[0x024f]) },
            Entry { product: Some(re(r"(?i)F108\s*Pro")), ..Entry::new("AULA F108 Pro (dongle)", "keyboard", 0x05ac, &[0x024f]) },
            Entry::new("same ids, no pattern", "keyboard", 0x0c45, &[0xfefe]),
        ];
        let aula = find_in(&entries, &named(0x05ac, 0x024f, "F108Pro Dongle")).unwrap();
        assert!(aula.name.contains("AULA"));
        assert!(find_in(&entries, &named(0x05ac, 0x024f, "Magic Keyboard")).is_none());
        assert_eq!(find_in(&entries, &named(0x05ac, 0x024f, "2.4g wireless receiver")).unwrap().name, "Lofree Flow Lite84");
        assert_eq!(find_in(&entries, &named(0x0c45, 0xfefe, "anything")).unwrap().name, "same ids, no pattern");
        assert!(find_in(&entries, &named(0x0c45, 0xfeff, "anything")).is_none());
    }

    #[test]
    fn steps_merge_like_object_assign() {
        let mut r = Partial::default();
        r.merge(&Fields::charging(true).with_scratch("_nuphyMode", 3));
        r.merge(&Fields::level(40));
        assert_eq!((r.capacity, r.charging, r.scratch_value("_nuphyMode")), (Some(40), Some(true), Some(3)));
        // a later field overwrites, an absent one leaves the earlier value
        r.merge(&Fields::new(41, false).with_voltage(3900));
        r.merge(&Fields::default());
        assert_eq!((r.capacity, r.charging, r.voltage_mv), (Some(41), Some(false), Some(3900)));
        assert_eq!(r.scratch_value("_other"), None);
    }

    #[test]
    fn builders_fill_the_js_defaults() {
        let s = Step::feature(0x68, 2, |f, _, _| (f.first() == Some(&0x68)).then(Part::empty)).with_wait(0).with_tries(1);
        assert_eq!((s.via, s.report_id, s.length, s.wait_ms, s.tries, s.timeout_ms), (Via::Feature, 0x68, 2, Some(0), Some(1), None));
        assert!(s.request.build(&Partial::default()).is_none());
        assert_eq!((s.parse)(&[0x68, 1], 0, &Partial::default()), Some(Part::empty()));
        let quiet = Step::no_reply(vec![0x06, 0x01], 100);
        assert!(quiet.no_reply);
        assert_eq!(quiet.request.build(&Partial::default()), Some(vec![0x06, 0x01]));
        assert_eq!((quiet.parse)(&[0x06], 0, &Partial::default()), None);
        let fresh = Step::dynamic(|r| vec![0x07, r.capacity.unwrap_or(0)], |_, _, _| None);
        assert_eq!(fresh.request.build(&Partial { capacity: Some(9), ..Default::default() }), Some(vec![0x07, 9]));
        let rule = Rule::page(0xff43).usage(0x0202).interface(3);
        assert_eq!((rule.usage_page, rule.usage, rule.interface), (Some(0xff43), UsageRule::Is(0x0202), Some(3)));
        assert_eq!(Rule::page(1).no_usage().usage, UsageRule::Absent);
        assert!(Rule::path("(?i)mi_03&col03").path.unwrap().is_match(r"\\?\hid#vid_35bb&pid_a00b&MI_03&Col03#x"));
        let e = Entry::new("x", "mouse", 1, &[2, 3]);
        assert_eq!((e.wired, e.fallback_on_refusal, e.channel.is_none(), e.product_ids), (false, false, true, vec![2, 3]));
        assert!(Part::Offline.is_offline() && Part::empty().fields() == Some(&Fields::default()));
        assert_eq!(Part::from(Fields::level(5)), Part::level(5));
    }
}
