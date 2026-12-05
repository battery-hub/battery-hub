//! Reports for people without a GitHub account. The app sends the report to the project's relay
//! (relay/worker.mjs), which opens the issue and hands back a reply key. The app keeps each
//! report's number and key, reads the replies straight from GitHub (issues are public), and can
//! answer through the relay with the key. Until [`RELAY_URL`] is set, none of this shows in the
//! app. Port of src/main/relay.js.
//!
//! The sent reports are kept in the settings under `sentReports`, as the Electron app keeps them:
//! `[{ number, url, key, title, at, seen, hardware, notified? }]`, newest first.

use std::sync::{LazyLock, Mutex};

use regex::Regex;
use serde_json::{json, Map, Value};

use super::http::{Fetcher, Request};
use super::js::{number_of, strict_eq, string_of, trim, truthy};
use crate::notifier::now_ms;
use crate::store::Store;
use crate::Res;

/// Empty: this version has no relay, so [`available`] is false and the app shows none of it.
/// Setting the address is all it takes to turn it on.
pub const RELAY_URL: &str = "";
const REPO: &str = "battery-hub/battery-hub";
const TIMEOUT_MS: u64 = 15000;
/// A report this old leaves the list.
const KEEP_DAYS: f64 = 120.0;
const RELAY_APP: &str = "battery-hub-relay";
static OWN_REPLY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\*\*From the person who sent this report\*\*").unwrap());

/// Whether this version can send without an account.
pub fn available() -> bool {
    !RELAY_URL.is_empty()
}

/// relay.js `create(store)`: sending, the list with its replies, answering.
pub struct Relay<'a> {
    url: &'a str,
    store: &'a Mutex<Store>,
    fetcher: &'a Fetcher<'a>,
}

impl<'a> Relay<'a> {
    pub fn new(store: &'a Mutex<Store>, fetcher: &'a Fetcher<'a>) -> Self {
        Relay { url: RELAY_URL, store, fetcher }
    }

    /// The same with another relay address (tests).
    pub fn with_url(url: &'a str, store: &'a Mutex<Store>, fetcher: &'a Fetcher<'a>) -> Self {
        Relay { url, store, fetcher }
    }

    pub fn available(&self) -> bool {
        !self.url.is_empty()
    }

    /// POST `body` as JSON to the relay at `path`; its JSON answer (`{}` when it isn't JSON). A
    /// status that isn't 2xx is an error with the relay's own `error` text, else
    /// "the relay answered <status>".
    fn post(&self, path: &str, body: &Value) -> Res<Value> {
        let url = format!("{}{path}", self.url);
        let text = body.to_string();
        let headers = [("content-type", "application/json")];
        let request = Request { method: "POST", url: &url, headers: &headers, body: Some(text.as_bytes()), timeout_ms: TIMEOUT_MS };
        let response = (self.fetcher)(&request)?;
        let data = response.json().unwrap_or_else(|_| json!({}));
        if !response.ok() {
            let error = data.get("error");
            return Err(if truthy(error) { string_of(error) } else { format!("the relay answered {}", response.status) });
        }
        Ok(data)
    }

    /// The saved reports younger than [`KEEP_DAYS`]. (A `sentReports` that isn't a list counts as
    /// none; the JS would throw on it, but only this code ever writes it.)
    fn reports(&self) -> Vec<Value> {
        let saved = self.store.lock().unwrap().setting("sentReports");
        let now = now_ms() as f64;
        match saved {
            Value::Array(list) => list
                .into_iter()
                .filter(|r| r.is_object() && now - number_of(r.get("at")) < KEEP_DAYS * 86_400_000.0)
                .collect(),
            _ => Vec::new(),
        }
    }

    fn save(&self, list: Vec<Value>) {
        let mut patch = Map::new();
        patch.insert("sentReports".into(), Value::Array(list));
        self.store.lock().unwrap().set_settings(&patch);
    }

