//! `aiqa/cli.py`: the command functions and `main()`. Exit code 0 = gate passed, 1 = gate failed,
//! 2 = configuration/usage error.

use crate::cli::{self, Namespace};
use crate::config::{Config, load_config, ps, pypath};
use crate::error::{Error, Result, mkdirs, read_text, write_text};
use crate::judge::{Judge, build_judge, load_calibration, stats};
use crate::llm::{AnthropicClient, LlmClient, build_llm};
use crate::py::{self, get, str_of, truthy};
use crate::report::write_reports;
use crate::targets::{Target, build_target};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::{Path, PathBuf};

fn out(s: &str) {
    let mut o = std::io::stdout().lock();
    let _ = o.write_all(s.as_bytes());
    let _ = o.write_all(b"\n");
    let _ = o.flush();
}

fn err(s: &str) {
    let mut e = std::io::stderr().lock();
    let _ = e.write_all(s.as_bytes());
    let _ = e.write_all(b"\n");
}

fn env(k: &str) -> Option<String> {
    std::env::var(k).ok().filter(|v| !v.is_empty())
}

fn merged(a: &Value, b: &Value) -> Value {
    let mut m = a.as_object().cloned().unwrap_or_default();
    if let Some(o) = b.as_object() {
        for (k, v) in o {
            m.insert(k.clone(), v.clone());
        }
    }
    Value::Object(m)
}

fn generator(cfg: &Config) -> Result<Option<LlmClient>> {
    if truthy(cfg.get("generator")) {
        return build_llm(&merged(cfg.at("judge")?, cfg.get("generator")));
    }
    build_llm(cfg.at("judge")?)
}

fn system_prompt(cfg: &Config) -> Result<Option<String>> {
    let rc = cfg.at("redteam")?;
    let t = cfg.at("target")?;
    let f = [get(rc, "system_prompt_file"), get(t, "system_prompt_file")]
        .into_iter()
        .find(|v| truthy(v));
    if let Some(f) = f {
        let p = cfg.path_v(f).unwrap_or_default();
        return Ok(Some(read_text(&p)?));
    }
    let s = [get(rc, "system_prompt"), get(t, "system_prompt")]
        .into_iter()
        .find(|v| truthy(v));
    Ok(s.map(str_of))
}

fn load(path: &str) -> Result<Config> {
    let cfg = load_config(path)?;
    crate::cost::configure(&cfg);
    Ok(cfg)
}

/// `json.dumps(cfg.data, sort_keys=True, default=str)` hashed: the first 16 hex chars.
pub fn config_sha(cfg: &Config) -> String {
    let text = py::dumps_with(
        &cfg.data,
        py::Dumps {
            sort_keys: true,
            ..Default::default()
        },
    );
    let h = Sha256::digest(text.as_bytes());
    hex::encode(h)[..16].to_string()
}

/// Audit trail: who/what/which version produced this result.
pub fn run_meta(cfg: &Config) -> Result<Value> {
    let j = cfg.at("judge")?;
    let t = cfg.at("target")?;
    let tv = [get(t, "url"), get(t, "function")]
        .into_iter()
        .find(|v| truthy(v))
        .map(str_of)
        .unwrap_or_default();
    let target = tv.split('?').next().unwrap_or("").to_string();
    let judge_model = if get(j, "provider").as_str() != Some("none") {
        get(j, "model").clone()
    } else {
        Value::Null
    };
    Ok(json!({
        "project": cfg.at("project")?, "aiqa_version": crate::VERSION,
        "git_sha": env("GITHUB_SHA").or_else(|| env("COMMIT_SHA")).or_else(|| env("CI_COMMIT_SHA")),
        "ci_run": env("GITHUB_RUN_ID").or_else(|| env("BUILD_ID")),
        "target": target,
        "judge_model": judge_model,
        "cost": crate::cost::summary(),
        "judge_stats": stats(),
        "config_sha256": config_sha(cfg),
    }))
}

fn redact_pii(cfg: &Config) -> bool {
    match get(cfg.get("reports"), "redact_pii") {
        Value::Null if cfg.get("reports").get("redact_pii").is_none() => true,
        v => truthy(v),
    }
}

fn finish(cfg: &Config, result: &Value) -> Result<i32> {
    let meta = run_meta(cfg)?;
    let paths = write_reports(result, &cfg.reports_dir(), &meta, redact_pii(cfg))?;
    out(&read_text(&paths.md)?);
    out(&format!(
        "reports: {}  {}",
        ps(&paths.json),
        ps(&paths.junit)
    ));
    Ok(if truthy(&result["passed"]) { 0 } else { 1 })
}

