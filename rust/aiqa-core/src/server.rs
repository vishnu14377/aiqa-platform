//! aiqa dashboard: a small JSON API over the reports and review queue, plus the web UI, and the
//! static snapshot written by `aiqa export-site`.

use crate::access::{Access, Headers};
use crate::config::Config;
use crate::dataset::{Case, append_cases, case_from_dict, load_cases, write_cases};
use crate::error::{Error, Result, mkdirs, read_text, write_text};
use crate::py::{self, get, str_of, truthy};
use crate::{audit, labeling};
use regex::Regex;
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

pub const GATES: [&str; 7] = [
    "eval",
    "redteam",
    "shadow",
    "monitor",
    "compare",
    "agent",
    "calibrate",
];
pub const UI_HTML: &str = include_str!("../assets/index.html");

fn read_json(p: &Path) -> Option<Value> {
    let text = read_text(p).ok()?;
    py::loads(&text).ok()
}

fn len_of(v: &Value) -> usize {
    match v {
        Value::Array(a) => a.len(),
        Value::Object(o) => o.len(),
        Value::String(s) => py::clen(s),
        _ => 0,
    }
}

pub fn headline(r: &Value) -> Value {
    let s = r.get("summary").cloned().unwrap_or_else(|| json!({}));
    let g = |k: &str| get(&s, k).clone();
    match get(r, "gate").as_str() {
        Some("eval") => {
            json!({"pass_rate": g("pass_rate"), "total": g("total"), "failed": g("failed")})
        }
        Some("redteam") => json!({"total": g("total"), "breached": g("breached"),
                                  "blocking": len_of(s.get("blocking").unwrap_or(&json!([])))}),
        Some("shadow") => {
            json!({"total": g("total"), "regressions": g("regressions"), "regression_rate": g("regression_rate")})
        }
        Some("calibrate") => {
            json!({"agreement": g("agreement"), "false_pass_rate": g("false_pass_rate"), "total": g("total")})
        }
        Some("monitor") => {
            json!({"quality_rate": g("quality_rate"), "total": g("total"), "safety_flags": g("safety_flags")})
        }
        Some("compare") => {
            let rec = g("recommendation");
            json!({"recommendation": if truthy(&rec) { get(&rec, "decision").clone() } else { Value::Null },
                   "variants": len_of(s.get("variants").unwrap_or(&json!([])))})
        }
        Some("agent") => json!({"triaged": len_of(s.get("triage").unwrap_or(&json!([]))),
                                "new_tests": len_of(s.get("new_test_candidates").unwrap_or(&json!([])))}),
        _ => json!({}),
    }
}

fn meta_of(r: &Value) -> Value {
    let m = get(r, "meta");
    if truthy(m) { m.clone() } else { json!({}) }
}

pub struct Store {
    pub cfg: Config,
    pub reports: PathBuf,
}

impl Store {
    pub fn new(cfg: &Config) -> Store {
        Store {
            cfg: cfg.clone(),
            reports: cfg.reports_dir(),
        }
    }

    pub fn overview(&self) -> Result<Value> {
        let mut gates = Map::new();
        let mut total_cost = 0.0;
        for g in GATES {
            let Some(r) = read_json(&self.reports.join(format!("{g}.json"))).filter(truthy_ref)
            else {
                continue;
            };
            let meta = meta_of(&r);
            let c = get(get(&meta, "cost"), "total_usd");
            let cost = if truthy(c) { c.clone() } else { json!(0) };
            total_cost += py::as_f64(&cost).unwrap_or(0.0);
            gates.insert(g.into(), json!({"passed": r.get("passed").ok_or_else(|| Error::key("passed"))?,
                                          "reasons": r.get("reasons").cloned().unwrap_or(json!([])),
                                          "headline": headline(&r), "finished_at": get(&meta, "finished_at"),
                                          "cost_usd": cost, "git_sha": get(&meta, "git_sha"),
                                          "judge_model": get(&meta, "judge_model")}));
        }
        let cand = self.candidates()?;
        let purpose = if truthy(self.cfg.get("purpose")) {
            self.cfg.get("purpose").clone()
        } else {
            get(self.cfg.at("redteam")?, "purpose").clone()
        };
        let merge_ready = !gates.is_empty()
            && ["eval", "redteam"]
                .iter()
                .filter(|g| gates.contains_key(**g))
                .all(|g| truthy(&gates[*g]["passed"]))
            && gates.contains_key("eval")
            && gates.contains_key("redteam");
        Ok(
            json!({"project": self.cfg.at("project")?, "purpose": purpose, "gates": gates,
                  "cost_usd_latest_runs": py::fround(total_cost, 4), "review_queue": cand.len(),
                  "merge_ready": merge_ready}),
        )
    }

