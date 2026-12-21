//! The network calls of the support code: what Electron's `net.fetch` / Node's `fetch` did in
//! diagnostics.js and relay.js, done with WinHTTP (no extra crate). A [`Fetcher`] is any function
//! from a [`Request`] to a [`Response`]; [`fetch`] is the real one, tests pass their own.
//!
//! Like `fetch`: redirects are followed (WinHTTP's default policy: anything but HTTPS to HTTP) and
//! [`Response::url`] is where the request ended up; a status that isn't 2xx is still a response
//! (`ok` false), only a failed connection or the time running out is an error. The time limit is
//! for the whole request, like `AbortSignal.timeout(ms)`, and gives its message, [`TIMED_OUT`].
//! The system proxy settings are used.

use serde_json::Value;

use crate::Res;

/// What `AbortSignal.timeout(ms)` rejects with when the time runs out.
pub const TIMED_OUT: &str = "The operation was aborted due to timeout";

/// One request: `fetch(url, { method, headers, body, signal: AbortSignal.timeout(timeout_ms) })`.
#[derive(Debug, Clone, Copy)]
pub struct Request<'a> {
    pub method: &'a str,
    pub url: &'a str,
    pub headers: &'a [(&'a str, &'a str)],
    pub body: Option<&'a [u8]>,
    pub timeout_ms: u64,
}

impl<'a> Request<'a> {
    pub fn get(url: &'a str, headers: &'a [(&'a str, &'a str)], timeout_ms: u64) -> Self {
        Request { method: "GET", url, headers, body: None, timeout_ms }
    }
}

/// What came back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    /// `response.url`: the address after any redirects.
    pub url: String,
    pub body: Vec<u8>,
}

impl Response {
    /// `response.ok`: a 2xx status.
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// `await response.json()`.
    pub fn json(&self) -> Res<Value> {
        serde_json::from_slice(&self.body).map_err(|e| format!("Unexpected response: {e}"))
    }
}

/// A function that makes a request: [`fetch`], or a stand-in in tests (which may borrow what
/// lives for `'f`).
pub type Fetcher<'f> = dyn Fn(&Request) -> Res<Response> + Send + Sync + 'f;

/// Make the request through WinHTTP, within `timeout_ms` overall. Blocks.
pub fn fetch(req: &Request) -> Res<Response> {
    let owned = Owned {
        method: req.method.to_string(),
        url: req.url.to_string(),
        headers: req.headers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        body: req.body.map(<[u8]>::to_vec),
        timeout_ms: req.timeout_ms.min(u32::MAX as u64 / 2) as u32,
    };
    let limit = std::time::Duration::from_millis(req.timeout_ms);
    let (tx, rx) = std::sync::mpsc::channel();
    // WinHTTP's own time limits are per step (resolve, connect, send, receive), so the request
    // runs on a thread of its own and is given up on when the whole time is over. The thread
    // then ends on its own at the next step's limit, closing its handles itself.
    std::thread::Builder::new()
        .name("support-fetch".into())
        .spawn(move || {
            let _ = tx.send(imp::request(&owned));
        })
        .map_err(|e| e.to_string())?;
    match rx.recv_timeout(limit) {
        Ok(result) => result,
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err(TIMED_OUT.into()),
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => Err("fetch failed".into()),
    }
}

struct Owned {
    method: String,
    url: String,
    headers: Vec<(String, String)>,
    body: Option<Vec<u8>>,
    timeout_ms: u32,
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;

    use windows::core::PCWSTR;
    use windows::Win32::Networking::WinHttp::{
        WinHttpCloseHandle, WinHttpConnect, WinHttpCrackUrl, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpQueryOption,
        WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts, URL_COMPONENTS, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
        WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_INTERNET_SCHEME_HTTP, WINHTTP_INTERNET_SCHEME_HTTPS,
        WINHTTP_OPEN_REQUEST_FLAGS, WINHTTP_OPTION_URL, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
    };

    use super::{Owned, Response, TIMED_OUT};

    const ERROR_WINHTTP_TIMEOUT: u32 = 12002;
    /// Far above any answer asked for here (lists and texts; updates don't come this way).
    const MAX_BODY: usize = 16 * 1024 * 1024;
    const AGENT: &str = "Battery-Hub";

    /// A WinHTTP handle, closed when dropped (request, then connection, then session, as they
    /// are dropped in reverse order of opening).
    struct Handle(*mut c_void);

