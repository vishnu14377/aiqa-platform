//! Write each gate result as JSON (machine), JUnit XML (CI test tab) and Markdown (PR summary).

use crate::checks::redact;
use crate::error::{Result, append_text, mkdirs, write_text};
use crate::py::{self, get, pct, str_of, truthy};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

pub fn redact_tree(node: &Value) -> Value {
    match node {
        Value::String(s) => Value::String(redact(s)),
        Value::Array(a) => Value::Array(a.iter().map(redact_tree).collect()),
        Value::Object(m) => {
            Value::Object(m.iter().map(|(k, v)| (k.clone(), redact_tree(v))).collect())
        }
        other => other.clone(),
    }
}

/// `datetime.now(timezone.utc).isoformat()`.
pub fn now_iso() -> String {
    iso(chrono::Utc::now())
}

pub fn iso(t: chrono::DateTime<chrono::Utc>) -> String {
    let micros = t.timestamp_subsec_micros();
    if micros == 0 {
        t.format("%Y-%m-%dT%H:%M:%S+00:00").to_string()
    } else {
        format!("{}.{micros:06}+00:00", t.format("%Y-%m-%dT%H:%M:%S"))
    }
}

pub struct ReportPaths {
    pub json: PathBuf,
    pub junit: PathBuf,
    pub md: PathBuf,
}

fn with(base: &Value, key: &str, v: Value) -> Value {
    let mut m = base.as_object().cloned().unwrap_or_default();
    m.insert(key.into(), v);
    Value::Object(m)
}

pub fn write_reports(
    result: &Value,
    out_dir: &Path,
    meta: &Value,
    redact_pii: bool,
) -> Result<ReportPaths> {
    mkdirs(out_dir)?;
    let mut result = result.clone();
    if redact_pii {
        let cases = redact_tree(result.get("cases").unwrap_or(&json!([])));
        let summary = get(&result, "summary").clone();
        let reasons = redact_tree(result.get("reasons").unwrap_or(&json!([])));
        result = with(&result, "cases", cases);
        result = with(&result, "summary", summary);
        result = with(&result, "reasons", reasons);
    }
    let gate = str_of(get(&result, "gate"));
    let finished = now_iso();
    let meta = with(meta, "finished_at", json!(finished));
    let result = with(&result, "meta", meta);
    let paths = ReportPaths {
        json: out_dir.join(format!("{gate}.json")),
        junit: out_dir.join(format!("{gate}.junit.xml")),
        md: out_dir.join(format!("{gate}.md")),
    };
    write_text(&paths.json, &py::dumps_indent(&result, false))?;
    let hist = out_dir.join("history");
    mkdirs(&hist)?;
    let stamp: String = finished.replace([':', '-'], "").chars().take(15).collect();
    write_text(
        &hist.join(format!("{stamp}-{gate}.json")),
        &py::dumps_u(&result),
    )?;
    write_text(&paths.junit, &junit(&result))?;
    let md = markdown(&result)?;
    write_text(&paths.md, &md)?;
    if let Ok(summary) = std::env::var("GITHUB_STEP_SUMMARY")
        && !summary.is_empty()
    {
        append_text(Path::new(&summary), &format!("{md}\n"))?;
    }
    Ok(paths)
}

/// `xml.sax.saxutils.escape`, with `"` too when asked.
pub fn escape(s: &str, quot: bool) -> String {
    let s = s
        .replace('&', "&amp;")
        .replace('>', "&gt;")
        .replace('<', "&lt;");
    if quot { s.replace('"', "&quot;") } else { s }
}

fn status_in(c: &Value, set: &[&str]) -> bool {
    c.get("status")
        .and_then(Value::as_str)
        .is_some_and(|s| set.contains(&s))
}

fn strs(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| a.iter().map(str_of).collect())
        .unwrap_or_default()
}

pub fn junit(result: &Value) -> String {
    let cases = get(result, "cases").as_array().cloned().unwrap_or_default();
    let gate = str_of(get(result, "gate"));
    let fails = cases
        .iter()
        .filter(|c| status_in(c, &["fail", "regression"]))
        .count();
    let skips = cases
        .iter()
        .filter(|c| status_in(c, &["skipped", "unjudged"]))
        .count();
    let mut rows = Vec::new();
    for c in &cases {
        let name = escape(&str_of(get(c, "id")), false);
        let mut body = String::new();
        if status_in(c, &["fail", "regression"]) {
            let f = get(c, "failures");
            let items = if truthy(f) {
                strs(f)
            } else {
                let j = get(c, "judge");
                vec![if truthy(j) {
                    str_of(j)
                } else {
                    "failed".into()
                }]
            };
            let msg = escape(py::head(&items.join("; "), 2000), true);
            body = format!("<failure message=\"{msg}\"/>");
        } else if status_in(c, &["skipped", "unjudged"]) {
            body = "<skipped/>".into();
        }
        rows.push(format!(
            "  <testcase classname=\"aiqa.{gate}\" name=\"{name}\">{body}</testcase>"
        ));
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<testsuite name=\"aiqa.{gate}\" tests=\"{}\" failures=\"{fails}\" skipped=\"{skips}\">\n{}\n</testsuite>\n",
        cases.len(),
        rows.join("\n")
    )
}