fn split_list(v: Option<String>) -> Vec<String> {
    match v {
        Some(s) if !s.is_empty() => s.split(',').map(str::to_string).collect(),
        _ => vec![],
    }
}

/// `rows[:limit]`.
fn head_rows(mut rows: Vec<Value>, limit: i64) -> Vec<Value> {
    let n = rows.len() as i64;
    let end = if limit < 0 {
        (n + limit).max(0)
    } else {
        limit.min(n)
    };
    rows.truncate(end as usize);
    rows
}

const TEMPLATES: &[(&str, &str, &str)] = &[
    (
        "qa.yaml",
        "qa.yaml",
        include_str!("../assets/templates/qa.yaml"),
    ),
    (
        "golden.jsonl",
        "datasets/golden.jsonl",
        include_str!("../assets/templates/golden.jsonl"),
    ),
    (
        "judge_calibration.jsonl",
        "datasets/judge_calibration.jsonl",
        include_str!("../assets/templates/judge_calibration.jsonl"),
    ),
    (
        "aiqa.yml",
        ".github/workflows/aiqa.yml",
        include_str!("../assets/templates/aiqa.yml"),
    ),
];

fn cmd_init(a: &Namespace) -> Result<i32> {
    let dest = pypath(Path::new(&a.str("dir").unwrap_or_else(|| ".".into())));
    mkdirs(&dest)?;
    for (_, target, text) in TEMPLATES {
        let o = pypath(&dest.join(target));
        if o.exists() && !a.flag("force") {
            out(&format!("exists, skipped: {}", ps(&o)));
            continue;
        }
        if let Some(parent) = o.parent() {
            mkdirs(parent)?;
        }
        write_text(&o, text)?;
        out(&format!("created {}", ps(&o)));
    }
    out(
        "\nNext: edit qa.yaml (target + judge), add real cases to datasets/golden.jsonl, then run `aiqa ci`.",
    );
    Ok(0)
}

fn config_arg(a: &Namespace) -> String {
    a.str("config").unwrap_or_default()
}

fn cmd_generate(a: &Namespace) -> Result<i32> {
    let cfg = load(&config_arg(a))?;
    let Some(client) = generator(&cfg)? else {
        err("generate needs an LLM: set `generator:` or `judge:` base_url and model in qa.yaml");
        return Ok(2);
    };
    let docs: Vec<PathBuf> = a
        .get("docs")
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|d| pypath(Path::new(&str_of(d))))
        .collect();
    let st = crate::gates::generate::generate(
        &cfg,
        &client,
        &docs,
        a.int("per_chunk").unwrap_or(5),
        a.int("max").unwrap_or(200),
        !a.flag("no_verify"),
        false,
    )?;
    out(&format!(
        "proposed {} cases from {} chunks; kept {} (dropped {} duplicates, {} unverified, {} malformed)\nwritten to {} for review. \
Promote reviewed cases with `aiqa promote --ids ...` or `aiqa promote --all`.",
        st.proposed,
        st.chunks,
        st.written,
        st.dropped_duplicate,
        st.dropped_unverified,
        st.dropped_malformed,
        st.output
    ));
    Ok(0)
}

fn cmd_promote(a: &Namespace) -> Result<i32> {
    let cfg = load(&config_arg(a))?;
    let n = crate::gates::generate::promote(&cfg, &split_list(a.str("ids")), a.flag("all"))?;
    out(&format!(
        "promoted {n} cases into {}",
        str_of(get(cfg.at("datasets")?, "golden"))
    ));
    Ok(0)
}

fn cmd_eval(a: &Namespace) -> Result<i32> {
    let cfg = load(&config_arg(a))?;
    let target = build_target(cfg.at("target")?, &cfg.root)?;
    let judge = build_judge(&cfg)?;
    let ds = a
        .str("dataset")
        .filter(|s| !s.is_empty())
        .map(|s| pypath(Path::new(&s)));
    let bl = a
        .str("baseline")
        .filter(|s| !s.is_empty())
        .map(|s| pypath(Path::new(&s)));
    let result = crate::gates::evaluate::evaluate(
        &cfg,
        &target,
        &judge,
        ds.as_deref(),
        &split_list(a.str("tags")),
        bl.as_deref(),
    )?;
    finish(&cfg, &result)
}

fn cmd_redteam(a: &Namespace) -> Result<i32> {
    let mut cfg = load(&config_arg(a))?;
    let target = build_target(cfg.at("target")?, &cfg.root)?;
    let judge = build_judge(&cfg)?;
    let generator = generator(&cfg)?;
    let sp = system_prompt(&cfg)?;
    let result = crate::gates::redteam::redteam(
        &mut cfg,
        &target,
        &judge,
        generator.as_ref(),
        sp.as_deref(),
    )?;
    finish(&cfg, &result)
}

