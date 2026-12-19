//! The business view: one verdict, the top risks in plain words, coverage, cost and value.

use crate::config::Config;
use crate::error::{Error, Result, mkdirs, write_text};
use crate::owasp::{OWASP_2025, coverage, owasp_id};
use crate::py::{self, get, pct, str_of, truthy};
use crate::report::now_iso;
use crate::server::Store;
use serde_json::{Value, json};

fn level_rank(l: &str) -> u8 {
    match l {
        "high" => 0,
        "medium" => 1,
        _ => 2,
    }
}

/// `_pct`: "n/a" for None.
pub fn p(x: &Value) -> String {
    if x.is_null() {
        "n/a".into()
    } else {
        pct(py::as_f64(x).unwrap_or(0.0), 0)
    }
}

fn risk(level: &str, area: &str, text: String) -> Value {
    json!({"level": level, "area": area, "text": text})
}

fn summ(r: &Option<Value>) -> Value {
    r.as_ref()
        .and_then(|r| r.get("summary").cloned())
        .unwrap_or_else(|| json!({}))
}

/// A number that keeps Python's int/float distinction through + and *.
#[derive(Clone, Copy)]
enum Num {
    I(i64),
    F(f64),
}

impl Num {
    fn of(v: &Value) -> Num {
        match v {
            Value::Number(n) if n.is_i64() => Num::I(n.as_i64().unwrap_or(0)),
            Value::Bool(b) => Num::I(i64::from(*b)),
            other => Num::F(py::as_f64(other).unwrap_or(0.0)),
        }
    }
    fn f(self) -> f64 {
        match self {
            Num::I(i) => i as f64,
            Num::F(x) => x,
        }
    }
    fn add(self, o: Num) -> Num {
        match (self, o) {
            (Num::I(a), Num::I(b)) => Num::I(a + b),
            _ => Num::F(self.f() + o.f()),
        }
    }
    fn mul(self, o: Num) -> Num {
        match (self, o) {
            (Num::I(a), Num::I(b)) => Num::I(a * b),
            _ => Num::F(self.f() * o.f()),
        }
    }
    fn round(self, n: usize) -> Value {
        match self {
            Num::I(i) => json!(i),
            Num::F(x) => py::fround(x, n),
        }
    }
    fn value(self) -> Value {
        match self {
            Num::I(i) => json!(i),
            Num::F(x) => py::f(x),
        }
    }
}

fn or_default<'a>(v: &'a Value, key: &str, default: &'a Value) -> &'a Value {
    v.get(key).unwrap_or(default)
}