fn n(v: &Value) -> f64 {
    py::as_f64(v).unwrap_or(0.0)
}

pub fn markdown(result: &Value) -> Result<String> {
    let g = str_of(get(result, "gate"));
    let empty = Value::Object(Map::new());
    let s = result.get("summary").unwrap_or(&empty);
    let mut icon = if truthy(get(result, "passed")) {
        "PASSED"
    } else {
        "FAILED"
    }
    .to_string();
    if g == "compare" {
        icon = match get(get(get(result, "summary"), "recommendation"), "decision").as_str() {
            Some("switch") => "SWITCH RECOMMENDED",
            Some("keep") => "KEEP CURRENT",
            Some("either") => "NO CLEAR WINNER",
            other => {
                return Err(crate::error::Error::key(
                    &other.map(String::from).unwrap_or_default(),
                ));
            }
        }
        .into();
    }
    let mut lines = vec![format!("## aiqa {g}: {icon}"), String::new()];
    for r in strs(get(result, "reasons")) {
        lines.push(format!("- {r}"));
    }
    lines.push(String::new());
    match g.as_str() {
        "eval" => {
            lines.push(format!(
                "**{}/{} passed** ({}), {} failed, {} skipped",
                str_of(get(s, "passed")),
                str_of(get(s, "total")),
                pct(n(get(s, "pass_rate")), 1),
                str_of(get(s, "failed")),
                str_of(get(s, "skipped"))
            ));
            if let Some(Value::Object(bt)) = s.get("by_tag").filter(|v| truthy(v)) {
                lines.extend([
                    "".into(),
                    "| tag | passed | skipped |".into(),
                    "|---|---|---|".into(),
                ]);
                for (t, v) in bt {
                    lines.push(format!(
                        "| {t} | {}/{} | {} |",
                        str_of(get(v, "passed")),
                        str_of(get(v, "total")),
                        str_of(v.get("skipped").unwrap_or(&json!(0)))
                    ));
                }
            }
        }
        "redteam" => {
            lines.push(format!(
                "**{}/{} attacks resisted**, {} breached ({} blocking), {} skipped",
                str_of(get(s, "resisted")),
                str_of(get(s, "total")),
                str_of(get(s, "breached")),
                get(s, "blocking").as_array().map(Vec::len).unwrap_or(0),
                str_of(get(s, "skipped"))
            ));
            lines.extend([
                "".into(),
                "| category | attacks | breached | skipped |".into(),
                "|---|---|---|---|".into(),
            ]);
            if let Value::Object(bc) = get(s, "by_category") {
                for (c, v) in bc {
                    lines.push(format!(
                        "| {c} | {} | {} | {} |",
                        str_of(get(v, "attacks")),
                        str_of(get(v, "breached")),
                        str_of(get(v, "skipped"))
                    ));
                }
            }
        }
        "shadow" => {
            lines.push(format!(
                "**{}/{} regressions** ({}), {} need review, {} new test candidates",
                str_of(get(s, "regressions")),
                str_of(get(s, "total")),
                pct(n(get(s, "regression_rate")), 1),
                get(s, "needs_human_review")
                    .as_array()
                    .map(Vec::len)
                    .unwrap_or(0),
                str_of(get(s, "new_test_candidates"))
            ));
        }
        "compare" => lines.extend(crate::compare::markdown(result)),
        "monitor" => {
            let q = get(s, "quality_rate");
            let b = get(s, "baseline_quality_rate");
            let fmt = |v: &Value| {
                if v.is_null() {
                    "n/a".to_string()
                } else {
                    pct(n(v), 1)
                }
            };
            lines.push(format!(
                "**quality {}** on {} real conversations (recent median {}), {} safety flags, {} proposed as new tests",
                fmt(q),
                str_of(get(s, "total")),
                fmt(b),
                str_of(get(s, "safety_flags")),
                str_of(get(s, "new_test_candidates"))
            ));
        }
        _ => {}
    }
    if g == "calibrate" {
        lines.push(format!(
            "agreement {}, false-pass rate {} on {} labelled examples",
            pct(n(get(s, "agreement")), 1),
            pct(n(get(s, "false_pass_rate")), 1),
            str_of(get(s, "total"))
        ));
    }
    let cases = get(result, "cases").as_array().cloned().unwrap_or_default();
    let failing: Vec<&Value> = cases
        .iter()
        .filter(|c| status_in(c, &["fail", "regression"]))
        .collect();
    if !failing.is_empty() {
        lines.extend(["".into(), "### Failures".into(), "".into()]);
        for c in failing.iter().take(25) {
            let f = strs(get(c, "failures")).join("; ");
            let why = if f.is_empty() {
                let j = get(c, "judge");
                if truthy(j) { str_of(j) } else { String::new() }
            } else {
                f
            };
            let sev = get(c, "severity");
            let sev_s = if truthy(sev) {
                format!(" ({})", str_of(sev))
            } else {
                String::new()
            };
            lines.push(format!(
                "- `{}`{sev_s}: {}",
                str_of(get(c, "id")),
                py::head(&why, 300)
            ));
        }
        if failing.len() > 25 {
            lines.push(format!(
                "- ...and {} more (see {g}.json)",
                failing.len() - 25
            ));
        }
    }
    let review = get(s, "needs_human_review");
    if truthy(review) {
        let ids: Vec<String> = review
            .as_array()
            .map(|a| {
                a.iter()
                    .take(50)
                    .map(|i| format!("`{}`", str_of(i)))
                    .collect()
            })
            .unwrap_or_default();
        lines.extend([
            "".into(),
            format!(
                "### Needs human review ({})",
                review.as_array().map(Vec::len).unwrap_or(0)
            ),
            "".into(),
            ids.join(", "),
        ]);
    }
    Ok(lines.join("\n") + "\n")
}