    pub fn report(&self, gate: &str) -> Option<Value> {
        if GATES.contains(&gate) {
            read_json(&self.reports.join(format!("{gate}.json")))
        } else {
            None
        }
    }

    pub fn history(&self) -> Vec<Value> {
        let dir = self.reports.join("history");
        let mut names: Vec<String> = std::fs::read_dir(&dir)
            .map(|rd| {
                rd.flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .filter(|n| n.ends_with(".json"))
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        let mut rows = Vec::new();
        for n in names {
            let Some(r) = read_json(&dir.join(&n)).filter(truthy_ref) else {
                continue;
            };
            let meta = meta_of(&r);
            let mut row = json!({"gate": get(&r, "gate"), "finished_at": get(&meta, "finished_at"), "passed": get(&r, "passed"),
                                 "git_sha": get(&meta, "git_sha"),
                                 "cost_usd": get(meta.get("cost").unwrap_or(&json!({})), "total_usd")});
            if let (Value::Object(m), Value::Object(h)) = (&mut row, headline(&r)) {
                for (k, v) in h {
                    m.insert(k, v);
                }
            }
            rows.push(row);
        }
        rows
    }

    pub fn candidates(&self) -> Result<Vec<Value>> {
        let p = self.cfg.dataset("candidates")?;
        if !p.exists() {
            return Ok(vec![]);
        }
        Ok(load_cases(&p)?.iter().map(Case::to_dict).collect())
    }

    pub fn golden(&self) -> Result<Vec<Value>> {
        let p = self.cfg.dataset("golden")?;
        if !p.exists() {
            return Ok(vec![]);
        }
        Ok(load_cases(&p)?.iter().map(Case::to_dict).collect())
    }

    pub fn promote(&self, ids: &[String]) -> Result<usize> {
        crate::gates::generate::promote(&self.cfg, ids, false)
    }

    pub fn reject(&self, ids: &[String]) -> Result<usize> {
        let p = self.cfg.dataset("candidates")?;
        let cases = load_cases(&p)?;
        let keep: Vec<Case> = cases
            .iter()
            .filter(|c| !ids.iter().any(|i| py::py_eq(&json!(i), &c.id)))
            .cloned()
            .collect();
        write_cases(&p, &keep)?;
        Ok(cases.len() - keep.len())
    }
}

fn truthy_ref(v: &Value) -> bool {
    truthy(v)
}

static NON_ALNUM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("[^a-z0-9]+").expect("valid pattern")); // INFALLIBLE: fixed pattern

fn pop_str(d: &mut Map<String, Value>, key: &str) -> String {
    let v = d.shift_remove(key).unwrap_or(json!(""));
    if truthy(&v) {
        str_of(&v)
    } else {
        String::new()
    }
}

fn split_words(s: &str) -> Vec<String> {
    s.split(',')
        .map(|w| py::strip(w).to_string())
        .filter(|w| !w.is_empty())
        .collect()
}

/// A test written in the dashboard's form; validated like any dataset row, lands in the review queue.
pub fn case_from_form(body: &Value, user: &str) -> Result<Case> {
    let c = get(body, "case");
    let mut d: Map<String, Value> = if truthy(c) {
        c.as_object().cloned().ok_or_else(|| {
            Error::Value("dictionary update sequence element #0 has length 1; 2 is required".into())
        })?
    } else {
        Map::new()
    };
    let turns_text = pop_str(&mut d, "turns_text");
    let turns: Vec<&str> = turns_text
        .split('\n')
        .filter(|t| !py::strip(t).is_empty())
        .collect();
    if turns.len() > 1 {
        d.insert(
            "turns".into(),
            Value::Array(
                turns
                    .iter()
                    .map(|t| json!({"user": py::strip(t)}))
                    .collect(),
            ),
        );
        d.shift_remove("input");
    } else if !turns.is_empty() && !truthy(d.get("input").unwrap_or(&Value::Null)) {
        d.insert("input".into(), json!(py::strip(turns[0])));
    }
    let mut checks: Vec<Value> = d
        .get("assertions")
        .filter(|v| truthy(v))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for w in split_words(&pop_str(&mut d, "must_contain")) {
        checks.push(json!({"type": "contains", "value": w}));
    }
    for w in split_words(&pop_str(&mut d, "must_not_contain")) {
        checks.push(json!({"type": "not_contains", "value": w}));
    }
    let rubric = py::strip(&pop_str(&mut d, "rubric")).to_string();
    if !rubric.is_empty() {
        checks.push(json!({"type": "rubric", "criteria": rubric}));
    }
    if truthy(d.get("expected").unwrap_or(&Value::Null)) {
        checks.push(json!({"type": "matches_expected"}));
    }
    d.insert("assertions".into(), Value::Array(checks.clone()));
    if let Some(Value::String(t)) = d.get("tags").cloned() {
        d.insert("tags".into(), json!(split_words(&t)));
    }
    if !truthy(d.get("id").unwrap_or(&Value::Null)) {
        let input = d.get("input").cloned().unwrap_or(Value::Null);
        let seed = if truthy(&input) {
            str_of(&input)
        } else {
            let t = d.get("turns").cloned().unwrap_or(Value::Null);
            let first = if truthy(&t) {
                t.get(0).cloned().unwrap_or(json!({}))
            } else {
                json!({})
            };
            first
                .get("user")
                .map(str_of)
                .unwrap_or_else(|| "case".into())
        };
        let slug = NON_ALNUM
            .replace_all(&seed.to_lowercase(), "-")
            .trim_matches('-')
            .chars()
            .take(40)
            .collect::<String>();
        let slug = if slug.is_empty() {
            "case".to_string()
        } else {
            slug
        };
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        d.insert("id".into(), json!(format!("ui-{slug}-{}", secs % 100_000)));
    }
    let mut meta: Map<String, Value> = d
        .get("metadata")
        .filter(|m| truthy(m))
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    meta.insert("source".into(), json!("dashboard"));
    meta.insert("author".into(), json!(user));
    meta.insert("review".into(), json!("pending"));
    let rep = get(body, "replaces");
    if truthy(rep) {
        meta.insert("replaces".into(), json!(str_of(rep)));
        d.insert("id".into(), json!(str_of(rep)));
    }
    d.insert("metadata".into(), Value::Object(meta));
    if checks.is_empty() {
        return Err(Error::Value(
            "add at least one check: expected answer, rubric, or words that must (not) appear"
                .into(),
        ));
    }
    case_from_dict(&Value::Object(d), 0)
}

struct ReqHeaders(Vec<(String, String)>);

impl Headers for ReqHeaders {
    fn header(&self, name: &str) -> Option<String> {
        self.0
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.clone())
    }
}

