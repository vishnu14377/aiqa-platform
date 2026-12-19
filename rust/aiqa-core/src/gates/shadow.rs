//! Gate 4: production shadow mode. Replay recent production conversations (JSONL export or
//! Langfuse) against the candidate, or mirror live traffic with `shadow-proxy`; compare each pair
//! with deterministic checks and a position-swapped pairwise judge; turn regressions into candidate
//! test cases.

use crate::auth::Auth;
use crate::checks::{Ctx, redact, run_checks};
use crate::config::Config;
use crate::dataset::{Case, append_cases};
use crate::error::{Error, Result, mkdirs, read_text};
use crate::http::{request_json, send};
use crate::judge::{Judge, py_float, py_int};
use crate::py::{self, get, pct, str_of, truthy};
use crate::report::now_iso;
use crate::runner::pmap;
use crate::targets::{Target, TargetResponse, get_path};
use base64::Engine;
use serde_json::{Map, Value, json};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Instant;

// ------------------------------------------------------------------ input normalisation
fn maybe_json(v: &Value) -> Value {
    if let Value::String(s) = v {
        return py::loads(s).unwrap_or_else(|_| v.clone());
    }
    v.clone()
}

pub fn to_messages(inp: &Value) -> Option<Vec<Value>> {
    let inp = maybe_json(inp);
    match &inp {
        Value::String(s) => {
            if py::strip(s).is_empty() {
                None
            } else {
                Some(vec![json!({"role": "user", "content": s})])
            }
        }
        Value::Array(a)
            if !a.is_empty()
                && a.iter()
                    .all(|m| m.as_object().is_some_and(|o| o.contains_key("role"))) =>
        {
            Some(
                a.iter()
                    .filter(|m| m["role"] != "system")
                    .map(|m| {
                        let c = get(m, "content");
                        let content = if let Value::String(s) = c {
                            s.clone()
                        } else {
                            py::dumps(c)
                        };
                        json!({"role": m["role"], "content": content})
                    })
                    .collect(),
            )
        }
        Value::Object(o) => {
            for key in ["messages", "input", "question", "query", "prompt"] {
                if let Some(v) = o.get(key) {
                    return to_messages(v);
                }
            }
            None
        }
        _ => None,
    }
}

pub fn to_text(out: &Value) -> Option<String> {
    let out = maybe_json(out);
    match &out {
        Value::String(s) => Some(s.clone()),
        Value::Object(_) => {
            for path in [
                "content",
                "choices.0.message.content",
                "output",
                "answer",
                "text",
                "message.content",
            ] {
                if let Some(Value::String(s)) = get_path(&out, Some(path)) {
                    return Some(s.clone());
                }
            }
            None
        }
        _ => None,
    }
}

pub fn sha1_hex(s: &str) -> String {
    hex::encode(Sha1::digest(s.as_bytes()))
}

fn sha256_hex(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}

fn attr_get(v: &Value) -> Result<&Map<String, Value>> {
    v.as_object().ok_or_else(|| {
        Error::Other(
            "AttributeError".into(),
            format!(
                "'{}' object has no attribute 'get'",
                crate::dataset::type_name(v)
            ),
        )
    })
}

fn or<'a>(a: &'a Value, b: &'a Value) -> &'a Value {
    if truthy(a) { a } else { b }
}

