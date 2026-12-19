//! Tiny HTTP helper with retries, as the original's stdlib (urllib) one: same retry statuses,
//! same backoff, same error text.

use crate::auth::Auth;
use crate::error::{Error, Result};
use crate::py;
use serde_json::Value;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const RETRY_STATUS: [u16; 8] = [408, 409, 425, 429, 500, 502, 503, 504];

/// One HTTP response: status, headers, body bytes.
pub struct Raw {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// What urllib raises before any status: `URLError` / `TimeoutError` / `ValueError`, as text.
#[derive(Debug)]
pub enum Transport {
    /// ValueError("unknown url type: 'x'")
    BadUrl(String),
    /// URLError / OSError reason text (already wrapped as `<urlopen error ...>` where urllib does)
    Failed(String),
}

/// `urllib.request.getproxies_environment()` for one URL: the lower-case variable wins, and
/// `no_proxy` (host suffixes, `*` for all) bypasses it, as urllib and httpx do.
fn proxy_for(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_lowercase();
    let hostport = rest.split(['/', '?', '#']).next().unwrap_or("");
    let hostport = hostport.rsplit_once('@').map_or(hostport, |(_, h)| h);
    let host = if let Some(h) = hostport.strip_prefix('[') {
        h.split(']').next().unwrap_or("")
    } else {
        hostport.split(':').next().unwrap_or("")
    }
    .to_lowercase();
    let env = |name: &str| {
        std::env::var(name.to_lowercase())
            .ok()
            .or_else(|| std::env::var(name.to_uppercase()).ok())
            .filter(|v| !v.is_empty())
    };
    if let Some(no) = env("no_proxy") {
        for entry in no.split(',').map(|e| e.trim().to_lowercase()) {
            if entry == "*" {
                return None;
            }
            let entry = entry.trim_start_matches('.');
            let entry = entry.split(':').next().unwrap_or("");
            if !entry.is_empty() && (host == entry || host.ends_with(&format!(".{entry}"))) {
                return None;
            }
        }
    }
    env(&format!("{scheme}_proxy")).or_else(|| env("all_proxy"))
}

/// Trust roots: `SSL_CERT_FILE` when set (Python's `ssl` default context reads it too), else
/// the bundled Mozilla roots.
fn tls_config() -> Option<std::sync::Arc<rustls::ClientConfig>> {
    static CFG: std::sync::OnceLock<Option<std::sync::Arc<rustls::ClientConfig>>> =
        std::sync::OnceLock::new();
    CFG.get_or_init(|| {
        use rustls_pki_types::{CertificateDer, pem::PemObject};
        let path = std::env::var("SSL_CERT_FILE")
            .ok()
            .filter(|p| !p.is_empty())?;
        let mut roots = rustls::RootCertStore::empty();
        for cert in CertificateDer::pem_file_iter(&path).ok()?.flatten() {
            let _ = roots.add(cert);
        }
        if roots.is_empty() {
            return None;
        }
        #[allow(deprecated)] // ureq 2 itself runs on ring
        let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
        let cfg = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .ok()?
            .with_root_certificates(roots)
            .with_no_client_auth();
        Some(std::sync::Arc::new(cfg))
    })
    .clone()
}

/// An agent for `url` with the environment's proxy and trust roots.
pub fn builder(url: &str) -> ureq::AgentBuilder {
    let mut b = ureq::AgentBuilder::new();
    if let Some(p) = proxy_for(url).and_then(|p| ureq::Proxy::new(p).ok()) {
        b = b.proxy(p);
    }
    if let Some(cfg) = tls_config() {
        b = b.tls_config(cfg);
    }
    b
}

fn agent(url: &str, timeout: f64) -> ureq::Agent {
    let t = Duration::from_secs_f64(timeout.max(0.001));
    builder(url)
        .timeout_connect(t)
        .timeout_read(t)
        .timeout_write(t)
        .redirects(5)
        .build()
}

/// Checks a URL the way `urllib.request.Request` does before sending it.
pub fn check_url(url: &str) -> std::result::Result<(), Transport> {
    let Some((scheme, _)) = url
        .split_once("://")
        .filter(|(s, _)| !s.is_empty() && !s.contains('/'))
    else {
        // `Request.full_url` setter: no scheme
        if let Some((scheme, _)) = url.split_once(':')
            && !scheme.is_empty()
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
            && !url.contains("://")
        {
            return Err(Transport::Failed(format!(
                "<urlopen error unknown url type: {}>",
                scheme.to_lowercase()
            )));
        }
        return Err(Transport::BadUrl(format!(
            "unknown url type: {}",
            py::str_repr(url)
        )));
    };
    let s = scheme.to_lowercase();
    if s != "http" && s != "https" {
        return Err(Transport::Failed(format!(
            "<urlopen error unknown url type: {s}>"
        )));
    }
    Ok(())
}

fn transport_text(e: &ureq::Transport) -> String {
    use std::error::Error as _;
    let mut src: Option<&(dyn std::error::Error + 'static)> = e.source();
    while let Some(s) = src {
        if let Some(io) = s.downcast_ref::<std::io::Error>() {
            return io_text(io);
        }
        src = s.source();
    }
    match e.kind() {
        ureq::ErrorKind::Dns => "<urlopen error [Errno -2] Name or service not known>".into(),
        ureq::ErrorKind::ConnectionFailed => {
            "<urlopen error [Errno 111] Connection refused>".into()
        }
        ureq::ErrorKind::InvalidUrl => {
            format!("<urlopen error {}>", e.message().unwrap_or("invalid url"))
        }
        _ => format!(
            "<urlopen error {}>",
            e.message().unwrap_or("connection failed")
        ),
    }
}

fn io_text(io: &std::io::Error) -> String {
    use std::io::ErrorKind as K;
    match io.kind() {
        K::ConnectionRefused => "<urlopen error [Errno 111] Connection refused>".into(),
        K::TimedOut | K::WouldBlock => "timed out".into(),
        K::ConnectionReset => "[Errno 104] Connection reset by peer".into(),
        K::NotFound => "<urlopen error [Errno -2] Name or service not known>".into(),
        K::UnexpectedEof => "Remote end closed connection without response".into(),
        _ => {
            let m = io.to_string();
            if m.contains("failed to lookup") || m.contains("Name or service not known") {
                "<urlopen error [Errno -2] Name or service not known>".into()
            } else if m.contains("timed out") {
                "timed out".into()
            } else {
                format!("<urlopen error {m}>")
            }
        }
    }
}

/// Sends one request and returns the response, whatever its status.
pub fn send(
    method: &str,
    url: &str,
    body: Option<&[u8]>,
    headers: &[(String, String)],
    timeout: f64,
) -> std::result::Result<Raw, Transport> {
    check_url(url)?;
    let mut req = agent(url, timeout).request(method, url);
    for (k, v) in headers {
        req = req.set(k, v);
    }
    let res = match body {
        Some(b) => req.send_bytes(b),
        None => req.call(),
    };
    let resp = match res {
        Ok(r) => r,
        Err(ureq::Error::Status(_, r)) => r,
        Err(ureq::Error::Transport(t)) => return Err(Transport::Failed(transport_text(&t))),
    };
    let status = resp.status();
    let headers = resp
        .headers_names()
        .iter()
        .filter_map(|n| resp.header(n).map(|v| (n.clone(), v.to_string())))
        .collect();
    let mut buf = Vec::new();
    use std::io::Read;
    if let Err(e) = resp.into_reader().take(1 << 30).read_to_end(&mut buf) {
        return Err(Transport::Failed(io_text(&e)));
    }
    Ok(Raw {
        status,
        headers,
        body: buf,
    })
}

fn header<'a>(h: &'a [(String, String)], name: &str) -> Option<&'a str> {
    h.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

/// Decodes a body as urllib's callers do: UTF-8 with replacement, JSON when it parses, else text,
/// None when empty.
pub fn decode(body: &[u8]) -> Value {
    let text = String::from_utf8_lossy(body).into_owned();
    if text.is_empty() {
        return Value::Null;
    }
    match serde_json::from_str::<Value>(&text) {
        Ok(v) => v,
        Err(_) => Value::String(text),
    }
}

/// `request_json(method, url, body, headers, timeout, max_retries)`.
pub fn request_json(
    method: &str,
    url: &str,
    body: Option<&Value>,
    headers: &[(String, String)],
    timeout: f64,
    max_retries: u32,
) -> Result<Value> {
    let data = body.map(|b| py::dumps(b).into_bytes());
    let mut hdrs: Vec<(String, String)> = vec![
        ("Content-Type".into(), "application/json".into()),
        ("Accept".into(), "application/json".into()),
    ];
    for (k, v) in headers {
        if v.is_empty() {
            continue;
        }
        if let Some(slot) = hdrs.iter_mut().find(|(hk, _)| hk == k) {
            slot.1 = v.clone();
        } else {
            hdrs.push((k.clone(), v.clone()));
        }
    }
    let mut last: Option<Error> = None;
    for attempt in 0..=max_retries {
        let mut delay: Option<f64> = None;
        match send(method, url, data.as_deref(), &hdrs, timeout) {
            Ok(r) if r.status < 400 => return Ok(decode(&r.body)),
            Ok(r) => {
                let text = String::from_utf8_lossy(&r.body).into_owned();
                let err = Error::Http {
                    msg: format!("HTTP {} from {url}: {}", r.status, py::head(&text, 300)),
                    status: Some(r.status),
                    body: text,
                };
                if !RETRY_STATUS.contains(&r.status) {
                    return Err(err);
                }
                if let Some(ra) = header(&r.headers, "Retry-After")
                    && !ra.is_empty()
                    && ra.chars().all(|c| c.is_ascii_digit())
                {
                    delay = ra.parse().ok();
                }
                last = Some(err);
            }
            Err(Transport::BadUrl(m)) => return Err(Error::Value(m)),
            Err(Transport::Failed(m)) => {
                last = Some(Error::Http {
                    msg: format!("Request to {url} failed: {m}"),
                    status: None,
                    body: String::new(),
                });
            }
        }
        if attempt < max_retries {
            let wait = delay.unwrap_or_else(|| {
                f64::min(30.0, 2f64.powi(attempt as i32) + rand::random::<f64>())
            });
            std::thread::sleep(Duration::from_secs_f64(wait));
        }
    }
    Err(last.unwrap_or_else(|| Error::Http {
        msg: format!("Request to {url} failed"),
        status: None,
        body: String::new(),
    }))
}

/// At most `rpm` requests per minute, evenly spaced. rpm <= 0 disables.
pub struct RateLimiter {
    interval: f64,
    next: Mutex<Option<Instant>>,
}

impl RateLimiter {
    pub fn new(rpm: Option<f64>) -> RateLimiter {
        let interval = match rpm {
            Some(r) if r > 0.0 => 60.0 / r,
            _ => 0.0,
        };
        RateLimiter {
            interval,
            next: Mutex::new(None),
        }
    }

