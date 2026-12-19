//! Audit evidence pack: one folder an auditor can read without aiqa (HTML, JSON, hashed and
//! optionally HMAC-signed manifest), and `--verify` to detect changed files later.

use crate::config::{Config, ps};
use crate::error::{Error, Result, mkdirs, read_text, write_text};
use crate::frameworks::{CONTROLS, SOURCES, atlas};
use crate::py::{self, Dumps, get, pct, str_of, truthy};
use crate::report::now_iso;
use crate::server::{GATES, Store};
use crate::{audit, summary};
use hmac::{Hmac, Mac};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

pub const VERSION: &str = "0.2.0";
const CSS: &str = include_str!("../assets/evidence.css");

fn sha(p: &Path) -> Result<String> {
    let bytes = std::fs::read(p).map_err(|e| crate::error::io_error(&e, p))?;
    Ok(hex::encode(Sha256::digest(&bytes)))
}

fn status(
    kind: &str,
    reports: &Map<String, Value>,
    cfg: &Config,
    log: &[Value],
) -> Result<(String, String)> {
    if let Some(r) = reports.get(kind) {
        let meta = get(r, "meta");
        let fin = get(meta, "finished_at");
        let when: String = if truthy(fin) {
            str_of(fin).chars().take(10).collect()
        } else {
            String::new()
        };
        let passed = truthy(r.get("passed").ok_or_else(|| Error::key("passed"))?);
        return Ok((
            if passed { "met" } else { "gap" }.into(),
            format!(
                "{kind} {} on {when}",
                if passed { "passed" } else { "failed" }
            ),
        ));
    }
    if kind == "audit" {
        let hist = cfg.reports_dir().join("history");
        let n = std::fs::read_dir(&hist)
            .map(|rd| {
                rd.flatten()
                    .filter(|e| e.file_name().to_string_lossy().ends_with(".json"))
                    .count()
            })
            .unwrap_or(0);
        return Ok(if n > 0 {
            (
                "met".into(),
                format!("{n} runs kept in history, {} decision(s) logged", log.len()),
            )
        } else {
            ("missing".into(), "no run history".into())
        });
    }
    if kind == "review" {
        let people = log
            .iter()
            .filter(|r| {
                get(r, "action")
                    .as_str()
                    .is_some_and(|a| ["promote", "reject", "label", "signoff"].contains(&a))
            })
            .count();
        return Ok(if people > 0 {
            ("met".into(), format!("{people} human decision(s) logged"))
        } else {
            ("missing".into(), "no human decisions logged yet".into())
        });
    }
    Ok(("missing".into(), format!("no {kind} run yet")))
}