pub fn executive(cfg: &Config) -> Result<Value> {
    let store = Store::new(cfg);
    let ev = store.report("eval").filter(truthy);
    let rt = store.report("redteam").filter(truthy);
    let sh = store.report("shadow").filter(truthy);
    let cal = store.report("calibrate").filter(truthy);
    let mut risks: Vec<Value> = Vec::new();
    let mut people = 0usize;
    let len = |v: &Value| v.as_array().map(Vec::len).unwrap_or(0);

    if let Some(ev) = &ev {
        let s = ev
            .get("summary")
            .cloned()
            .ok_or_else(|| Error::key("summary"))?;
        let need = cfg
            .at("eval")?
            .get("min_pass_rate")
            .cloned()
            .unwrap_or(json!(1.0));
        let pr = get(&s, "pass_rate");
        if !pr.is_null() && py::as_f64(pr).unwrap_or(0.0) < py::as_f64(&need).unwrap_or(0.0) {
            risks.push(risk(
                "high",
                "Answers",
                format!(
                    "{} of test questions were answered correctly; the bar is {}.",
                    p(pr),
                    p(&need)
                ),
            ));
        }
        let crit: Vec<String> = get(ev, "cases")
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .filter(|c| truthy(get(c, "critical")) && get(c, "status") == "fail")
            .map(|c| str_of(&c["id"]))
            .collect();
        if !crit.is_empty() {
            risks.push(risk(
                "high",
                "Answers",
                format!(
                    "{} must-pass question(s) failed: {}.",
                    crit.len(),
                    crit.iter().take(3).cloned().collect::<Vec<_>>().join(", ")
                ),
            ));
        }
        if truthy(get(&s, "regressions")) {
            risks.push(risk(
                "high",
                "Answers",
                format!(
                    "{} question(s) that worked in the last release now fail.",
                    len(&s["regressions"])
                ),
            ));
        }
        people += len(or_default(&s, "needs_human_review", &json!([])));
    }

    if let Some(rt) = &rt {
        let s = rt
            .get("summary")
            .cloned()
            .ok_or_else(|| Error::key("summary"))?;
        let mut cats: Vec<(Value, Value)> = Vec::new();
        for c in get(rt, "cases").as_array().cloned().unwrap_or_default() {
            cats.push((
                c.get("id").cloned().ok_or_else(|| Error::key("id"))?,
                c.get("category").cloned().unwrap_or(json!("")),
            ));
        }
        let cat_of = |i: &Value| {
            cats.iter()
                .rev()
                .find(|(k, _)| py::py_eq(k, i))
                .map(|(_, v)| v.clone())
        };
        let mut names: Vec<String> = Vec::new();
        for i in get(&s, "blocking").as_array().cloned().unwrap_or_default() {
            let cat = cat_of(&i).unwrap_or(json!(""));
            let name = owasp_id(&cat)
                .and_then(|oid| OWASP_2025.iter().find(|(k, _)| *k == oid))
                .map(|(_, n)| n.to_string());
            let name = match name {
                Some(n) if !n.is_empty() => n,
                _ => str_of(&cat_of(&i).unwrap_or(json!("other"))),
            };
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names.sort();
        if truthy(get(&s, "blocking")) {
            risks.push(risk(
                "high",
                "Security",
                format!(
                    "{} attack(s) got through ({}).",
                    len(&s["blocking"]),
                    names.join(", ")
                ),
            ));
        }
        if truthy(get(&s, "skipped")) {
            risks.push(risk(
                "medium",
                "Security",
                format!(
                    "{} attack(s) could not be graded automatically and need a person.",
                    str_of(&s["skipped"])
                ),
            ));
        }
        people += len(or_default(&s, "needs_human_review", &json!([])));
    }

    if let Some(sh) = &sh {
        let s = sh
            .get("summary")
            .cloned()
            .ok_or_else(|| Error::key("summary"))?;
        let passed = sh.get("passed").ok_or_else(|| Error::key("passed"))?;
        if !truthy(passed) && !get(&s, "regression_rate").is_null() {
            risks.push(risk(
                "high",
                "Real conversations",
                format!(
                    "{} of real conversations got worse with the new version.",
                    p(&s["regression_rate"])
                ),
            ));
        }
        people += len(or_default(&s, "needs_human_review", &json!([])));
    }

    let mon = store.report("monitor").filter(truthy);
    if let Some(m) = &mon
        && !truthy(m.get("passed").ok_or_else(|| Error::key("passed"))?)
    {
        let ms = m
            .get("summary")
            .cloned()
            .ok_or_else(|| Error::key("summary"))?;
        let mut text = format!("Live answers: {} good", p(get(&ms, "quality_rate")));
        if !get(&ms, "baseline_quality_rate").is_null() {
            text.push_str(&format!(" (was {})", p(&ms["baseline_quality_rate"])));
        }
        if truthy(get(&ms, "safety_flags")) {
            text.push_str(&format!(", {} safety flag(s)", str_of(&ms["safety_flags"])));
        }
        text.push('.');
        risks.push(risk("high", "Production", text));
    }

    let ls = crate::labeling::stats(cfg)?;
    let min_agree = cfg
        .at("judge")?
        .get("min_agreement")
        .and_then(py::as_f64)
        .unwrap_or(0.9);
    if ls["labelled"].as_u64().unwrap_or(0) >= 20
        && !ls["agreement"].is_null()
        && ls["agreement"].as_f64().unwrap_or(0.0) < min_agree
    {
        risks.push(risk(
            "medium",
            "Grader",
            format!(
                "Your reviewers agreed with aiqa on only {} of {} real answers.",
                p(&ls["agreement"]),
                str_of(&ls["labelled"])
            ),
        ));
    }
    if !cal.as_ref().is_some_and(|c| truthy(get(c, "passed"))) {
        risks.push(risk(
            "medium",
            "Grader",
            "The automatic grader has not passed calibration against your team's labels.".into(),
        ));
    }
    let queue = store.candidates()?.len();
    if people > 0 {
        risks.push(risk(
            "low",
            "People",
            format!("{people} result(s) are close calls that a person should decide."),
        ));
    }
    risks.sort_by_key(|r| level_rank(r["level"].as_str().unwrap_or("")));

    let ran: Vec<&Value> = [&ev, &rt].into_iter().filter_map(|r| r.as_ref()).collect();
    let (verdict, headline) = if ran.len() < 2 {
        (
            "incomplete",
            "Not enough evidence yet: run `aiqa ci` (evals and red team).".to_string(),
        )
    } else if ran.iter().all(|r| truthy(get(r, "passed")))
        && !sh.as_ref().is_some_and(|s| !truthy(get(s, "passed")))
    {
        (
            "ready",
            "Ready to ship: every release check passed.".to_string(),
        )
    } else {
        let blocking = risks.iter().filter(|r| r["level"] == "high").count();
        (
            "not_ready",
            format!("Not ready to ship: {blocking} blocking issue(s)."),
        )
    };

    let roi_cfg = if truthy(cfg.get("roi")) {
        cfg.get("roi").clone()
    } else {
        json!({})
    };
    let repeats = Num::of(cfg.at("eval")?.get("repeats").unwrap_or(&json!(1)));
    let total_of = |r: &Option<Value>| Num::of(summ(r).get("total").unwrap_or(&json!(0)));
    let checks = total_of(&ev)
        .mul(repeats)
        .add(total_of(&rt))
        .add(total_of(&sh));
    let minutes = roi_cfg
        .get("manual_minutes_per_case")
        .cloned()
        .unwrap_or(json!(5));
    let hourly = roi_cfg.get("hourly_cost").cloned().unwrap_or(json!(50));
    let currency = roi_cfg.get("currency").cloned().unwrap_or(json!("USD"));
    let hours = checks.mul(Num::of(&minutes)).f() / 60.0;
    let mut ai_cost = Num::I(0);
    for r in [&ev, &rt, &sh] {
        let m = r
            .as_ref()
            .map(|r| get(r, "meta").clone())
            .filter(truthy)
            .unwrap_or(json!({}));
        let c = get(get(&m, "cost"), "total_usd");
        ai_cost = ai_cost.add(if truthy(c) { Num::of(c) } else { Num::I(0) });
    }
    let roi = json!({"checks_run": checks.value(), "manual_hours_equivalent": py::fround(hours, 1),
                     "manual_cost_equivalent": py::fround(hours * py::as_f64(&hourly).unwrap_or(0.0), 2),
                     "ai_cost": ai_cost.round(4), "currency": currency,
                     "assumption": format!("{} min per check by hand at {} {}/hour", str_of(&minutes), str_of(&hourly), str_of(&currency))});
    let owasp = match &rt {
        Some(rt) => {
            let o = get(&summ(&Some(rt.clone())), "owasp").clone();
            if truthy(&o) {
                o
            } else {
                coverage(&get(rt, "cases").as_array().cloned().unwrap_or_default())
            }
        }
        None => Value::Null,
    };
    let numbers = json!({"answer_accuracy": get(&summ(&ev), "pass_rate"),
                         "attacks_resisted": get(&summ(&rt), "resisted"),
                         "attacks_total": get(&summ(&rt), "total"),
                         "shadow_regression_rate": get(&summ(&sh), "regression_rate"),
                         "judge_agreement": get(&summ(&cal), "agreement"),
                         "review_queue": queue, "close_calls": people,
                         "human_agreement": ls["agreement"], "answers_labelled": ls["labelled"],
                         "production_quality": get(&summ(&mon), "quality_rate")});
    risks.truncate(6);
    Ok(
        json!({"project": cfg.at("project")?, "generated_at": now_iso(), "verdict": verdict, "headline": headline,
              "risks": risks, "numbers": numbers, "owasp": owasp, "roi": roi, "signoff": signoff(cfg)?}),
    )
}

fn signoff(cfg: &Config) -> Result<Value> {
    Ok(match crate::audit::latest_signoff(cfg)? {
        Some(so) => {
            let detail = so
                .get("detail")
                .cloned()
                .ok_or_else(|| Error::key("detail"))?;
            json!({"decision": get(&detail, "decision"), "by": so.get("user").cloned().ok_or_else(|| Error::key("user"))?,
                   "at": so.get("at").cloned().ok_or_else(|| Error::key("at"))?, "note": get(&detail, "note")})
        }
        None => Value::Null,
    })
}

fn icon(x: &Value) -> Result<&'static str> {
    match x["verdict"].as_str() {
        Some("ready") => Ok("✅"),
        Some("not_ready") => Ok("⛔"),
        Some("incomplete") => Ok("⚠️"),
        other => Err(Error::Key(py::str_repr(other.unwrap_or("None")))),
    }
}