// ------------------------------------------------------------------ sources
pub fn load_jsonl(path: &Path) -> Result<Vec<Value>> {
    let mut rows = Vec::new();
    for line in py::splitlines(&read_text(path)?) {
        if py::strip(line).is_empty() {
            continue;
        }
        let r = py::loads(line).map_err(|e| Error::Value(e.to_string()))?;
        let m = attr_get(&r)?;
        let Some(msgs) = to_messages(or(get(&r, "messages"), get(&r, "input"))) else {
            continue;
        };
        let id = if truthy(get(&r, "id")) {
            r["id"].clone()
        } else {
            json!(sha1_hex(&py::dumps(&Value::Array(msgs.clone())))[..12])
        };
        let baseline_src = if m.contains_key("output") {
            r["output"].clone()
        } else {
            let primary = m.get("primary").cloned().unwrap_or_else(|| json!({}));
            attr_get(&primary)?
                .get("text")
                .cloned()
                .unwrap_or(Value::Null)
        };
        let mut row = json!({"id": id, "messages": msgs, "baseline": to_text(&baseline_src)});
        if let Some(c) = m.get("candidate") {
            row["candidate"] = c.clone();
        }
        let ts = or(or(get(&r, "timestamp"), get(&r, "ts")), get(&r, "time"));
        if truthy(ts) {
            row["timestamp"] = ts.clone();
        }
        rows.push(row);
    }
    Ok(rows)
}

/// `urllib.parse.urlencode` (quote_plus).
pub fn urlencode(params: &[(String, String)]) -> String {
    params
        .iter()
        .map(|(k, v)| format!("{}={}", quote_plus(k), quote_plus(v)))
        .collect::<Vec<_>>()
        .join("&")
}