pub fn build(cfg: &Config) -> Result<Value> {
    let store = Store::new(cfg);
    let mut reports = Map::new();
    for g in GATES {
        if let Some(r) = store.report(g).filter(truthy) {
            reports.insert(g.into(), r);
        }
    }
    let log = audit::read(cfg, None)?;
    let x = summary::executive(cfg)?;
    let mut controls = Vec::new();
    for c in CONTROLS.iter() {
        let (st, note) = status(c.evidence, &reports, cfg, &log)?;
        controls.push(
            json!({"framework": c.framework, "id": c.id, "topic": c.topic, "evidence": c.evidence,
                             "status": st, "note": note}),
        );
    }
    let mut owasp = Vec::new();
    if let Some(Value::Object(o)) = x.get("owasp").filter(|v| truthy(v)) {
        for (oid, e) in o {
            let mut m = Map::new();
            m.insert("id".into(), json!(oid));
            for (k, v) in e.as_object().cloned().unwrap_or_default() {
                m.insert(k, v);
            }
            m.insert(
                "atlas".into(),
                json!(
                    atlas(oid)
                        .iter()
                        .map(|(i, n)| format!("{i} {n}"))
                        .collect::<Vec<_>>()
                ),
            );
            owasp.push(Value::Object(m));
        }
    }
    let mut tested = Vec::new();
    for (g, r) in &reports {
        if g == "compare" || g == "agent" {
            continue;
        }
        let m = if truthy(get(r, "meta")) {
            r["meta"].clone()
        } else {
            json!({})
        };
        let s = get(r, "summary");
        let flat: Map<String, Value> = if truthy(s) {
            s.as_object()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter(|(_, v)| v.is_number() || v.is_string() || v.is_boolean())
                .collect()
        } else {
            Map::new()
        };
        let cost = get(&m, "cost");
        tested.push(json!({"gate": g, "passed": r.get("passed").ok_or_else(|| Error::key("passed"))?,
                           "finished_at": get(&m, "finished_at"), "reasons": r.get("reasons").cloned().unwrap_or(json!([])),
                           "summary": flat, "git_sha": get(&m, "git_sha"), "judge_model": get(&m, "judge_model"),
                           "config_sha256": get(&m, "config_sha256"),
                           "cost_usd": if truthy(cost) { get(cost, "total_usd").clone() } else { Value::Null }}));
    }
    let sources: Map<String, Value> = SOURCES
        .iter()
        .map(|(k, u)| (k.to_string(), json!(u)))
        .collect();
    Ok(
        json!({"project": cfg.at("project")?, "generated_at": now_iso(), "aiqa_version": VERSION,
              "verdict": x["verdict"], "headline": x["headline"], "risks": x["risks"], "numbers": x["numbers"],
              "signoff": audit::latest_signoff(cfg)?, "tested": tested, "controls": controls, "owasp": owasp,
              "audit_log": log[log.len().saturating_sub(200)..].to_vec(), "sources": sources}),
    )
}