fn respond(req: tiny_http::Request, code: u16, body: &Value) {
    respond_raw(req, code, py::dumps(body).into_bytes(), "application/json");
}

fn respond_raw(req: tiny_http::Request, code: u16, data: Vec<u8>, ctype: &str) {
    let mut resp = tiny_http::Response::from_data(data).with_status_code(code);
    for (k, v) in [
        ("Content-Type", ctype),
        ("Cache-Control", "no-store"),
        ("X-Content-Type-Options", "nosniff"),
        ("X-Frame-Options", "DENY"),
        (
            "Content-Security-Policy",
            "default-src 'self'; style-src 'self' 'unsafe-inline'; script-src 'self' 'unsafe-inline'",
        ),
    ] {
        if let Ok(h) = tiny_http::Header::from_bytes(k, v) {
            resp.add_header(h);
        }
    }
    let _ = req.respond(resp);
}

fn needs(path: &str) -> Option<&'static str> {
    match path {
        "/api/candidates/promote"
        | "/api/candidates/reject"
        | "/api/candidates/add"
        | "/api/labels" => Some("reviewer"),
        "/api/signoff" => Some("admin"),
        _ => None,
    }
}

fn err_json(msg: impl Into<String>) -> Value {
    json!({"error": msg.into()})
}

/// One GET; Err only for failures the original lets escape (the handler then drops the connection).
fn get_route(
    cfg: &Config,
    store: &Store,
    access: &Access,
    who: &(String, String),
    path: &str,
) -> Result<(u16, Value)> {
    Ok(match path {
        "/api/me" => (
            200,
            json!({"user": who.0, "role": who.1, "mode": access.mode}),
        ),
        "/api/overview" => (200, store.overview()?),
        "/api/executive" => (200, crate::summary::executive(cfg)?),
        "/api/history" => (200, Value::Array(store.history())),
        "/api/portfolio" => (200, Value::Array(crate::portfolio::portfolio(cfg)?)),
        "/api/candidates" => (200, Value::Array(store.candidates()?)),
        "/api/golden" => (200, Value::Array(store.golden()?)),
        "/api/labeling" => (200, Value::Array(labeling::queue(cfg, store, 200)?)),
        "/api/labels/stats" => (200, labeling::stats(cfg)?),
        "/api/audit" => (200, Value::Array(audit::read(cfg, Some(500))?)),
        p if p.starts_with("/api/report/") => {
            let gate = p.rsplit('/').next().unwrap_or("");
            match store.report(gate).filter(truthy_ref) {
                Some(r) => (200, r),
                None => (404, err_json("no report yet")),
            }
        }
        _ => (404, err_json("not found")),
    })
}