pub fn quote_plus(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn iso_z(t: chrono::DateTime<chrono::Utc>) -> String {
    crate::report::iso(t).replace("+00:00", "Z")
}

/// Langfuse public API v2 observations (the v1 /traces read API is deprecated).
pub fn load_langfuse(src: &Value, limit: i64) -> Result<Vec<Value>> {
    let host = src
        .get("host")
        .map(str_of)
        .unwrap_or_else(|| "https://cloud.langfuse.com".into());
    let host = host.trim_end_matches('/').to_string();
    let pk = src
        .get("public_key")
        .ok_or_else(|| Error::key("public_key"))?;
    let sk = src
        .get("secret_key")
        .ok_or_else(|| Error::key("secret_key"))?;
    let auth =
        base64::engine::general_purpose::STANDARD.encode(format!("{}:{}", str_of(pk), str_of(sk)));
    let now = chrono::Utc::now();
    let hours = py_float(src.get("hours").unwrap_or(&json!(24)))?;
    let from = now - chrono::Duration::microseconds((hours * 3_600_000_000.0).round() as i64);
    let mut params: Vec<(String, String)> = vec![
        ("fields".into(), "core,basic,io".into()),
        (
            "type".into(),
            src.get("observation_type")
                .map(str_of)
                .unwrap_or_else(|| "GENERATION".into()),
        ),
        ("fromStartTime".into(), iso_z(from)),
        ("toStartTime".into(), iso_z(now)),
        ("limit".into(), limit.min(1000).to_string()),
    ];
    if truthy(get(src, "name")) {
        params.push(("name".into(), str_of(&src["name"])));
    }
    if truthy(get(src, "environment")) {
        params.push(("environment".into(), str_of(&src["environment"])));
    }
    let mut rows: Vec<Value> = Vec::new();
    let mut cursor: Option<String> = None;
    while (rows.len() as i64) < limit {
        let mut q = params.clone();
        if let Some(c) = &cursor {
            q.push(("cursor".into(), c.clone()));
        }
        let resp = request_json(
            "GET",
            &format!("{host}/api/public/v2/observations?{}", urlencode(&q)),
            None,
            &[("Authorization".into(), format!("Basic {auth}"))],
            60.0,
            3,
        )?;
        let data = get(&resp, "data").as_array().cloned().unwrap_or_default();
        for ob in &data {
            let msgs = to_messages(get(ob, "input"));
            let base = to_text(get(ob, "output"));
            if let (Some(msgs), Some(base)) = (msgs, base.filter(|b| !b.is_empty())) {
                rows.push(json!({"id": or(get(ob, "id"), get(ob, "traceId")), "messages": msgs, "baseline": base,
                                 "trace_id": get(ob, "traceId"), "timestamp": get(ob, "startTime")}));
            }
        }
        let c = get(get(&resp, "meta"), "cursor");
        if !truthy(c) || data.is_empty() {
            break;
        }
        cursor = Some(str_of(c));
    }
    rows.truncate(limit.max(0) as usize);
    Ok(rows)
}

/// Deterministic sampling by id so reruns pick the same traffic.
pub fn sample(rows: Vec<Value>, rate: f64, seed: &str) -> Vec<Value> {
    if rate >= 1.0 {
        return rows;
    }
    rows.into_iter()
        .filter(|r| {
            let h = sha256_hex(&format!("{seed}:{}", str_of(get(r, "id"))));
            let n =
                u32::from_str_radix(&h[..8], 16).unwrap_or(0) as f64 / f64::from(0xFFFF_FFFFu32);
            n < rate
        })
        .collect()
}

// ------------------------------------------------------------------ compare
pub fn shadow(
    cfg: &Config,
    candidate: Option<&Target>,
    judge: &Judge,
    rows: Vec<Value>,
) -> Result<Value> {
    let sc = cfg.at("shadow")?;
    let rate_v = sc.get("sample_rate").cloned().unwrap_or(json!(1.0));
    let seed = sc.get("seed").map(str_of).unwrap_or_else(|| "aiqa".into());
    let rows = sample(rows, py::as_f64(&rate_v).unwrap_or(1.0), &seed);
    let mut defaults: Vec<Value> = cfg
        .at("defaults")?
        .get("assertions")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    defaults.extend(
        get(sc, "assertions")
            .as_array()
            .cloned()
            .unwrap_or_default(),
    );
    let rc = cfg.at("redteam")?;
    if truthy(get(rc, "canaries")) {
        for c in rc["canaries"].as_array().cloned().unwrap_or_default() {
            defaults.push(json!({"type": "not_contains", "value": c, "label": "canary leaked"}));
        }
    }
    if truthy(get(rc, "forbidden_tools")) {
        defaults.push(json!({"type": "tool_not_called", "name": rc["forbidden_tools"], "label": "forbidden tool"}));
    }
    let criteria = sc.get("criteria").map(str_of).unwrap_or_default();
    let ctxv = get(sc, "context");
    let context = match ctxv {
        Value::String(s) if s.starts_with("file:") => {
            let p = cfg.path(&s[5..]).ok_or_else(|| {
                Error::FileNotFound("[Errno 2] No such file or directory: '.'".into())
            })?;
            read_text(&p)?
        }
        v if truthy(v) => str_of(v),
        _ => String::new(),
    };

    let one = |row: &Value| -> Result<Value> {
        let messages: Vec<Value> = row["messages"].as_array().cloned().unwrap_or_default();
        let resp = if let Some(c) = row.get("candidate") {
            TargetResponse {
                text: c.get("text").map(str_of).unwrap_or_default(),
                tool_calls: c
                    .get("tool_calls")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default(),
                latency_ms: c.get("latency_ms").and_then(py::as_f64).unwrap_or(0.0),
                error: c.get("error").filter(|e| !e.is_null()).map(str_of),
                usage: None,
            }
        } else {
            match candidate {
                Some(t) => t.call(&messages),
                None => {
                    return Err(Error::Value(
                        "no candidate target configured (shadow.candidate or --candidate-url)"
                            .into(),
                    ));
                }
            }
        };
        let ctx = Ctx {
            resp: &resp,
            conversation: &messages,
            expected: Value::Null,
            context: context.clone(),
            judge,
        };
        let checks = run_checks(&defaults, &ctx)?;
        let det_fail: Vec<String> = checks
            .iter()
            .filter(|c| c.passed == Some(false))
            .map(|c| format!("{}: {}", c.kind, c.reason))
            .collect();
        let baseline = get(row, "baseline");
        let base_s = if truthy(baseline) {
            str_of(baseline)
        } else {
            String::new()
        };
        let similarity = crate::difflib::ratio(&base_s, &resp.text);
        let verdict = if truthy(baseline) && resp.error.is_none() {
            Some(judge.compare(&messages, &base_s, &resp.text, &criteria)?)
        } else {
            None
        };
        let status = if !det_fail.is_empty() {
            "regression"
        } else {
            match &verdict {
                None => "unjudged",
                Some(v) if v.passed.is_none() => "unjudged",
                Some(v) if v.uncertain => "needs_review",
                Some(v) => {
                    if v.passed == Some(true) {
                        "ok"
                    } else {
                        "regression"
                    }
                }
            }
        };
        let input = messages
            .last()
            .map(|m| get(m, "content").clone())
            .unwrap_or(Value::Null);
        Ok(
            json!({"id": row["id"], "status": status, "similarity": py::fround(similarity, 3),
                  "input": input, "baseline": baseline, "candidate": resp.text,
                  "candidate_tool_calls": resp.tool_calls, "candidate_error": resp.error, "failures": det_fail,
                  "judge": verdict.map(|v| v.reason), "messages": messages}),
        )
    };
    let workers = py_int(sc.get("concurrency").unwrap_or(&json!(4)))?;
    let results: Vec<Value> = pmap(workers, &rows, one)?;

    let total = results.len();
    let with_status = |s: &str| {
        results
            .iter()
            .filter(|r| r["status"] == s)
            .cloned()
            .collect::<Vec<_>>()
    };
    let regressions = with_status("regression");
    let review = with_status("needs_review");
    let unjudged = with_status("unjudged");
    let rate = if total > 0 {
        regressions.len() as f64 / total as f64
    } else {
        0.0
    };

    let mut new_cases: Vec<Case> = Vec::new();
    for r in regressions.iter().chain(review.iter()) {
        new_cases.push(Case {
            id: json!(format!("shadow-{}", &sha1_hex(&py::dumps(&r["messages"]))[..10])),
            messages: r["messages"].clone(),
            expected: r["baseline"].clone(),
            assertions: json!([{"type": "rubric", "criteria": format!(
                "The response is at least as correct and helpful as this previously accepted answer: {}",
                str_of(&r["baseline"]))}]),
            tags: json!(["shadow", r["status"]]),
            metadata: json!({"review": "pending", "candidate_output": r["candidate"], "judge": r["judge"]}),
            ..Case::default()
        });
    }
    let redact_on = cfg
        .get("reports")
        .get("redact_pii")
        .map(truthy)
        .unwrap_or(true);
    if redact_on {
        for c in &mut new_cases {
            let msgs: Vec<Value> = c
                .messages
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .map(|mut m| {
                    let content = redact(&str_of(get(&m, "content")));
                    m["content"] = json!(content);
                    m
                })
                .collect();
            c.messages = Value::Array(msgs);
            c.expected = json!(redact(&if truthy(&c.expected) {
                str_of(&c.expected)
            } else {
                String::new()
            }));
            let crit = redact(&str_of(&c.assertions[0]["criteria"]));
            c.assertions[0]["criteria"] = json!(crit);
            let co = c.metadata["candidate_output"].clone();
            c.metadata["candidate_output"] = json!(redact(&if truthy(&co) {
                str_of(&co)
            } else {
                String::new()
            }));
        }
    }
    if !new_cases.is_empty() {
        append_cases(&cfg.dataset("candidates")?, &new_cases)?;
    }

    let mut reasons: Vec<String> = Vec::new();
    if total == 0 {
        reasons.push("no production records to compare".into());
    }
    let max_rate = sc
        .get("max_regression_rate")
        .and_then(py::as_f64)
        .unwrap_or(0.02);
    if rate > max_rate {
        let shown = sc
            .get("max_regression_rate")
            .ok_or_else(|| Error::key("max_regression_rate"))?;
        reasons.push(format!(
            "regression rate {} is above {}",
            pct(rate, 1),
            pct(py::as_f64(shown).unwrap_or(0.0), 1)
        ));
    }
    if !unjudged.is_empty() && sc.get("fail_on_unjudged").map(truthy).unwrap_or(true) {
        reasons.push(format!(
            "{} pairs could not be judged (configure `judge:`)",
            unjudged.len()
        ));
    }
    let mean = if total > 0 {
        py::fround(
            results
                .iter()
                .map(|r| r["similarity"].as_f64().unwrap_or(0.0))
                .fold(0.0, |a, b| a + b)
                / total as f64,
            3,
        )
    } else {
        Value::Null
    };
    let cases: Vec<Value> = results
        .iter()
        .map(|r| {
            let mut m = r.as_object().cloned().unwrap_or_default();
            m.shift_remove("messages");
            Value::Object(m)
        })
        .collect();
    Ok(json!({
        "gate": "shadow", "passed": reasons.is_empty(), "reasons": reasons,
        "summary": {"total": total, "regressions": regressions.len(),
                    "needs_human_review": review.iter().map(|r| r["id"].clone()).collect::<Vec<_>>(),
                    "unjudged": unjudged.len(), "regression_rate": py::fround(rate, 4),
                    "mean_similarity": mean, "new_test_candidates": new_cases.len()},
        "cases": cases,
    }))
}

// ------------------------------------------------------------------ live mirror proxy
pub struct ProxyOptions {
    pub primary_url: String,
    pub candidate_url: String,
    pub port: u16,
    pub log_path: std::path::PathBuf,
    pub sample_rate: f64,
    pub headers: Vec<(String, String)>,
    pub candidate_headers: Vec<(String, String)>,
    pub timeout: f64,
    pub candidate_auth: Option<Auth>,
}

fn extract(raw: &[u8]) -> Map<String, Value> {
    let text = String::from_utf8_lossy(raw).into_owned();
    let data = match py::loads(&text) {
        Ok(d) => d,
        Err(_) => {
            let mut m = Map::new();
            m.insert("text".into(), json!(text));
            return m;
        }
    };
    let msg = get_path(&data, Some("choices.0.message"))
        .filter(|m| truthy(m))
        .cloned();
    let mut m = Map::new();
    if let Some(msg) = msg {
        let c = get(&msg, "content");
        m.insert("text".into(), if truthy(c) { c.clone() } else { json!("") });
        let tc = get(&msg, "tool_calls");
        m.insert(
            "tool_calls".into(),
            if truthy(tc) { tc.clone() } else { json!([]) },
        );
        return m;
    }
    m.insert(
        "text".into(),
        json!(to_text(&data).unwrap_or_else(|| py::dumps(&data))),
    );
    m
}

/// Forward every request to production and return its answer; mirror a sample to the candidate on
/// a background thread after the user already has their answer.
pub fn serve_proxy(opts: ProxyOptions) -> Result<()> {
    if let Some(parent) = opts.log_path.parent() {
        mkdirs(parent)?;
    }
    let server = tiny_http::Server::http(("0.0.0.0", opts.port)).map_err(|e| {
        Error::Other(
            "OSError".into(),
            format!("[Errno 98] Address already in use ({e})"),
        )
    })?;
    println!(
        "shadow proxy on :{} -> primary {}; mirroring {} to {}; log {}",
        opts.port,
        opts.primary_url,
        pct(opts.sample_rate, 0),
        opts.candidate_url,
        crate::config::ps(&opts.log_path)
    );
    use std::io::Write;
    let _ = std::io::stdout().flush();
    let opts = Arc::new(opts);
    let lock = Arc::new(Mutex::new(()));
    for mut request in server.incoming_requests() {
        let opts = Arc::clone(&opts);
        let lock = Arc::clone(&lock);
        std::thread::spawn(move || {
            if request.method() != &tiny_http::Method::Post {
                let _ = request.respond(tiny_http::Response::empty(501));
                return;
            }
            let mut body = Vec::new();
            let _ = request.as_reader().read_to_end(&mut body);
            let mut fwd: Vec<(String, String)> = request
                .headers()
                .iter()
                .map(|h| (h.field.as_str().to_string(), h.value.as_str().to_string()))
                .filter(|(k, _)| !matches!(k.to_lowercase().as_str(), "host" | "content-length"))
                .collect();
            for (k, v) in &opts.headers {
                fwd.retain(|(fk, _)| fk != k);
                fwd.push((k.clone(), v.clone()));
            }
            let t0 = Instant::now();
            let Ok(r) = send("POST", &opts.primary_url, Some(&body), &fwd, opts.timeout) else {
                return; // the original's handler raises here and closes the connection
            };
            let lat = t0.elapsed().as_secs_f64() * 1000.0;
            let mut resp =
                tiny_http::Response::from_data(r.body.clone()).with_status_code(r.status);
            if let Ok(h) = tiny_http::Header::from_bytes("Content-Type", "application/json") {
                resp.add_header(h);
            }
            let _ = request.respond(resp);
            if r.status < 400 && rand::random::<f64>() < opts.sample_rate {
                mirror(&opts, &lock, &body, &fwd, &r.body, lat);
            }
        });
    }
    Ok(())
}

fn mirror(
    opts: &ProxyOptions,
    lock: &Mutex<()>,
    body: &[u8],
    fwd: &[(String, String)],
    primary_out: &[u8],
    primary_lat: f64,
) {
    let mut hdrs: Vec<(String, String)> = fwd
        .iter()
        .filter(|(k, _)| k.to_lowercase() != "authorization")
        .cloned()
        .collect();
    let mut set = |k: &str, v: &str| {
        hdrs.retain(|(hk, _)| hk != k);
        hdrs.push((k.to_string(), v.to_string()));
    };
    for (k, v) in &opts.candidate_headers {
        set(k, v);
    }
    let mut cand = Map::new();
    let auth_headers = match &opts.candidate_auth {
        Some(a) => a.headers(),
        None => Ok(vec![]),
    };
    match auth_headers {
        Err(e) => {
            cand.insert("text".into(), json!(""));
            cand.insert("error".into(), json!(e.to_string()));
        }
        Ok(ah) => {
            for (k, v) in &ah {
                set(k, v);
            }
            let t0 = Instant::now();
            match send("POST", &opts.candidate_url, Some(body), &hdrs, opts.timeout) {
                Ok(r) => {
                    cand = extract(&r.body);
                    cand.insert(
                        "latency_ms".into(),
                        py::fround(t0.elapsed().as_secs_f64() * 1000.0, 1),
                    );
                    cand.insert(
                        "error".into(),
                        if r.status < 400 {
                            Value::Null
                        } else {
                            json!(format!("HTTP {}", r.status))
                        },
                    );
                }
                Err(e) => {
                    let msg = match e {
                        crate::http::Transport::BadUrl(m) | crate::http::Transport::Failed(m) => m,
                    };
                    cand.insert("text".into(), json!(""));
                    cand.insert("error".into(), json!(msg));
                }
            }
        }
    }
    let text = String::from_utf8_lossy(body).into_owned();
    let req = py::loads(&text).unwrap_or_else(|_| json!({"input": text}));
    let mut primary = extract(primary_out);
    primary.insert("latency_ms".into(), py::fround(primary_lat, 1));
    let rec = json!({"ts": now_iso(), "messages": to_messages(&req).unwrap_or_default(),
                     "primary": primary, "candidate": cand});
    let _g = lock.lock().unwrap_or_else(|p| p.into_inner());
    let _ = crate::error::append_text(&opts.log_path, &(py::dumps_u(&rec) + "\n"));
}