    /// Send a report. `form`: `{ template, fields }` as diagnostics builds it for the GitHub link.
    /// Returns `{ number, url }`.
    pub fn send(&self, form: &Value, hardware: Option<&str>) -> Res<Value> {
        if !self.available() {
            return Err("Sending without an account isn't available in this version".into());
        }
        // String(form.template || '').replace(/\.yml$/, '')
        let t = form.get("template");
        let template = if truthy(t) { string_of(t) } else { String::new() };
        let template = template.strip_suffix(".yml").unwrap_or(&template).to_string();
        let fields = form.get("fields");
        let mut body = Map::new();
        body.insert("template".into(), json!(template));
        if let Some(fields) = fields {
            body.insert("fields".into(), fields.clone());
        }
        let result = self.post("/report", &Value::Object(body))?;
        // form.fields.title || template
        let title = fields.and_then(|f| f.get("title")).filter(|t| truthy(Some(t))).cloned().unwrap_or(json!(template));
        let mut entry = Map::new();
        for key in ["number", "url", "key"] {
            if let Some(v) = result.get(key) {
                entry.insert(key.into(), v.clone());
            }
        }
        entry.insert("title".into(), title);
        entry.insert("at".into(), json!(now_ms()));
        entry.insert("seen".into(), json!(0));
        entry.insert("hardware".into(), hardware.filter(|h| !h.is_empty()).map_or(Value::Null, |h| json!(h)));
        let number = entry.get("number").cloned();
        let mut list = vec![Value::Object(entry.clone())];
        list.extend(self.reports().into_iter().filter(|r| !strict_eq(r.get("number"), number.as_ref())));
        self.save(list);
        let mut out = Map::new();
        for key in ["number", "url"] {
            if let Some(v) = entry.get(key) {
                out.insert(key.into(), v.clone());
            }
        }
        Ok(Value::Object(out))
    }

    /// Answer on a report this PC sent, with its key.
    pub fn reply(&self, number: f64, text: &str) -> Res<()> {
        let entry = self
            .reports()
            .into_iter()
            .find(|r| r.get("number").and_then(Value::as_f64) == Some(number) && !number.is_nan())
            .ok_or("This report isn't one this PC sent")?;
        let mut body = Map::new();
        body.insert("number".into(), number_value(number));
        if let Some(key) = entry.get("key") {
            body.insert("key".into(), key.clone());
        }
        body.insert("text".into(), json!(text));
        self.post("/comment", &Value::Object(body)).map(|_| ())
    }

    /// The replies on one report, oldest first: who wrote and what, and whether it was this person.
    pub fn comments(&self, number: Option<&Value>) -> Res<Vec<Value>> {
        let url = format!("https://api.github.com/repos/{REPO}/issues/{}/comments?per_page=100", string_of(number));
        let headers = [("accept", "application/vnd.github+json"), ("user-agent", "battery-hub")];
        let response = (self.fetcher)(&Request::get(&url, &headers, TIMEOUT_MS))?;
        if !response.ok() {
            return Err(format!("GitHub answered {}", response.status));
        }
        let Value::Array(items) = response.json()? else {
            return Err("GitHub's answer wasn't a list".into());
        };
        items
            .iter()
            .map(|c| {
                if !c.is_object() {
                    return Err("GitHub's answer had a comment that isn't one".to_string());
                }
                let body = c.get("body");
                // Anyone can write that prefix in a public comment: only the relay's own GitHub App
                // speaks for them.
                let app = c.get("performed_via_github_app");
                let mine = OWN_REPLY.is_match(&string_of(body))
                    && truthy(app)
                    && strict_eq(app.and_then(|a| a.get("slug")), Some(&json!(RELAY_APP)));
                let login = c.get("user").filter(|u| truthy(Some(u))).and_then(|u| u.get("login")).filter(|l| truthy(Some(l)));
                let text = if truthy(body) { string_of(body) } else { String::new() };
                let text = if mine { trim(&OWN_REPLY.replace(&text, "")).to_string() } else { trim(&text).to_string() };
                let mut out = Map::new();
                out.insert("author".into(), if mine { json!("You") } else { login.cloned().unwrap_or(json!("GitHub")) });
                out.insert("mine".into(), json!(mine));
                out.insert("body".into(), json!(text));
                if let Some(at) = c.get("created_at") {
                    out.insert("at".into(), at.clone());
                }
                Ok(Value::Object(out))
            })
            .collect()
    }