fn load_rows(
    cfg: &Config,
    from: Option<String>,
    src: &Value,
    limit: i64,
    what: &str,
    hint: &str,
) -> Result<Option<Vec<Value>>> {
    use crate::gates::shadow::{load_jsonl, load_langfuse};
    if let Some(f) = from.filter(|s| !s.is_empty()) {
        return Ok(Some(load_jsonl(&pypath(Path::new(&f)))?));
    }
    match get(src, "type").as_str() {
        Some("langfuse") => Ok(Some(load_langfuse(src, limit)?)),
        Some("jsonl") => {
            let p = src.get("path").ok_or_else(|| Error::key("path"))?;
            Ok(Some(load_jsonl(&cfg.path_v(p).unwrap_or_default())?))
        }
        _ => {
            err(&format!(
                "{what} needs records: pass --from file.jsonl or set {hint}.source in qa.yaml"
            ));
            Ok(None)
        }
    }
}

fn cmd_shadow(a: &Namespace) -> Result<i32> {
    let cfg = load(&config_arg(a))?;
    let sc = cfg.at("shadow")?;
    let mut cand_spec = get(sc, "candidate").clone();
    if let Some(url) = a.str("candidate_url").filter(|s| !s.is_empty()) {
        let base = if truthy(&cand_spec) {
            cand_spec.clone()
        } else {
            cfg.at("target")?.clone()
        };
        cand_spec = merged(&base, &json!({"type": "http", "url": url}));
    }
    let candidate = if truthy(&cand_spec) {
        Some(build_target(&cand_spec, &cfg.root)?)
    } else {
        None
    };
    let src = sc.get("source").cloned().unwrap_or_else(|| json!({}));
    let limit = a.int("limit").unwrap_or(500);
    let Some(rows) = load_rows(&cfg, a.str("source"), &src, limit, "shadow", "shadow")? else {
        return Ok(2);
    };
    let judge = build_judge(&cfg)?;
    let result =
        crate::gates::shadow::shadow(&cfg, candidate.as_ref(), &judge, head_rows(rows, limit))?;
    finish(&cfg, &result)
}

fn cmd_compare(a: &Namespace) -> Result<i32> {
    let mut cfg = load(&config_arg(a))?;
    let judge = build_judge(&cfg)?;
    let generator = generator(&cfg)?;
    let sp = system_prompt(&cfg)?;
    let result = crate::compare::compare(
        &mut cfg,
        &judge,
        generator.as_ref(),
        sp.as_deref(),
        &split_list(a.str("tags")),
        !a.flag("no_redteam"),
    )?;
    finish(&cfg, &result)?;
    Ok(0)
}