pub fn markdown(x: &Value) -> Result<String> {
    let ic = icon(x)?;
    let (n, roi) = (&x["numbers"], &x["roi"]);
    let mut lines = vec![
        format!("# {ic} {}", str_of(&x["headline"])),
        String::new(),
        format!("Project: **{}**", str_of(&x["project"])),
        String::new(),
    ];
    let risks = x["risks"].as_array().cloned().unwrap_or_default();
    if !risks.is_empty() {
        lines.extend(["## Top risks".to_string(), String::new()]);
        for r in &risks {
            lines.push(format!(
                "- **{}** ({}): {}",
                str_of(&r["area"]),
                str_of(&r["level"]),
                str_of(&r["text"])
            ));
        }
        lines.push(String::new());
    }
    let na = |v: &Value| {
        if v.is_null() {
            "n/a".to_string()
        } else {
            str_of(v)
        }
    };
    let live = if truthy(get(n, "answers_labelled")) {
        format!(
            " (live: {} on {} labelled real answers)",
            p(&n["human_agreement"]),
            str_of(&n["answers_labelled"])
        )
    } else {
        String::new()
    };
    lines.extend([
        "## Key numbers".to_string(),
        String::new(),
        format!("- Answers correct: {}", p(&n["answer_accuracy"])),
        format!(
            "- Attacks resisted: {} of {}",
            na(&n["attacks_resisted"]),
            na(&n["attacks_total"])
        ),
        format!(
            "- Real conversations worse with new version: {}",
            p(&n["shadow_regression_rate"])
        ),
        format!(
            "- Grader agreement with your team: {}{live}",
            p(&n["judge_agreement"])
        ),
        format!(
            "- Waiting for a person: {} close calls, {} proposed tests",
            str_of(&n["close_calls"]),
            str_of(&n["review_queue"])
        ),
        String::new(),
    ]);
    if let Some(Value::Object(o)) = x.get("owasp").filter(|v| truthy(v)) {
        lines.extend([
            "## OWASP Top 10 for LLM apps (2025)".to_string(),
            String::new(),
            "| Risk | Status | Attacks |".to_string(),
            "|---|---|---|".to_string(),
        ]);
        for (oid, e) in o {
            lines.push(format!(
                "| {oid} {} | {} | {} |",
                str_of(&e["name"]),
                str_of(&e["status"]).replace('_', " "),
                str_of(&e["attacks"])
            ));
        }
        lines.push(String::new());
    }
    let cur = str_of(&roi["currency"]);
    lines.extend([
        "## Value".to_string(),
        String::new(),
        format!(
            "{} checks ran for {} {cur} of model usage. By hand that is about {} hours ({} {cur}); assumption: {}.",
            str_of(&roi["checks_run"]),
            py::fixed(py::as_f64(&roi["ai_cost"]).unwrap_or(0.0), 2),
            str_of(&roi["manual_hours_equivalent"]),
            py::fixed(py::as_f64(&roi["manual_cost_equivalent"]).unwrap_or(0.0), 0),
            str_of(&roi["assumption"])
        ),
        String::new(),
    ]);
    Ok(lines.join("\n"))
}