    /// Every report with its replies, for the Your reports list. Opening it marks them read.
    pub fn list(&self) -> Vec<Value> {
        let mut all = self.reports();
        let mut out = Vec::new();
        for r in &mut all {
            let replies = self.comments(r.get("number")).ok();
            let mut item = Map::new();
            for key in ["number", "url", "title", "at"] {
                if let Some(v) = r.get(key) {
                    item.insert(key.into(), v.clone());
                }
            }
            item.insert("replies".into(), replies.clone().map_or(Value::Null, Value::Array));
            out.push(Value::Object(item));
            if let (Some(replies), Some(obj)) = (replies, r.as_object_mut()) {
                obj.insert("seen".into(), json!(theirs(&replies)));
            }
        }
        self.save(all);
        out
    }

    /// Looks for replies not seen yet; `notify(report)` is called once per new batch of replies on
    /// a report (the report as saved: its number and title).
    pub fn check_replies(&self, mut notify: impl FnMut(&Value)) {
        let mut all = self.reports();
        let mut changed = false;
        for r in &mut all {
            let Ok(replies) = self.comments(r.get("number")) else { continue };
            let theirs = theirs(&replies);
            // r.notified ?? r.seen ?? 0
            let known = [r.get("notified"), r.get("seen")]
                .into_iter()
                .find_map(|v| v.filter(|v| !v.is_null()))
                .map_or(0.0, |v| number_of(Some(v)));
            if theirs as f64 > known {
                if let Some(obj) = r.as_object_mut() {
                    obj.insert("notified".into(), json!(theirs));
                }
                changed = true;
                notify(r);
            }
        }
        if changed {
            self.save(all);
        }
    }
}

/// How many replies came from someone else.
fn theirs(replies: &[Value]) -> usize {
    replies.iter().filter(|c| c.get("mine") != Some(&Value::Bool(true))).count()
}