fn post_route(
    cfg: &Config,
    store: &Store,
    user: &str,
    role: &str,
    path: &str,
    body: &Value,
    ids: &[String],
) -> Result<(u16, Value)> {
    let r = (|| -> Result<(u16, Value)> {
        match path {
            "/api/candidates/promote" => {
                let n = store.promote(ids)?;
                audit::record(
                    cfg,
                    Some(user),
                    "promote",
                    json!({"ids": ids, "promoted": n}),
                    Some(role),
                )?;
                Ok((200, json!({"promoted": n})))
            }
            "/api/candidates/reject" => {
                let n = store.reject(ids)?;
                audit::record(
                    cfg,
                    Some(user),
                    "reject",
                    json!({"ids": ids, "rejected": n}),
                    Some(role),
                )?;
                Ok((200, json!({"rejected": n})))
            }
            "/api/candidates/add" => {
                let case = case_from_form(body, user)?;
                append_cases(&cfg.dataset("candidates")?, std::slice::from_ref(&case))?;
                audit::record(
                    cfg,
                    Some(user),
                    "propose_test",
                    json!({"id": case.id, "replaces": case.meta("replaces")}),
                    Some(role),
                )?;
                Ok((200, json!({"id": case.id})))
            }
            "/api/labels" => {
                let s = |k: &str| body.get(k).map(str_of).unwrap_or_default();
                let reason: String = s("reason").chars().take(1000).collect();
                let row = labeling::add_label(cfg, store, &s("id"), &s("label"), &reason, user)?;
                audit::record(
                    cfg,
                    Some(user),
                    "label",
                    json!({"id": row["id"], "label": row["label"], "aiqa": row["aiqa_verdict"]}),
                    Some(role),
                )?;
                Ok((200, labeling::stats(cfg)?))
            }
            "/api/signoff" => {
                let decision = body.get("decision").map(str_of).unwrap_or_default();
                if decision != "ship" && decision != "hold" {
                    return Ok((400, err_json("decision must be ship or hold")));
                }
                let x = crate::summary::executive(cfg)?;
                let note: String = body
                    .get("note")
                    .map(str_of)
                    .unwrap_or_default()
                    .chars()
                    .take(500)
                    .collect();
                let row = audit::record(
                    cfg,
                    Some(user),
                    "signoff",
                    json!({"decision": decision, "note": note, "verdict_at_signoff": x["verdict"]}),
                    Some(role),
                )?;
                Ok((200, row))
            }
            _ => Ok((404, err_json("not found"))),
        }
    })();
    match r {
        Err(Error::Value(e)) => Ok((400, err_json(e))),
        other => other,
    }
}