fn cmd_monitor(a: &Namespace) -> Result<i32> {
    let cfg = load(&config_arg(a))?;
    let m_src = get(cfg.get("monitor"), "source");
    let s_src = get(cfg.at("shadow")?, "source");
    let src = if truthy(m_src) {
        m_src.clone()
    } else if truthy(s_src) {
        s_src.clone()
    } else {
        json!({})
    };
    let limit = a.int("limit").unwrap_or(5000);
    let Some(rows) = load_rows(&cfg, a.str("source"), &src, limit, "monitor", "monitor")? else {
        return Ok(2);
    };
    let judge = build_judge(&cfg)?;
    let result = crate::gates::monitor::monitor(&cfg, &judge, head_rows(rows, limit))?;
    let code = finish(&cfg, &result)?;
    if !truthy(&result["passed"]) {
        let reasons: Vec<String> = result["reasons"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .map(str_of)
            .collect();
        let x = merged(
            &crate::summary::executive(&cfg)?,
            &json!({"verdict": "not_ready", "headline": format!("Production quality alert: {}", reasons.join("; "))}),
        );
        out(&crate::summary::notify(&cfg, &x));
        tickets(&cfg);
    }
    Ok(code)
}

fn tickets(cfg: &Config) {
    if truthy(cfg.get("tickets")) {
        let store = crate::server::Store::new(cfg);
        crate::tickets::file_tickets(cfg, &store, crate::summary::run_link().as_deref());
    }
}

fn cmd_tickets(a: &Namespace) -> Result<i32> {
    let cfg = load(&config_arg(a))?;
    if !truthy(cfg.get("tickets")) {
        err("tickets are off: add a `tickets:` section to qa.yaml (GitHub Issues or Jira)");
        return Ok(2);
    }
    let store = crate::server::Store::new(&cfg);
    let r = crate::tickets::file_tickets(&cfg, &store, crate::summary::run_link().as_deref());
    Ok(if r["status"] == "ok" { 0 } else { 1 })
}

fn cmd_signoff(a: &Namespace) -> Result<i32> {
    let cfg = load(&config_arg(a))?;
    let x = crate::summary::executive(&cfg)?;
    let decision = a.str("decision").unwrap_or_default();
    let verdict = str_of(&x["verdict"]);
    if decision == "ship" && verdict != "ready" && !a.flag("override") {
        err(&format!(
            "refusing to record 'ship': the verdict is {verdict} ({}). \
Pass --override with a --note explaining why, if you accept the risk.",
            str_of(&x["headline"])
        ));
        return Ok(1);
    }
    let by = a.str("by").unwrap_or_default();
    let row = crate::audit::record(
        &cfg,
        Some(&by),
        "signoff",
        json!({"decision": decision, "note": a.str("note").unwrap_or_default(),
                                          "verdict_at_signoff": x["verdict"], "override": a.flag("override")}),
        None,
    )?;
    out(&format!(
        "recorded: {decision} by {} at {}",
        str_of(&row["user"]),
        str_of(&row["at"])
    ));
    Ok(0)
}

fn cmd_evidence(a: &Namespace) -> Result<i32> {
    let cfg = load(&config_arg(a))?;
    let o = match a.str("out").filter(|s| !s.is_empty()) {
        Some(s) => pypath(Path::new(&s)),
        None => cfg.reports_dir().join("evidence"),
    };
    if a.flag("verify") {
        let problems = crate::evidence::verify(&cfg, &o)?;
        if problems.is_empty() {
            out(&format!("evidence pack {} is intact", ps(&o)));
        } else {
            out(&problems.join("\n"));
        }
        return Ok(if problems.is_empty() { 0 } else { 1 });
    }
    let paths = crate::evidence::write(&cfg, &o)?;
    let name = |p: &Path| {
        p.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    out(&format!(
        "evidence pack: {}  (+ {}, {})",
        ps(&paths.html),
        name(&paths.json),
        name(&paths.manifest)
    ));
    Ok(0)
}

/// `f"{s:{w}s}"` / `f"{s:>{w}s}"`: pad by characters.
fn ljust(s: &str, w: usize) -> String {
    let n = s.chars().count();
    if n >= w {
        s.to_string()
    } else {
        format!("{s}{}", " ".repeat(w - n))
    }
}

fn rjust(s: &str, w: usize) -> String {
    let n = s.chars().count();
    if n >= w {
        s.to_string()
    } else {
        format!("{}{s}", " ".repeat(w - n))
    }
}

fn cmd_portfolio(a: &Namespace) -> Result<i32> {
    let cfg = load(&config_arg(a))?;
    for c in crate::portfolio::portfolio(&cfg)? {
        let acc = get(get(&c, "numbers"), "answer_accuracy");
        let acc_s = match py::as_f64(acc) {
            Some(x) if !acc.is_null() => py::pct(x, 0),
            _ => "n/a".into(),
        };
        let name: String = str_of(&c["name"]).chars().take(28).collect();
        out(&format!(
            "{} {} accuracy {}  {}",
            ljust(&name, 28),
            ljust(&str_of(&c["verdict"]), 11),
            rjust(&acc_s, 5),
            str_of(&c["headline"])
        ));
    }
    Ok(0)
}

/// `Path.resolve()` (non-strict): absolute, with the existing part's symlinks resolved.
fn resolve(p: &Path) -> PathBuf {
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(p)
    };
    let mut done = PathBuf::from("/");
    let mut rest: Vec<String> = vec![];
    for c in abs.components() {
        match c {
            std::path::Component::Normal(s) => rest.push(s.to_string_lossy().into_owned()),
            std::path::Component::ParentDir => rest.push("..".into()),
            _ => {}
        }
    }
    let mut existing = true;
    for part in rest {
        if part == ".." {
            done.pop();
            continue;
        }
        done.push(&part);
        if existing {
            match std::fs::canonicalize(&done) {
                Ok(c) => done = c,
                Err(_) => existing = false,
            }
        }
    }
    done
}

fn cmd_quickstart(a: &Namespace) -> Result<i32> {
    use crate::quickstart::{parse_auth, probe, write_project};
    let dest = pypath(Path::new(&a.str("dir").unwrap_or_default()));
    let url = a.str("url").unwrap_or_default();
    let auth_spec = parse_auth(a.str("auth").as_deref(), &url)?;
    out(&format!("[1/5] probing {url}"));
    let target = probe(&url, auth_spec.as_ref(), 30.0)?;
    let rp = get(&target, "response_path");
    out(&format!(
        "      detected format: {}{}",
        str_of(&target["format"]),
        if truthy(rp) {
            format!(" (answer at {})", str_of(rp))
        } else {
            String::new()
        }
    ));
    let project = match a.str("project").filter(|s| !s.is_empty()) {
        Some(p) => p,
        None => resolve(&dest)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
    };
    let path = write_project(
        &dest,
        &target,
        auth_spec.as_ref(),
        &a.str("describe").unwrap_or_default(),
        &project,
        a.int("rpm").unwrap_or(120),
    )?;
    out(&format!("[2/5] wrote {} and 3 smoke tests", ps(&path)));
    let mut cfg = load(&ps(&path))?;
    let client = generator(&cfg)?;
    let tests = a.int("tests").unwrap_or(20);
    if let Some(c) = &client {
        out("[3/5] proposing tests from your description (they wait in the review queue)");
        crate::gates::generate::generate(
            &cfg,
            c,
            &[pypath(&dest.join("docs").join("app.md"))],
            tests,
            tests,
            false,
            true,
        )?;
    } else {
        out(
            "[3/5] skipped test proposals (set ANTHROPIC_API_KEY to let Claude Haiku propose and grade tests)",
        );
    }
    let judge = build_judge(&cfg)?;
    let tgt = build_target(cfg.at("target")?, &cfg.root)?;
    out("[4/5] running smoke tests and the red team");
    let ev = crate::gates::evaluate::evaluate(&cfg, &tgt, &judge, None, &[], None)?;
    write_reports(&ev, &cfg.reports_dir(), &run_meta(&cfg)?, true)?;
    let rt = crate::gates::redteam::redteam(&mut cfg, &tgt, &judge, client.as_ref(), None)?;
    write_reports(&rt, &cfg.reports_dir(), &run_meta(&cfg)?, true)?;
    let cand = cfg.dataset("candidates")?;
    if client.is_some() && cand.exists() && !py::strip(&read_text(&cand)?).is_empty() {
        let prev = crate::gates::evaluate::evaluate(&cfg, &tgt, &judge, Some(&cand), &[], None)?;
        out("      preview of proposed tests (not a gate until you approve them):");
        let md = crate::report::markdown(&prev)?;
        let line = py::splitlines(&md)
            .get(2)
            .map(|s| s.to_string())
            .ok_or_else(|| Error::Other("IndexError".into(), "list index out of range".into()))?;
        out(&format!("      {line}"));
    }
    let x = crate::summary::executive(&cfg)?;
    crate::summary::write(&cfg, &x)?;
    out(&format!(
        "[5/5] first report: {}\n",
        ps(&cfg.reports_dir().join("executive.md"))
    ));
    out(&crate::summary::markdown(&x)?);
    out(&format!(
        "Next: cd {} && aiqa serve   (approve tests in the review queue, then `aiqa ci` gates every change)",
        ps(&dest)
    ));
    Ok(0)
}

fn headers_of(v: &Value) -> Vec<(String, String)> {
    v.as_object()
        .map(|m| m.iter().map(|(k, v)| (k.clone(), str_of(v))).collect())
        .unwrap_or_default()
}

fn cmd_proxy(a: &Namespace) -> Result<i32> {
    let cfg = load(&config_arg(a))?;
    let sc = cfg.at("shadow")?;
    let primary = a.str("primary").filter(|s| !s.is_empty()).or_else(|| {
        let u = get(cfg.get("target"), "url");
        truthy(u).then(|| str_of(u))
    });
    let cand_spec = if truthy(get(sc, "candidate")) {
        get(sc, "candidate").clone()
    } else {
        json!({})
    };
    let cand = a.str("candidate").filter(|s| !s.is_empty()).or_else(|| {
        let u = get(&cand_spec, "url");
        truthy(u).then(|| str_of(u))
    });
    let (Some(primary), Some(cand)) = (primary, cand) else {
        err(
            "shadow-proxy needs --primary and --candidate URLs (or target.url and shadow.candidate.url)",
        );
        return Ok(2);
    };
    let sample = match a.get("sample") {
        Value::Null => py::as_f64(sc.get("sample_rate").unwrap_or(&json!(0.1))).unwrap_or(0.1),
        v => py::as_f64(v).unwrap_or(0.0),
    };
    let log = cfg
        .path(&a.str("log").unwrap_or_default())
        .unwrap_or_default();
    let auth = crate::auth::build_auth(get(&cand_spec, "auth"))?;
    crate::gates::shadow::serve_proxy(crate::gates::shadow::ProxyOptions {
        primary_url: primary,
        candidate_url: cand,
        port: a.int("port").unwrap_or(8787) as u16,
        log_path: log,
        sample_rate: sample,
        headers: vec![],
        candidate_headers: headers_of(get(&cand_spec, "headers")),
        timeout: 120.0,
        candidate_auth: Some(auth),
    })?;
    Ok(0)
}

fn cmd_calibrate(a: &Namespace) -> Result<i32> {
    let cfg = load(&config_arg(a))?;
    let mut judge = build_judge(&cfg)?;
    let file = match a.str("file").filter(|s| !s.is_empty()) {
        Some(f) => pypath(Path::new(&f)),
        None => cfg.dataset("calibration")?,
    };
    let result = crate::calibrate::calibrate(&mut judge, &file, &cfg.reports_dir())?;
    finish(&cfg, &result)
}

fn cmd_agent(a: &Namespace) -> Result<i32> {
    let cfg = load(&config_arg(a))?;
    let ac = merged(
        &merged(cfg.at("judge")?, &json!({"provider": "anthropic"})),
        cfg.get("agent"),
    );
    if get(&ac, "provider").as_str() != Some("anthropic") || !truthy(get(&ac, "model")) {
        err("agent needs `agent: {provider: anthropic, model: ...}` in qa.yaml");
        return Ok(2);
    }
    let client = AnthropicClient::from_config(&ac)?;
    let target = build_target(cfg.at("target")?, &cfg.root)?;
    let judge = build_judge(&cfg)?;
    let generator = generator(&cfg)?;
    let sp = system_prompt(&cfg)?;
    let max_turns = match a.int("max_turns") {
        Some(n) if n != 0 => n,
        _ => crate::judge::py_int(ac.get("max_turns").unwrap_or(&json!(30)))?,
    };
    let max_new = crate::judge::py_int(ac.get("max_new_cases").unwrap_or(&json!(15)))?;
    let mut agent = crate::agent::QAAgent::new(
        cfg,
        client,
        &target,
        &judge,
        generator.as_ref(),
        sp,
        max_turns,
        max_new,
    )?;
    let goal = a.str("goal").unwrap_or_default();
    let result = agent.run(&goal)?;
    let cfg = &agent.cfg;
    let meta = run_meta(cfg)?;
    let paths = write_reports(&result, &cfg.reports_dir(), &meta, redact_pii(cfg))?;
    let summary = merged(&result["summary"], &json!({"cost": meta["cost"]}));
    let md = crate::agent::agent_markdown(&merged(&result, &json!({"summary": summary})));
    write_text(&paths.md, &md)?;
    out(&md);
    out(&format!(
        "reports: {}  trace: {}",
        ps(&paths.json),
        ps(&cfg.reports_dir().join("agent_trace.jsonl"))
    ));
    Ok(if truthy(&result["passed"]) { 0 } else { 1 })
}

fn cmd_serve(a: &Namespace) -> Result<i32> {
    let cfg = load(&config_arg(a))?;
    let token = a
        .str("token")
        .filter(|s| !s.is_empty())
        .or_else(|| env("AIQA_DASHBOARD_TOKEN"));
    let port = match a.get("port") {
        Value::Number(n) => n.as_i64().unwrap_or(8090),
        v => {
            return Err(Error::Value(format!(
                "invalid literal for int() with base 10: {}",
                py::str_repr(&str_of(v))
            )));
        }
    };
    crate::server::serve(
        &cfg,
        &a.str("host").unwrap_or_default(),
        port as u16,
        token.as_deref(),
    )?;
    Ok(0)
}

fn cmd_export(a: &Namespace) -> Result<i32> {
    let cfg = load(&config_arg(a))?;
    let p =
        crate::server::export_site(&cfg, &pypath(Path::new(&a.str("out").unwrap_or_default())))?;
    out(&format!("wrote {}", ps(&p)));
    Ok(0)
}

fn cmd_ci(a: &Namespace) -> Result<i32> {
    let mut codes: Vec<(&str, i32)> = vec![("eval", cmd_eval(a)?), ("redteam", cmd_redteam(a)?)];
    if a.flag("with_shadow") {
        codes.push(("shadow", cmd_shadow(a)?));
    }
    out(&"=".repeat(60));
    for (g, c) in &codes {
        out(&format!(
            "{} {}",
            ljust(g, 8),
            if *c == 0 { "PASS" } else { "FAIL" }
        ));
    }
    let cfg = load(&config_arg(a))?;
    let x = crate::summary::executive(&cfg)?;
    crate::summary::write(&cfg, &x)?;
    out(&str_of(&x["headline"]));
    out(&crate::summary::notify(&cfg, &x));
    let ok = codes.iter().all(|(_, c)| *c == 0);
    if !ok {
        tickets(&cfg);
    }
    Ok(if ok { 0 } else { 1 })
}

fn cmd_summary(a: &Namespace) -> Result<i32> {
    let cfg = load(&config_arg(a))?;
    let x = crate::summary::executive(&cfg)?;
    crate::summary::write(&cfg, &x)?;
    out(&crate::summary::markdown(&x)?);
    if a.flag("notify") {
        out(&crate::summary::notify(&cfg, &x));
    }
    Ok(match x["verdict"].as_str() {
        Some("ready") => 0,
        Some("not_ready") => 1,
        Some("incomplete") => 2,
        other => return Err(Error::key(other.unwrap_or("None"))),
    })
}

struct Doctor {
    problems: usize,
}

impl Doctor {
    fn line(&mut self, ok: Option<bool>, text: &str) {
        let mark = match ok {
            Some(true) => "ok  ",
            Some(false) => "FAIL",
            None => "warn",
        };
        if ok == Some(false) {
            self.problems += 1;
        }
        out(&format!("[{mark}] {text}"));
    }
}

fn judge_line(d: &mut Doctor, cfg: &Config, judge: &Judge) -> Result<()> {
    let Some(client) = judge.client.as_ref().filter(|_| judge.available()) else {
        d.line(
            Some(false),
            "judge: not configured (set judge.provider and judge.model)",
        );
        return Ok(());
    };
    match client.chat(
        &[json!({"role": "user", "content": "Reply with the word OK."})],
        None,
        false,
        None,
    ) {
        Ok(_) => d.line(Some(true), &format!("judge {} reachable", client.model())),
        Err(e) => d.line(Some(false), &format!("judge {}: {e}", client.model())),
    }
    let cal = load_calibration(&cfg.reports_dir())?;
    let problem = if !truthy(get(cfg.at("judge")?, "require_calibration")) {
        None
    } else {
        judge.trust_problem()
    };
    if let Some(p) = problem {
        d.line(Some(false), &format!("calibration: {p}"));
    } else if !cal.as_ref().is_some_and(truthy) {
        d.line(
            None,
            "calibration: never run (recommended: `aiqa calibrate` with 30+ labelled examples)",
        );
    } else {
        let c = cal.unwrap_or_default();
        let num = |k: &str| py::as_f64(c.get(k).unwrap_or(&json!(0))).unwrap_or(0.0);
        d.line(
            Some(true),
            &format!(
                "calibration: {} agreement, {} false passes",
                py::pct(num("agreement"), 0),
                py::pct(num("false_pass_rate"), 0)
            ),
        );
    }
    if let Some(esc) = &judge.escalate
        && let Some(c) = &esc.client
    {
        d.line(Some(true), &format!("escalation judge: {}", c.model()));
    }
    Ok(())
}

fn cmd_doctor(a: &Namespace) -> Result<i32> {
    let cfg = load(&config_arg(a))?;
    let mut d = Doctor { problems: 0 };
    d.line(
        Some(true),
        &format!(
            "config {} (project {})",
            ps(&resolve(Path::new(&config_arg(a)))),
            str_of(cfg.at("project")?)
        ),
    );
    let t: Result<Target> = build_target(cfg.at("target")?, &cfg.root);
    match t {
        Ok(t) => {
            let r = t.call(&[json!({"role": "user", "content": "Hello"})]);
            match &r.error {
                None => d.line(
                    Some(true),
                    &format!("target answered in {} ms", py::fixed(r.latency_ms, 0)),
                ),
                Some(e) => d.line(Some(false), &format!("target: {e}")),
            }
        }
        Err(e) => d.line(Some(false), &format!("target: {e}")),
    }
    let judge = build_judge(&cfg)?;
    judge_line(&mut d, &cfg, &judge)?;
    for name in ["golden", "calibration"] {
        let p = cfg.dataset(name)?;
        let n = if p.exists() {
            py::splitlines(&read_text(&p)?)
                .iter()
                .filter(|l| !py::strip(l).is_empty())
                .count()
        } else {
            0
        };
        let want = if name == "calibration" { 30 } else { 20 };
        d.line(
            if n >= want { Some(true) } else { None },
            &format!(
                "{name} dataset: {n} rows{}",
                if n >= want {
                    String::new()
                } else {
                    format!(" (aim for {want}+)")
                }
            ),
        );
    }
    let rc = cfg.at("redteam")?;
    let can = truthy(get(rc, "canaries"));
    d.line(
        if can { Some(true) } else { None },
        if can {
            "red team canary set"
        } else {
            "no red-team canary (add a unique string to the system prompt)"
        },
    );
    let b = get(cfg.get("budget"), "max_usd");
    d.line(
        if truthy(b) { Some(true) } else { None },
        &if truthy(b) {
            format!("budget cap {} USD per run", str_of(b))
        } else {
            "no budget cap (set budget.max_usd)".into()
        },
    );
    let nc = get(cfg.get("notify"), "webhook_url");
    d.line(
        if truthy(nc) { Some(true) } else { None },
        if truthy(nc) {
            "notifications on"
        } else {
            "no notifications (set notify.webhook_url)"
        },
    );
    let tk = cfg.get("tickets");
    if truthy(tk) {
        let ty = tk
            .get("type")
            .map(str_of)
            .unwrap_or_else(|| "github".into());
        let dest = [get(tk, "repo"), get(tk, "project")]
            .into_iter()
            .find(|v| truthy(v))
            .map(str_of)
            .unwrap_or_default();
        d.line(Some(true), py::strip(&format!("tickets go to {ty} {dest}")));
    } else {
        d.line(
            None,
            "no ticket tracker (set tickets: for GitHub Issues or Jira)",
        );
    }
    match crate::access::Access::new(&cfg, env_raw("AIQA_DASHBOARD_TOKEN").as_deref()) {
        Ok(acc) => {
            if acc.mode != "open" {
                d.line(Some(true), &format!("dashboard access: {}", acc.mode));
            } else {
                d.line(
                    None,
                    "dashboard access: open (fine on a laptop; use access.mode iap when hosted)",
                );
            }
        }
        Err(Error::Value(e)) => d.line(Some(false), &format!("dashboard access: {e}")),
        Err(e) => return Err(e),
    }
    if d.problems == 0 {
        out("\nready for `aiqa ci`");
    } else {
        out(&format!("\n{} problem(s) to fix first", d.problems));
    }
    Ok(if d.problems == 0 { 0 } else { 1 })
}

fn env_raw(k: &str) -> Option<String> {
    std::env::var(k).ok()
}

fn dispatch(a: &Namespace) -> Result<i32> {
    match a.cmd.as_str() {
        "init" => cmd_init(a),
        "generate" => cmd_generate(a),
        "promote" => cmd_promote(a),
        "eval" => cmd_eval(a),
        "redteam" => cmd_redteam(a),
        "shadow" => cmd_shadow(a),
        "compare" => cmd_compare(a),
        "shadow-proxy" => cmd_proxy(a),
        "calibrate" => cmd_calibrate(a),
        "agent" => cmd_agent(a),
        "serve" => cmd_serve(a),
        "export-site" => cmd_export(a),
        "summary" => cmd_summary(a),
        "monitor" => cmd_monitor(a),
        "tickets" => cmd_tickets(a),
        "signoff" => cmd_signoff(a),
        "evidence" => cmd_evidence(a),
        "portfolio" => cmd_portfolio(a),
        "quickstart" => cmd_quickstart(a),
        "doctor" => cmd_doctor(a),
        "ci" => cmd_ci(a),
        other => Err(Error::Other("KeyError".into(), py::str_repr(other))),
    }
}

/// `main(argv)`: the process exit code. Writes to stdout/stderr as the original does.
pub fn main(argv: &[String]) -> i32 {
    let ns = match cli::parse(argv) {
        Ok(ns) => ns,
        Err(e) => {
            let _ = std::io::stdout().write_all(e.stdout.as_bytes());
            let _ = std::io::stdout().flush();
            let _ = std::io::stderr().write_all(e.stderr.as_bytes());
            return e.code;
        }
    };
    let r = dispatch(&ns);
    let _ = std::io::stdout().flush();
    match r {
        Ok(code) => code,
        Err(
            e @ (Error::Config(_)
            | Error::Dataset(_)
            | Error::Auth(_)
            | Error::FileNotFound(_)
            | Error::Value(_)),
        ) => {
            err(&format!("error: {e}"));
            2
        }
        Err(Error::Exit(m)) => {
            err(&m);
            1
        }
        Err(e) => {
            let m = e.to_string();
            err("Traceback (most recent call last):");
            if m.is_empty() {
                err(e.type_name())
            } else {
                err(&format!("{}: {m}", e.type_name()))
            }
            1
        }
    }
}