/// A JS number as `JSON.stringify` writes it: whole numbers without ".0", NaN as null.
fn number_value(n: f64) -> Value {
    if super::js::is_integer(n) && n.abs() < 9.0e15 {
        json!(n as i64)
    } else {
        serde_json::Number::from_f64(n).map_or(Value::Null, Value::Number)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::support::http::Response;

    fn store(reports: Value) -> Mutex<Store> {
        Mutex::new(Store::in_memory(json!({ "uiV2": true, "settings": { "sentReports": reports } })))
    }

    fn answer(status: u16, url: &str, body: Value) -> Res<Response> {
        Ok(Response { status, url: url.into(), body: body.to_string().into_bytes() })
    }

    fn saved(s: &Mutex<Store>) -> Vec<Value> {
        s.lock().unwrap().setting("sentReports").as_array().cloned().unwrap_or_default()
    }

    #[test]
    fn nothing_shows_until_the_relay_has_an_address() {
        assert_eq!(RELAY_URL, "");
        assert!(!available());
        let s = store(json!([]));
        let fetcher = |_: &Request| -> Res<Response> { panic!("nothing may be sent") };
        let relay = Relay::new(&s, &fetcher);
        assert!(!relay.available());
        let form = json!({ "template": "works.yml", "fields": { "title": "[Works] Mouse" } });
        assert_eq!(relay.send(&form, None).unwrap_err(), "Sending without an account isn't available in this version");
    }

    type Call = (String, String, Vec<String>, Value);

    #[test]
    fn a_report_is_sent_kept_and_answered_with_its_key() {
        let calls: Mutex<Vec<Call>> = Mutex::new(Vec::new());
        let fetcher = |r: &Request| -> Res<Response> {
            let body: Value = serde_json::from_slice(r.body.unwrap_or(b"null")).unwrap();
            let headers = r.headers.iter().map(|(k, v)| format!("{k}: {v}")).collect();
            calls.lock().unwrap().push((r.method.to_string(), r.url.to_string(), headers, body));
            if r.url.ends_with("/report") {
                answer(201, r.url, json!({ "number": 300, "url": "https://github.com/battery-hub/battery-hub/issues/300", "key": "k1" }))
            } else {
                answer(200, r.url, json!({ "ok": true }))
            }
        };
        let at = now_ms();
        let s = store(json!([
            { "number": 300, "url": "old", "key": "old", "title": "old", "at": at, "seen": 0 },
            { "number": 12, "url": "u12", "key": "k12", "title": "[Works] Pad", "at": at, "seen": 1 },
        ]));
        let relay = Relay::with_url("https://relay.test", &s, &fetcher);
        let form = json!({ "template": "device-support.yml", "fields": { "title": "[Device] Mouse", "scan": "Channels: ff02:0002" } });
        let sent = relay.send(&form, Some("25A7:FA3F")).unwrap();
        assert_eq!(sent, json!({ "number": 300, "url": "https://github.com/battery-hub/battery-hub/issues/300" }));
        {
            let calls = calls.lock().unwrap();
            let (method, url, headers, body) = &calls[0];
            assert_eq!((method.as_str(), url.as_str()), ("POST", "https://relay.test/report"));
            assert_eq!(headers, &["content-type: application/json"]);
            assert_eq!(body, &json!({ "template": "device-support", "fields": { "title": "[Device] Mouse", "scan": "Channels: ff02:0002" } }));
        }
        // Newest first; the same number again replaces the old entry.
        let list = saved(&s);
        assert_eq!(list.len(), 2);
        let entry = list[0].as_object().unwrap();
        assert_eq!(entry.keys().collect::<Vec<_>>(), ["number", "url", "key", "title", "at", "seen", "hardware"]);
        assert_eq!(entry["key"], "k1");
        assert_eq!(entry["title"], "[Device] Mouse");
        assert_eq!(entry["seen"], 0);
        assert_eq!(entry["hardware"], "25A7:FA3F");
        assert_eq!(list[1]["number"], 12);

        relay.reply(300.0, "It reads 60%").unwrap();
        let (method, url, _, body) = calls.lock().unwrap()[1].clone();
        assert_eq!((method.as_str(), url.as_str()), ("POST", "https://relay.test/comment"));
        assert_eq!(body.to_string(), r#"{"number":300,"key":"k1","text":"It reads 60%"}"#);
        assert_eq!(relay.reply(1.0, "x").unwrap_err(), "This report isn't one this PC sent");
        assert_eq!(relay.reply(f64::NAN, "x").unwrap_err(), "This report isn't one this PC sent");
    }

    #[test]
    fn a_report_without_a_title_is_named_after_its_form() {
        let fetcher = |r: &Request| answer(200, r.url, json!({ "number": 7, "url": "u", "key": "k" }));
        let s = store(json!([]));
        let relay = Relay::with_url("https://relay.test", &s, &fetcher);
        relay.send(&json!({ "template": "support-request.yml", "fields": { "report": "x" } }), None).unwrap();
        assert_eq!(saved(&s)[0]["title"], "support-request");
        assert_eq!(saved(&s)[0]["hardware"], Value::Null);
    }

    #[test]
    fn the_relays_own_error_is_passed_on() {
        let s = store(json!([]));
        let form = json!({ "template": "works.yml", "fields": { "title": "[Works] x" } });
        let limited = |r: &Request| answer(429, r.url, json!({ "error": "Too many reports from this network today" }));
        assert_eq!(Relay::with_url("https://relay.test", &s, &limited).send(&form, None).unwrap_err(), "Too many reports from this network today");
        let broken = |r: &Request| Ok(Response { status: 500, url: r.url.into(), body: b"<html>".to_vec() });
        assert_eq!(Relay::with_url("https://relay.test", &s, &broken).send(&form, None).unwrap_err(), "the relay answered 500");
        let offline = |_: &Request| -> Res<Response> { Err("could not reach relay.test (WinHTTP error 12007)".into()) };
        assert!(Relay::with_url("https://relay.test", &s, &offline).send(&form, None).unwrap_err().contains("could not reach"));
        assert!(saved(&s).is_empty());
    }

    fn comment(body: Value, login: Option<&str>, app: Option<&str>) -> Value {
        let mut c = json!({ "body": body, "created_at": "2026-12-01T10:00:00Z" });
        if let Some(l) = login {
            c["user"] = json!({ "login": l });
        }
        if let Some(a) = app {
            c["performed_via_github_app"] = json!({ "slug": a });
        }
        c
    }

    #[test]
    fn only_the_relays_own_app_speaks_for_the_person() {
        let asked: Mutex<Vec<(String, Vec<String>)>> = Mutex::new(Vec::new());
        let fetcher = |r: &Request| {
            asked.lock().unwrap().push((r.url.to_string(), r.headers.iter().map(|(k, v)| format!("{k}: {v}")).collect()));
            answer(
                200,
                r.url,
                json!([
                    comment(json!("**From the person who sent this report**\n\nIt reads 60%"), Some("battery-hub-relay[bot]"), Some("battery-hub-relay")),
                    comment(json!("**From the person who sent this report**\n\nSend me money"), Some("someone"), None),
                    comment(json!("**From the person who sent this report** x"), Some("someone"), Some("another-app")),
                    comment(json!("Thanks! Fixed in 2.0.11.  "), Some("maintainer"), None),
                    comment(Value::Null, None, None),
                ]),
            )
        };
        let s = store(json!([]));
        let replies = Relay::with_url("https://relay.test", &s, &fetcher).comments(Some(&json!(300))).unwrap();
        assert_eq!(asked.lock().unwrap()[0].0, "https://api.github.com/repos/battery-hub/battery-hub/issues/300/comments?per_page=100");
        assert_eq!(asked.lock().unwrap()[0].1, ["accept: application/vnd.github+json", "user-agent: battery-hub"]);
        assert_eq!(replies[0], json!({ "author": "You", "mine": true, "body": "It reads 60%", "at": "2026-12-01T10:00:00Z" }));
        assert_eq!(replies[1]["author"], "someone");
        assert_eq!(replies[1]["mine"], false);
        assert_eq!(replies[1]["body"], "**From the person who sent this report**\n\nSend me money");
        assert_eq!(replies[2]["mine"], false);
        assert_eq!(replies[3]["author"], "maintainer");
        assert_eq!(replies[3]["body"], "Thanks! Fixed in 2.0.11.");
        assert_eq!(replies[4]["author"], "GitHub");
        assert_eq!(replies[4]["body"], "");
        let refused = |r: &Request| answer(404, r.url, json!({}));
        assert_eq!(Relay::with_url("x", &s, &refused).comments(Some(&json!(1))).unwrap_err(), "GitHub answered 404");
    }

    #[test]
    fn the_list_marks_replies_read_and_a_new_reply_notifies_once() {
        let at = now_ms();
        let old = at - 121 * 86_400_000;
        let s = store(json!([
            { "number": 300, "url": "u300", "key": "k", "title": "[Device] Mouse", "at": at, "seen": 0, "hardware": null },
            { "number": 299, "url": "u299", "key": "k", "title": "too old", "at": old, "seen": 0 },
            { "number": 298, "url": "u298", "key": "k", "title": "[Works] Pad", "at": at, "seen": 0 },
        ]));
        let fetcher = |r: &Request| {
            if r.url.contains("/298/") {
                return Err("offline".into());
            }
            answer(
                200,
                r.url,
                json!([
                    comment(json!("**From the person who sent this report**\n\nhi"), Some("bot"), Some("battery-hub-relay")),
                    comment(json!("Which receiver is it?"), Some("maintainer"), None),
                ]),
            )
        };
        let relay = Relay::with_url("https://relay.test", &s, &fetcher);
        let mut notified = Vec::new();
        relay.check_replies(|r| notified.push(r["number"].clone()));
        assert_eq!(notified, [json!(300)]);
        assert_eq!(saved(&s)[0]["notified"], 1);
        relay.check_replies(|r| notified.push(r["number"].clone()));
        assert_eq!(notified.len(), 1, "the same reply notifies once");

        let list = relay.list();
        assert_eq!(list.len(), 2, "a report over 120 days old leaves the list");
        assert_eq!(list[0].as_object().unwrap().keys().collect::<Vec<_>>(), ["number", "url", "title", "at", "replies"]);
        assert_eq!(list[0]["replies"].as_array().unwrap().len(), 2);
        assert_eq!(list[1]["replies"], Value::Null, "replies that couldn't be loaded");
        let kept = saved(&s);
        assert_eq!(kept.len(), 2);
        assert_eq!(kept[0]["seen"], 1);
        assert_eq!(kept[1]["seen"], 0);
    }
}