    pub fn from_value(v: &Value) -> RateLimiter {
        RateLimiter::new(py::as_f64(v))
    }

    pub fn wait(&self) {
        if self.interval == 0.0 {
            return;
        }
        let now = Instant::now();
        let slot = {
            let mut next = self.next.lock().unwrap_or_else(|p| p.into_inner());
            let slot = match *next {
                Some(n) if n > now => n,
                _ => now,
            };
            *next = Some(slot + Duration::from_secs_f64(self.interval));
            slot
        };
        if slot > now {
            std::thread::sleep(slot - now);
        }
    }
}

/// `call_with_auth`: request_json with auth headers; on 401 refreshes the token once and retries.
#[allow(clippy::too_many_arguments)]
pub fn call_with_auth(
    method: &str,
    url: &str,
    body: Option<&Value>,
    headers: &[(String, String)],
    auth: Option<&Auth>,
    limiter: Option<&RateLimiter>,
    timeout: f64,
    max_retries: u32,
) -> Result<Value> {
    for attempt in 0..2 {
        if let Some(l) = limiter {
            l.wait();
        }
        let mut hdrs = headers.to_vec();
        if let Some(a) = auth {
            for (k, v) in a.headers()? {
                if let Some(slot) = hdrs.iter_mut().find(|(hk, _)| *hk == k) {
                    slot.1 = v;
                } else {
                    hdrs.push((k, v));
                }
            }
        }
        match request_json(method, url, body, &hdrs, timeout, max_retries) {
            Err(e) if e.http_status() == Some(401) && attempt == 0 && auth.is_some() => {
                if let Some(a) = auth {
                    a.invalidate();
                }
            }
            other => return other,
        }
    }
    unreachable!("the loop returns on its second pass") // INFALLIBLE: attempt 1 always returns
}

/// Headers from a config mapping (`headers:`), values as Python's `str()` would send them.
pub fn headers_of(v: &Value) -> Vec<(String, String)> {
    v.as_object()
        .map(|m| {
            m.iter()
                .filter(|(_, v)| !v.is_null())
                .map(|(k, v)| (k.clone(), py::str_of(v)))
                .collect()
        })
        .unwrap_or_default()
}