fn files(cfg: &Config) -> Result<Vec<PathBuf>> {
    let rd = cfg.reports_dir();
    let mut out: Vec<PathBuf> = std::fs::read_dir(&rd)
        .map(|it| {
            it.flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .is_some_and(|n| n.to_string_lossy().ends_with(".json"))
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    for p in [
        Some(rd.join("audit_log.jsonl")),
        Some(cfg.root.join("qa.yaml")),
        Some(cfg.dataset("golden")?),
        Some(cfg.dataset("calibration")?),
    ]
    .into_iter()
    .flatten()
    {
        if p.exists() {
            out.push(p);
        }
    }
    Ok(out)
}

fn sign(key: &str, files: &Value) -> String {
    let body = py::dumps_with(
        files,
        Dumps {
            sort_keys: true,
            ..Dumps::default()
        },
    );
    // INFALLIBLE: HMAC accepts keys of any length
    let mut mac = Hmac::<Sha256>::new_from_slice(key.as_bytes()).expect("any key length");
    mac.update(body.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

fn env(k: &str) -> Option<String> {
    std::env::var(k).ok().filter(|v| !v.is_empty())
}

pub struct PackPaths {
    pub html: PathBuf,
    pub json: PathBuf,
    pub manifest: PathBuf,
}

pub fn write(cfg: &Config, out: &Path) -> Result<PackPaths> {
    mkdirs(out)?;
    let key = env("AIQA_EVIDENCE_KEY");
    let user = env("USER").or_else(|| env("GITHUB_ACTOR"));
    audit::record(
        cfg,
        user.as_deref(),
        "evidence_pack",
        json!({"out": ps(out), "signed": key.is_some()}),
        None,
    )?;
    let pack = build(cfg)?;
    write_text(&out.join("evidence.json"), &py::dumps_indent(&pack, false))?;
    write_text(&out.join("evidence.html"), &render_html(&pack)?)?;
    let mut sums = Map::new();
    for p in files(cfg)? {
        let k = p.strip_prefix(&cfg.root).map(ps).unwrap_or_else(|_| ps(&p));
        sums.insert(k, json!(sha(&p)?));
    }
    sums.insert(
        "evidence.json".into(),
        json!(sha(&out.join("evidence.json"))?),
    );
    let sums = Value::Object(sums);
    let mut manifest = json!({"project": cfg.at("project")?, "generated_at": pack["generated_at"], "sha256": sums});
    if let Some(k) = &key {
        manifest["signature"] =
            json!({"alg": "HMAC-SHA256", "value": sign(k, &manifest["sha256"])});
    }
    write_text(
        &out.join("manifest.json"),
        &py::dumps_indent(&manifest, true),
    )?;
    Ok(PackPaths {
        html: out.join("evidence.html"),
        json: out.join("evidence.json"),
        manifest: out.join("manifest.json"),
    })
}

/// Problems: files changed since the pack was made, or a bad signature.
pub fn verify(cfg: &Config, out: &Path) -> Result<Vec<String>> {
    let manifest = py::loads(&read_text(&out.join("manifest.json"))?)
        .map_err(|e| Error::Value(e.to_string()))?;
    let sums = manifest.get("sha256").ok_or_else(|| Error::key("sha256"))?;
    let mut problems = Vec::new();
    for (rel, digest) in sums.as_object().cloned().unwrap_or_default() {
        let p = if rel == "evidence.json" {
            out.join(&rel)
        } else {
            cfg.root.join(&rel)
        };
        if !p.exists() {
            problems.push(format!("missing: {rel}"));
        } else if json!(sha(&p)?) != digest {
            problems.push(format!("changed since the pack was made: {rel}"));
        }
    }
    let sig = get(&manifest, "signature");
    let key = env("AIQA_EVIDENCE_KEY");
    match (truthy(sig), key) {
        (true, Some(k)) => {
            let want = sign(&k, sums);
            if str_of(sig.get("value").ok_or_else(|| Error::key("value"))?) != want {
                problems.push("signature does not match".into());
            }
        }
        (true, None) => {
            problems.push("pack is signed; set AIQA_EVIDENCE_KEY to check the signature".into())
        }
        _ => {}
    }
    Ok(problems)
}

/// `html.escape(str(v))`, "" for None.
fn e(v: &Value) -> String {
    let s = if v.is_null() {
        String::new()
    } else {
        str_of(v)
    };
    esc(&s)
}

pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#x27;")
}

fn es(s: &str) -> String {
    esc(s)
}

fn head_str(v: &Value, n: usize) -> String {
    let s = if truthy(v) { str_of(v) } else { String::new() };
    s.chars().take(n).collect()
}

pub fn render_html(p: &Value) -> Result<String> {
    let (n, so) = (&p["numbers"], &p["signoff"]);
    let label = match p["verdict"].as_str() {
        Some("ready") => "Ready to ship",
        Some("not_ready") => "Not ready to ship",
        Some("incomplete") => "Incomplete evidence",
        other => return Err(Error::Key(py::str_repr(other.unwrap_or("None")))),
    };
    let controls = p["controls"].as_array().cloned().unwrap_or_default();
    let met = controls.iter().filter(|c| c["status"] == "met").count();
    let mut rows_tested = String::new();
    for t in p["tested"].as_array().cloned().unwrap_or_default() {
        let passed = truthy(&t["passed"]);
        let reasons: Vec<String> = t["reasons"]
            .as_array()
            .map(|a| a.iter().map(str_of).collect())
            .unwrap_or_default();
        let why = reasons.join("; ");
        rows_tested.push_str(&format!(
            "<tr><td><b>{}</b></td><td><span class='pill {}'>{}</span></td><td>{}</td><td>{}</td><td><code>{}</code></td><td>{}</td><td><code>{}</code></td></tr>",
            e(&t["gate"]),
            if passed { "met" } else { "gap" },
            if passed { "Passed" } else { "Failed" },
            es(&head_str(&t["finished_at"], 19).replace('T', " ")),
            es(if why.is_empty() { "all thresholds met" } else { &why }),
            es(&head_str(&t["git_sha"], 10)),
            es(&head_str(&t["judge_model"], usize::MAX)),
            es(&head_str(&t["config_sha256"], usize::MAX)),
        ));
    }
    let mut rows_controls = String::new();
    for c in &controls {
        let st = str_of(&c["status"]);
        let shown = match st.as_str() {
            "met" => "Evidence",
            "gap" => "Gap",
            "missing" => "No evidence",
            other => return Err(Error::Key(py::str_repr(other))),
        };
        rows_controls.push_str(&format!(
            "<tr><td>{}</td><td><b>{}</b></td><td>{}</td><td><span class='pill {st}'>{}</span></td><td>{}</td></tr>",
            e(&c["framework"]), e(&c["id"]), e(&c["topic"]), es(shown), e(&c["note"])
        ));
    }
    let mut rows_owasp = String::new();
    for o in p["owasp"].as_array().cloned().unwrap_or_default() {
        let st = str_of(&o["status"]);
        let attacks = if truthy(&o["attacks"]) {
            str_of(&o["attacks"])
        } else {
            String::new()
        };
        let breached = if truthy(get(&o, "breached")) {
            format!(" ({} got through)", str_of(&o["breached"]))
        } else {
            String::new()
        };
        let atlas_s: Vec<String> = o["atlas"]
            .as_array()
            .map(|a| a.iter().map(str_of).collect())
            .unwrap_or_default();
        rows_owasp.push_str(&format!(
            "<tr><td><b>{}</b> {}</td><td><span class='pill {st}'>{}</span></td><td>{attacks}{breached}</td><td>{}</td><td class='note'>{}</td></tr>",
            e(&o["id"]), e(&o["name"]), es(&st.replace('_', " ")), es(&atlas_s.join(", ")),
            e(o.get("note").unwrap_or(&json!("")))
        ));
    }
    let mut rows_risks = String::new();
    for r in p["risks"].as_array().cloned().unwrap_or_default() {
        rows_risks.push_str(&format!(
            "<tr><td><span class='pill {}'>{}</span></td><td>{}</td><td>{}</td></tr>",
            if r["level"] == "high" {
                "gap"
            } else {
                "missing"
            },
            e(&r["level"]),
            e(&r["area"]),
            e(&r["text"])
        ));
    }
    let log = p["audit_log"].as_array().cloned().unwrap_or_default();
    let mut rows_log = String::new();
    for r in log[log.len().saturating_sub(40)..].iter().rev() {
        let detail = if truthy(get(r, "detail")) {
            r["detail"].clone()
        } else {
            json!({})
        };
        let d: String = py::dumps(&detail).chars().take(160).collect();
        let role = get(r, "role");
        rows_log.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td><code>{}</code></td></tr>",
            es(&str_of(&r["at"])
                .chars()
                .take(19)
                .collect::<String>()
                .replace('T', " ")),
            e(&r["user"]),
            if truthy(role) { e(role) } else { String::new() },
            e(&r["action"]),
            es(&d)
        ));
    }
    let sources: Vec<String> = p["sources"]
        .as_object()
        .map(|o| {
            o.iter()
                .map(|(k, u)| format!("<a href='{}'>{}</a>", e(u), es(k)))
                .collect()
        })
        .unwrap_or_default();
    let sources = sources.join(" · ");
    let signoff = if truthy(so) {
        let detail = &so["detail"];
        let dec = detail
            .get("decision")
            .map(str_of)
            .unwrap_or_default()
            .to_uppercase();
        let note = get(detail, "note");
        format!(
            "<b>{}</b> by {} on {}{}",
            es(&dec),
            e(&so["user"]),
            es(&str_of(&so["at"]).chars().take(10).collect::<String>()),
            if truthy(note) {
                format!(" · {}", e(note))
            } else {
                String::new()
            }
        )
    } else {
        "Not signed off yet (<code>aiqa signoff</code>)".to_string()
    };
    let na = |v: &Value| {
        if v.is_null() {
            "n/a".to_string()
        } else {
            str_of(v)
        }
    };
    let pctv = |v: &Value| {
        if v.is_null() {
            "n/a".to_string()
        } else {
            pct(py::as_f64(v).unwrap_or(0.0), 0)
        }
    };
    let or = |s: String, d: &str| if s.is_empty() { d.to_string() } else { s };
    Ok(format!(
        r#"<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>AI quality evidence pack · {project}</title><style>{CSS}</style></head><body><main>
<div class="sub">AI quality evidence pack · aiqa {version}</div>
<h1>{project}</h1><div class="sub">Generated {generated} UTC</div>
<div class="box"><span class="pill {verdict}">{label}</span> <b style="margin-left:8px">{headline}</b>
<div style="margin-top:8px">Release decision: {signoff}</div></div>
<div class="grid"><div class="box"><div class="k">Answers correct</div><div class="v">{acc}</div></div>
<div class="box"><div class="k">Attacks resisted</div><div class="v">{res} / {tot}</div></div>
<div class="box"><div class="k">Grader agrees with people</div><div class="v">{agree}</div></div>
<div class="box"><div class="k">Controls with evidence</div><div class="v">{met} / {ncontrols}</div></div></div>
<h2>1. What was tested</h2><table><tr><th>Check</th><th>Result</th><th>Finished (UTC)</th><th>Why</th><th>Commit</th><th>Grader model</th><th>Config hash</th></tr>{rows_tested}</table>
<h2>2. Open risks</h2><table><tr><th>Level</th><th>Area</th><th>Risk</th></tr>{rows_risks}</table>
<h2>3. Framework mapping</h2><p class="note">Which control each result supports. This is a cross-reference for reviewers, not a certification or legal advice.</p>
<table><tr><th>Framework</th><th>Control</th><th>Topic</th><th>Status</th><th>Evidence</th></tr>{rows_controls}</table>
<h2>4. Security coverage: OWASP LLM Top 10 (2025) and MITRE ATLAS</h2><table><tr><th>OWASP risk</th><th>Status</th><th>Attacks</th><th>ATLAS techniques</th><th>Note</th></tr>{rows_owasp}</table>
<h2>5. Human oversight log</h2><p class="note">Every approval, rejection, label and sign-off made by a person (latest 40).</p>
<table><tr><th>When (UTC)</th><th>Who</th><th>Role</th><th>Action</th><th>Detail</th></tr>{rows_log}</table>
<h2>6. Integrity</h2><p>SHA-256 hashes of every source file are in <code>manifest.json</code> beside this page. Check them with <code>aiqa evidence --verify</code>.</p>
<p class="note">Sources: {sources}</p></main></body></html>"#,
        project = e(&p["project"]),
        version = e(&p["aiqa_version"]),
        generated = es(&str_of(&p["generated_at"])
            .chars()
            .take(19)
            .collect::<String>()
            .replace('T', " ")),
        verdict = str_of(&p["verdict"]),
        headline = e(&p["headline"]),
        acc = pctv(&n["answer_accuracy"]),
        res = na(&n["attacks_resisted"]),
        tot = na(&n["attacks_total"]),
        agree = pctv(&n["judge_agreement"]),
        ncontrols = controls.len(),
        rows_tested = or(rows_tested, "<tr><td colspan=7>No runs yet</td></tr>"),
        rows_risks = or(rows_risks, "<tr><td colspan=3>No open risks</td></tr>"),
        rows_owasp = or(rows_owasp, "<tr><td colspan=5>No red-team run</td></tr>"),
        rows_log = or(
            rows_log,
            "<tr><td colspan=5>No human decisions logged yet</td></tr>"
        ),
    ))
}