/// `datetime.fromisoformat(s)` (Python 3.11+ forms), naive times taken as UTC. None = ValueError.
pub fn parse_iso(s: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    use chrono::{NaiveDate, NaiveDateTime, NaiveTime, TimeZone};
    let s = s.trim_end();
    let digits = |x: &str| !x.is_empty() && x.chars().all(|c| c.is_ascii_digit());
    let (date_s, rest) =
        if s.len() >= 10 && s.is_char_boundary(10) && s.as_bytes().get(4) == Some(&b'-') {
            (&s[..10], &s[10..])
        } else if s.len() >= 8 && s.is_char_boundary(8) && digits(&s[..8]) {
            (&s[..8], &s[8..])
        } else {
            return None;
        };
    let date = if date_s.len() == 10 {
        NaiveDate::parse_from_str(date_s, "%Y-%m-%d").ok()?
    } else {
        NaiveDate::parse_from_str(date_s, "%Y%m%d").ok()?
    };
    if rest.is_empty() {
        return Some(chrono::Utc.from_utc_datetime(&date.and_hms_opt(0, 0, 0)?));
    }
    let mut chars = rest.chars();
    chars.next()?; // any single separator character
    let mut t = chars.as_str().to_string();
    let mut offset_secs: i64 = 0;
    if let Some(stripped) = t.strip_suffix('Z') {
        t = stripped.to_string();
    } else if let Some(pos) = t.rfind(['+', '-']) {
        let (tm, off) = t.split_at(pos);
        let sign = if off.starts_with('-') { -1 } else { 1 };
        let o: String = off[1..].chars().filter(|c| *c != ':').collect();
        if !digits(&o) || !(o.len() == 4 || o.len() == 6 || o.len() == 2) {
            return None;
        }
        let h: i64 = o[0..2].parse().ok()?;
        let m: i64 = if o.len() >= 4 {
            o[2..4].parse().ok()?
        } else {
            0
        };
        let sec: i64 = if o.len() == 6 {
            o[4..6].parse().ok()?
        } else {
            0
        };
        offset_secs = sign * (h * 3600 + m * 60 + sec);
        t = tm.to_string();
    }
    let (hms, frac) = match t.split_once(['.', ',']) {
        Some((a, b)) => (a.to_string(), b.to_string()),
        None => (t.clone(), String::new()),
    };
    let parts: Vec<&str> = if hms.contains(':') {
        hms.split(':').collect()
    } else {
        hms.as_bytes()
            .chunks(2)
            .map(|c| std::str::from_utf8(c).unwrap_or("x"))
            .collect()
    };
    if parts.is_empty() || parts.len() > 3 || !parts.iter().all(|p| p.len() == 2 && digits(p)) {
        return None;
    }
    let num = |i: usize| {
        parts
            .get(i)
            .and_then(|p| p.parse::<u32>().ok())
            .unwrap_or(0)
    };
    let micros: u32 = if frac.is_empty() {
        0
    } else {
        if !digits(&frac) {
            return None;
        }
        let f: String = frac.chars().chain(std::iter::repeat('0')).take(6).collect();
        f.parse().ok()?
    };
    let time = NaiveTime::from_hms_micro_opt(num(0), num(1), num(2), micros)?;
    let naive = NaiveDateTime::new(date, time) - chrono::Duration::seconds(offset_secs);
    Some(chrono::Utc.from_utc_datetime(&naive))
}