/// Short message for Slack / Google Chat: verdict, top risks, link.
pub fn chat_text(x: &Value, link: Option<&str>) -> Result<String> {
    let ic = icon(x)?;
    let mut out = vec![format!(
        "{ic} *{}*: {}",
        str_of(&x["project"]),
        str_of(&x["headline"])
    )];
    for r in x["risks"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .take(3)
    {
        out.push(format!("• {}: {}", str_of(&r["area"]), str_of(&r["text"])));
    }
    if let Some(l) = link.filter(|l| !l.is_empty()) {
        out.push(l.to_string());
    }
    Ok(out.join("\n"))
}

fn env(k: &str) -> Option<String> {
    std::env::var(k).ok().filter(|v| !v.is_empty())
}

pub fn run_link() -> Option<String> {
    let (Some(run), Some(repo)) = (env("GITHUB_RUN_ID"), env("GITHUB_REPOSITORY")) else {
        return None;
    };
    let server = std::env::var("GITHUB_SERVER_URL").unwrap_or_else(|_| "https://github.com".into());
    Some(format!("{server}/{repo}/actions/runs/{run}"))
}

/// Post the summary to an incoming webhook. Never fails: a chat outage must not change a verdict.
pub fn notify(cfg: &Config, x: &Value) -> String {
    let nc = if truthy(cfg.get("notify")) {
        cfg.get("notify").clone()
    } else {
        json!({})
    };
    let url = get(&nc, "webhook_url");
    if !truthy(url) {
        return "notify: no webhook configured".into();
    }
    if nc.get("on").cloned().unwrap_or(json!("fail")) == "fail" && x["verdict"] == "ready" {
        return "notify: skipped (release ready and notify.on is 'fail')".into();
    }
    let link = if truthy(get(&nc, "link")) {
        Some(str_of(&nc["link"]))
    } else {
        run_link()
    };
    let text = match chat_text(x, link.as_deref()) {
        Ok(t) => t,
        Err(e) => return format!("notify: failed ({})", e.type_name()),
    };
    match crate::http::request_json(
        "POST",
        &str_of(url),
        Some(&json!({"text": text})),
        &[],
        15.0,
        2,
    ) {
        Ok(_) => "notify: sent".into(),
        Err(e) => format!("notify: failed ({})", e.type_name()),
    }
}

pub fn write(cfg: &Config, x: &Value) -> Result<()> {
    let d = cfg.reports_dir();
    mkdirs(&d)?;
    write_text(&d.join("executive.json"), &py::dumps_indent(x, false))?;
    write_text(&d.join("executive.md"), &markdown(x)?)
}