    impl Drop for Handle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = WinHttpCloseHandle(self.0);
                }
            }
        }
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// The Win32 error code inside a windows-rs error (HRESULT_FROM_WIN32).
    fn win32_code(e: &windows::core::Error) -> u32 {
        (e.code().0 as u32) & 0xFFFF
    }

    pub(super) fn request(req: &Owned) -> Result<Response, String> {
        let url16: Vec<u16> = req.url.encode_utf16().collect();
        let mut parts = URL_COMPONENTS {
            dwStructSize: std::mem::size_of::<URL_COMPONENTS>() as u32,
            dwSchemeLength: u32::MAX,
            dwHostNameLength: u32::MAX,
            dwUrlPathLength: u32::MAX,
            dwExtraInfoLength: u32::MAX,
            ..Default::default()
        };
        // With no buffers given, the parts point into url16.
        unsafe { WinHttpCrackUrl(&url16, 0, &mut parts) }.map_err(|_| format!("Failed to parse URL from {}", req.url))?;
        let secure = parts.nScheme == WINHTTP_INTERNET_SCHEME_HTTPS;
        if !secure && parts.nScheme != WINHTTP_INTERNET_SCHEME_HTTP {
            return Err(format!("Failed to parse URL from {}", req.url));
        }
        let piece = |p: windows::core::PWSTR, len: u32| -> String {
            if p.is_null() || len == 0 {
                return String::new();
            }
            String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p.0, len as usize) })
        };
        let host = piece(parts.lpszHostName, parts.dwHostNameLength);
        let mut object = piece(parts.lpszUrlPath, parts.dwUrlPathLength);
        object.push_str(&piece(parts.lpszExtraInfo, parts.dwExtraInfoLength));
        if object.is_empty() {
            object.push('/');
        }
        let unreachable = |e: windows::core::Error| -> String {
            match win32_code(&e) {
                ERROR_WINHTTP_TIMEOUT => TIMED_OUT.to_string(),
                code => format!("could not reach {host} (WinHTTP error {code})"),
            }
        };

        // One User-Agent: the session's, set from the request's header when it has one.
        let agent = req.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("user-agent")).map(|(_, v)| v.as_str()).unwrap_or(AGENT);
        let agent16 = wide(agent);
        let mut session = Handle(unsafe { WinHttpOpen(PCWSTR(agent16.as_ptr()), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0) });
        if session.0.is_null() {
            // Before Windows 8.1 there is no automatic proxy; the configured one is next best.
            session = Handle(unsafe { WinHttpOpen(PCWSTR(agent16.as_ptr()), WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, PCWSTR::null(), PCWSTR::null(), 0) });
        }
        if session.0.is_null() {
            return Err(unreachable(windows::core::Error::from_thread()));
        }
        let t = req.timeout_ms as i32;
        unsafe { WinHttpSetTimeouts(session.0, t, t, t, t) }.map_err(&unreachable)?;

        let host16 = wide(&host);
        let connect = Handle(unsafe { WinHttpConnect(session.0, PCWSTR(host16.as_ptr()), parts.nPort, 0) });
        if connect.0.is_null() {
            return Err(unreachable(windows::core::Error::from_thread()));
        }
        let method16 = wide(&req.method);
        let object16 = wide(&object);
        let flags = if secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
        let request = Handle(unsafe {
            WinHttpOpenRequest(connect.0, PCWSTR(method16.as_ptr()), PCWSTR(object16.as_ptr()), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), flags)
        });
        if request.0.is_null() {
            return Err(unreachable(windows::core::Error::from_thread()));
        }

        let headers: String = req
            .headers
            .iter()
            .filter(|(k, _)| !k.eq_ignore_ascii_case("user-agent"))
            .map(|(k, v)| format!("{k}: {v}\r\n"))
            .collect();
        let headers16: Vec<u16> = headers.encode_utf16().collect();
        let body = req.body.as_deref().unwrap_or(&[]);
        unsafe {
            WinHttpSendRequest(
                request.0,
                (!headers16.is_empty()).then_some(headers16.as_slice()),
                (!body.is_empty()).then_some(body.as_ptr().cast()),
                body.len() as u32,
                body.len() as u32,
                0,
            )
        }
        .map_err(&unreachable)?;
        unsafe { WinHttpReceiveResponse(request.0, std::ptr::null_mut()) }.map_err(&unreachable)?;

        let mut status = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        unsafe {
            WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some((&mut status as *mut u32).cast()),
                &mut size,
                std::ptr::null_mut(),
            )
        }
        .map_err(&unreachable)?;

        // Where it ended up after redirects: ask for the size first, then the text.
        let mut bytes = 0u32;
        let _ = unsafe { WinHttpQueryOption(request.0, WINHTTP_OPTION_URL, None, &mut bytes) };
        let mut final_url = vec![0u16; bytes as usize / 2 + 1];
        let mut bytes = (final_url.len() * 2) as u32;
        let url = match unsafe { WinHttpQueryOption(request.0, WINHTTP_OPTION_URL, Some(final_url.as_mut_ptr().cast()), &mut bytes) } {
            Ok(()) => {
                let end = final_url.iter().position(|&c| c == 0).unwrap_or(final_url.len());
                final_url.truncate(end);
                String::from_utf16_lossy(&final_url)
            }
            Err(_) => req.url.clone(),
        };

        let mut body = Vec::new();
        let mut chunk = vec![0u8; 16 * 1024];
        loop {
            let mut read = 0u32;
            unsafe { WinHttpReadData(request.0, chunk.as_mut_ptr().cast(), chunk.len() as u32, &mut read) }.map_err(&unreachable)?;
            if read == 0 {
                break;
            }
            if body.len() + read as usize > MAX_BODY {
                return Err(format!("the answer from {} is too long", req.url));
            }
            body.extend_from_slice(&chunk[..read as usize]);
        }
        Ok(Response { status: status as u16, url, body })
    }
}