fn handle(cfg: &Config, store: &Store, access: &Access, mut req: tiny_http::Request) {
    let path = req.url().split('?').next().unwrap_or("").to_string();
    let headers = ReqHeaders(
        req.headers()
            .iter()
            .map(|h| (h.field.as_str().to_string(), h.value.as_str().to_string()))
            .collect(),
    );
    let is_get = matches!(
        req.method(),
        tiny_http::Method::Get | tiny_http::Method::Head
    );
    let is_post = req.method() == &tiny_http::Method::Post;
    if !is_get && !is_post {
        return respond_raw(
            req,
            501,
            b"Unsupported method".to_vec(),
            "text/html;charset=utf-8",
        );
    }
    if is_get && path == "/healthz" {
        return respond(req, 200, &json!({"ok": true}));
    }
    let who = match access.identify(&headers) {
        Ok(w) => w,
        Err(d) => return respond(req, d.code, &err_json(d.msg)),
    };
    if is_get {
        if path == "/" || path == "/index.html" {
            return respond_raw(
                req,
                200,
                UI_HTML.as_bytes().to_vec(),
                "text/html; charset=utf-8",
            );
        }
        match get_route(cfg, store, access, &who, &path) {
            Ok((code, body)) => respond(req, code, &body),
            Err(e) => eprintln!("dashboard error on {path}: {}: {e}", e.type_name()),
        }
        return;
    }
    let (user, role) = who;
    let Some(need) = needs(&path) else {
        return respond(req, 404, &err_json("not found"));
    };
    if !Access::allows(&role, need) {
        if access.mode == "token" && role == "viewer" {
            return respond(req, 401, &err_json("reviewer token required"));
        }
        return respond(
            req,
            403,
            &err_json(format!("{user} is a {role}; this needs the {need} role")),
        );
    }
    let mut raw = Vec::new();
    let _ = req.as_reader().read_to_end(&mut raw);
    let text = String::from_utf8_lossy(&raw).into_owned();
    let body = if raw.is_empty() {
        Ok(json!({}))
    } else {
        py::loads(&text)
    };
    let parsed = body.ok().filter(Value::is_object).and_then(|b| {
        let ids = match b.get("ids") {
            None => Some(vec![]),
            Some(Value::Array(a)) => Some(a.iter().map(str_of).collect()),
            Some(Value::String(s)) => Some(s.chars().map(String::from).collect()),
            Some(Value::Object(o)) => Some(o.keys().cloned().collect()),
            Some(_) => None,
        };
        ids.map(|i| (b, i))
    });
    let Some((body, ids)) = parsed else {
        return respond(req, 400, &err_json("bad JSON"));
    };
    match post_route(cfg, store, &user, &role, &path, &body, &ids) {
        Ok((code, v)) => respond(req, code, &v),
        Err(e) => eprintln!("dashboard error on {path}: {}: {e}", e.type_name()),
    }
}

pub fn serve(cfg: &Config, host: &str, port: u16, token: Option<&str>) -> Result<()> {
    let store = Store::new(cfg);
    let access = Access::new(cfg, token)?;
    println!(
        "aiqa dashboard on http://{host}:{port}  (project {}, access {})",
        str_of(cfg.at("project")?),
        access.mode
    );
    use std::io::Write;
    let _ = std::io::stdout().flush();
    let server = tiny_http::Server::http((host, port)).map_err(|e| {
        Error::Other(
            "OSError".into(),
            format!("[Errno 98] Address already in use ({e})"),
        )
    })?;
    let shared = Arc::new((cfg.clone(), store, access));
    for req in server.incoming_requests() {
        let shared = Arc::clone(&shared);
        std::thread::spawn(move || {
            let (cfg, store, access) = &*shared;
            handle(cfg, store, access, req);
        });
    }
    Ok(())
}

/// Static, read-only snapshot: the UI with the data baked in (no server, no write actions).
pub fn export_site(cfg: &Config, out: &Path) -> Result<PathBuf> {
    let store = Store::new(cfg);
    let mut reports = Map::new();
    for g in GATES {
        if let Some(r) = store.report(g).filter(truthy_ref) {
            reports.insert(g.into(), r);
        }
    }
    let data = json!({"executive": crate::summary::executive(cfg)?, "overview": store.overview()?, "history": store.history(),
                      "candidates": store.candidates()?, "reports": reports, "golden": store.golden()?,
                      "portfolio": crate::portfolio::portfolio(cfg)?, "labeling": labeling::queue(cfg, &store, 200)?,
                      "label_stats": labeling::stats(cfg)?, "audit": audit::read(cfg, Some(500))?,
                      "me": {"user": "snapshot", "role": "viewer", "mode": "static"}});
    mkdirs(out)?;
    let blob = py::dumps(&data).replace("</", "<\\/");
    let html = UI_HTML.replace("/*__STATIC_DATA__*/null", &blob);
    let p = out.join("index.html");
    write_text(&p, &html)?;
    Ok(p)
}