#[cfg(not(windows))]
mod imp {
    use super::{Owned, Response};

    pub(super) fn request(req: &Owned) -> Result<Response, String> {
        Err(format!("could not reach {} (no network calls on this system)", req.url))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ok_is_a_2xx_status() {
        let r = |status| Response { status, url: String::new(), body: b"{\"a\":1}".to_vec() };
        assert!(r(200).ok());
        assert!(r(204).ok());
        assert!(!r(301).ok());
        assert!(!r(403).ok());
        assert_eq!(r(200).json().unwrap()["a"], 1);
        assert!(Response { status: 200, url: String::new(), body: b"<html>".to_vec() }.json().is_err());
    }

    /// Run with `cargo test -p hub-core support::http -- --ignored`: a read-only request to GitHub.
    #[test]
    #[ignore = "needs the internet"]
    fn a_real_redirect_is_followed() {
        let headers = [("User-Agent", "Battery-Hub"), ("Accept", "application/vnd.github+json")];
        let page = fetch(&Request { method: "HEAD", ..Request::get("https://github.com/battery-hub/battery-hub/releases/latest", &headers, 5000) }).unwrap();
        println!("{} {}", page.status, page.url);
        assert!(page.ok());
        assert!(page.url.contains("/releases/tag/"), "{}", page.url);
        assert!(page.body.is_empty());
    }

    /// A small HTTP server on 127.0.0.1 for the tests below: every request it got (request line,
    /// headers, body), and its answers by path.
    #[cfg(windows)]
    mod local {
        use std::io::{Read, Write};
        use std::net::{TcpListener, TcpStream};
        use std::sync::{Arc, Mutex};

        pub type Seen = Arc<Mutex<Vec<(String, Vec<String>, Vec<u8>)>>>;

        pub fn serve() -> (String, Seen) {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
            let seen: Seen = Arc::default();
            let log = seen.clone();
            std::thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    let log = log.clone();
                    std::thread::spawn(move || handle(stream, &log));
                }
            });
            (base, seen)
        }

        fn handle(mut stream: TcpStream, log: &Seen) {
            let mut data = Vec::new();
            let mut buf = [0u8; 4096];
            let head_end = loop {
                let n = stream.read(&mut buf).unwrap_or(0);
                if n == 0 {
                    return;
                }
                data.extend_from_slice(&buf[..n]);
                if let Some(i) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                    break i + 4;
                }
            };
            let head = String::from_utf8_lossy(&data[..head_end]).into_owned();
            let mut lines = head.split("\r\n").filter(|l| !l.is_empty());
            let request_line = lines.next().unwrap_or("").to_string();
            let headers: Vec<String> = lines.map(str::to_string).collect();
            let length = headers
                .iter()
                .find_map(|h| h.to_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0)))
                .unwrap_or(0);
            while data.len() < head_end + length {
                let n = stream.read(&mut buf).unwrap_or(0);
                if n == 0 {
                    break;
                }
                data.extend_from_slice(&buf[..n]);
            }
            let body = data[head_end..].to_vec();
            log.lock().unwrap().push((request_line.clone(), headers, body.clone()));
            let path = request_line.split(' ').nth(1).unwrap_or("");
            let answer = |status: &str, extra: &str, body: &str| {
                format!("HTTP/1.1 {status}\r\n{extra}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
            };
            let reply = match path {
                "/latest" => answer("302 Found", "Location: /releases/tag/v2.0.7\r\n", ""),
                "/releases/tag/v2.0.7" => answer("200 OK", "", "{\"tag_name\":\"v2.0.7\"}"),
                "/limited" => answer("403 Forbidden", "", "{\"message\":\"API rate limit exceeded\"}"),
                "/report" => answer("201 Created", "", &format!("{{\"got\":{}}}", String::from_utf8_lossy(&body))),
                "/slow" => {
                    std::thread::sleep(std::time::Duration::from_secs(3));
                    answer("200 OK", "", "{}")
                }
                _ => answer("404 Not Found", "", "{}"),
            };
            let _ = stream.write_all(reply.as_bytes());
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_get_follows_redirects_and_says_where_it_landed() {
        let (base, seen) = local::serve();
        let headers = [("User-Agent", "Battery-Hub"), ("Accept", "application/vnd.github+json")];
        let url = format!("{base}/latest");
        let r = fetch(&Request::get(&url, &headers, 5000)).unwrap();
        assert_eq!(r.status, 200);
        assert!(r.ok());
        assert_eq!(r.url, format!("{base}/releases/tag/v2.0.7"));
        assert_eq!(r.json().unwrap()["tag_name"], "v2.0.7");
        let seen = seen.lock().unwrap();
        assert_eq!(seen[0].0, "GET /latest HTTP/1.1");
        // One User-Agent, the one asked for, and the other headers as given.
        let ua: Vec<&String> = seen[0].1.iter().filter(|h| h.to_lowercase().starts_with("user-agent:")).collect();
        assert_eq!(ua, ["User-Agent: Battery-Hub"]);
        assert!(seen[0].1.iter().any(|h| h == "Accept: application/vnd.github+json"), "{:?}", seen[0].1);
    }

    #[cfg(windows)]
    #[test]
    fn a_head_has_no_body_and_a_refusal_is_still_an_answer() {
        let (base, seen) = local::serve();
        let url = format!("{base}/latest");
        let r = fetch(&Request { method: "HEAD", ..Request::get(&url, &[], 5000) }).unwrap();
        assert_eq!((r.status, r.url.as_str(), r.body.len()), (200, format!("{base}/releases/tag/v2.0.7").as_str(), 0));
        assert!(seen.lock().unwrap().iter().all(|(line, _, _)| line.starts_with("HEAD ")));
        let url = format!("{base}/limited");
        let r = fetch(&Request::get(&url, &[], 5000)).unwrap();
        assert_eq!(r.status, 403);
        assert!(!r.ok());
    }

    #[cfg(windows)]
    #[test]
    fn a_post_sends_its_body_and_headers() {
        let (base, seen) = local::serve();
        let url = format!("{base}/report");
        let body = r#"{"template":"works","fields":{"title":"[Works] Mouse é"}}"#;
        let r = fetch(&Request { method: "POST", url: &url, headers: &[("content-type", "application/json")], body: Some(body.as_bytes()), timeout_ms: 5000 }).unwrap();
        assert_eq!(r.status, 201);
        assert_eq!(r.json().unwrap()["got"]["fields"]["title"], "[Works] Mouse é");
        let seen = seen.lock().unwrap();
        assert_eq!(seen[0].0, "POST /report HTTP/1.1");
        assert_eq!(seen[0].2, body.as_bytes());
        // (WinHTTP writes the name in its usual case; names don't depend on case.)
        assert!(seen[0].1.iter().any(|h| h.eq_ignore_ascii_case("content-type: application/json")), "{:?}", seen[0].1);
        // Without a User-Agent header the app's own name goes.
        assert!(seen[0].1.iter().any(|h| h == "User-Agent: Battery-Hub"), "{:?}", seen[0].1);
    }

    #[cfg(windows)]
    #[test]
    fn time_runs_out_as_a_whole_and_a_closed_port_is_an_error() {
        let (base, _) = local::serve();
        let url = format!("{base}/slow");
        let started = std::time::Instant::now();
        assert_eq!(fetch(&Request::get(&url, &[], 800)).unwrap_err(), TIMED_OUT);
        assert!(started.elapsed() < std::time::Duration::from_millis(1500), "{:?}", started.elapsed());
        // Nothing listens on a port just closed.
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let err = fetch(&Request::get(&format!("http://127.0.0.1:{port}/"), &[], 5000)).unwrap_err();
        assert!(err.starts_with("could not reach 127.0.0.1 (WinHTTP error "), "{err}");
        assert_eq!(fetch(&Request::get("ftp://example/", &[], 5000)).unwrap_err(), "Failed to parse URL from ftp://example/");
        assert_eq!(fetch(&Request::get("not a url", &[], 5000)).unwrap_err(), "Failed to parse URL from not a url");
    }
}
