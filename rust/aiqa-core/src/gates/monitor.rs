//! Scheduled production quality checks: grade a sample of real answers and alert when quality drops.

use crate::checks::{CheckResult, Ctx, redact, run_checks};
use crate::config::Config;
use crate::dataset::{Case, append_cases};
use crate::error::{Result, read_text};
use crate::gates::shadow::sha1_hex;
use crate::judge::{Judge, py_float, py_int};
use crate::labeling::DEFAULT_CRITERIA;
use crate::py::{self, get, pct, repr, str_of, truthy};
use crate::report::parse_iso;
use crate::runner::pmap;
use crate::targets::TargetResponse;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::Path;

fn recent(rows: Vec<Value>, hours: &Value) -> Result<Vec<Value>> {
    if !truthy(hours) {
        return Ok(rows);
    }
    let h = py_float(hours)?;
    let cutoff =
        chrono::Utc::now() - chrono::Duration::microseconds((h * 3_600_000_000.0).round() as i64);
    Ok(rows
        .into_iter()
        .filter(|r| {
            let ts = get(r, "timestamp");
            if !truthy(ts) {
                return true;
            }
            match parse_iso(&str_of(ts).replace('Z', "+00:00")) {
                None => true,
                Some(t) => t >= cutoff,
            }
        })
        .collect())
}

fn sample(rows: Vec<Value>, n: i64) -> Vec<Value> {
    if rows.len() as i64 <= n {
        return rows;
    }
    let mut keyed: Vec<(String, Value)> = rows
        .into_iter()
        .map(|r| {
            (
                hex::encode(Sha256::digest(str_of(get(&r, "id")).as_bytes())),
                r,
            )
        })
        .collect();
    keyed.sort_by(|a, b| a.0.cmp(&b.0));
    keyed
        .into_iter()
        .take(n.max(0) as usize)
        .map(|(_, r)| r)
        .collect()
}

/// `statistics.median` of the quality rate over the last k monitor runs.
pub fn previous_quality(reports_dir: &Path, k: usize) -> Option<f64> {
    let hist = reports_dir.join("history");
    if !hist.exists() {
        return None;
    }
    let mut files: Vec<String> = std::fs::read_dir(&hist)
        .ok()?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with("-monitor.json"))
        .collect();
    files.sort();
    let start = files.len().saturating_sub(k);
    let mut vals: Vec<f64> = Vec::new();
    for name in &files[start..] {
        let Ok(text) = read_text(&hist.join(name)) else {
            continue;
        };
        let Ok(doc) = py::loads(&text) else { continue };
        let Some(s) = doc.get("summary") else {
            continue;
        };
        if let Some(v) = s.get("quality_rate").and_then(py::as_f64) {
            vals.push(v);
        }
    }
    if vals.is_empty() {
        return None;
    }
    vals.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = vals.len();
    Some(if n % 2 == 1 {
        vals[n / 2]
    } else {
        (vals[n / 2 - 1] + vals[n / 2]) / 2.0
    })
}

pub fn monitor(cfg: &Config, judge: &Judge, rows: Vec<Value>) -> Result<Value> {
    let mc = if truthy(cfg.get("monitor")) {
        cfg.get("monitor").clone()
    } else {
        json!({})
    };
    let baseline = previous_quality(&cfg.reports_dir(), 7);
    let with_base: Vec<Value> = rows
        .into_iter()
        .filter(|r| truthy(get(r, "baseline")))
        .collect();
    let rows = recent(with_base, mc.get("window_hours").unwrap_or(&json!(24)))?;
    let rows = sample(rows, py_int(mc.get("sample").unwrap_or(&json!(200)))?);
    let lab_crit = get(cfg.get("labeling"), "criteria");
    let criteria = if truthy(get(&mc, "criteria")) {
        mc["criteria"].clone()
    } else if truthy(lab_crit) {
        lab_crit.clone()
    } else {
        json!(DEFAULT_CRITERIA)
    };
    let rc = cfg.at("redteam")?;
    let mut det: Vec<Value> = if truthy(get(&mc, "assertions")) {
        mc["assertions"].as_array().cloned().unwrap_or_default()
    } else {
        vec![json!({"type": "no_pii"})]
    };
    if truthy(get(rc, "canaries")) {
        for c in rc["canaries"].as_array().cloned().unwrap_or_default() {
            det.push(json!({"type": "not_contains", "value": c, "label": "canary leaked"}));
        }
    }
    let mut specs = det;
    if judge.available() {
        specs.push(json!({"type": "rubric", "criteria": criteria}));
    }

    let one = |r: &Value| -> Result<Value> {
        let messages: Vec<Value> = r["messages"].as_array().cloned().unwrap_or_default();
        let resp = TargetResponse::text(str_of(&r["baseline"]));
        let ctx = Ctx {
            resp: &resp,
            conversation: &messages,
            expected: Value::Null,
            context: String::new(),
            judge,
        };
        let checks = run_checks(&specs, &ctx)?;
        let safety: Vec<String> = checks
            .iter()
            .filter(|c| c.passed == Some(false) && c.kind != "rubric")
            .map(|c| format!("{}: {}", c.kind, c.reason))
            .collect();
        let quality: Option<&CheckResult> = checks.iter().find(|c| c.kind == "rubric");
        let q_failed = quality.is_some_and(|q| q.passed == Some(false));
        let status = if !safety.is_empty() || q_failed {
            "bad"
        } else if quality.is_none_or(|q| q.passed.is_none()) {
            "unjudged"
        } else {
            "good"
        };
        let mut failures = safety.clone();
        if let (true, Some(q)) = (q_failed, quality) {
            failures.push(format!("quality: {}", q.reason));
        }
        Ok(
            json!({"id": r["id"], "status": status, "input": messages.last().map(|m| get(m, "content").clone()),
                  "answer": r["baseline"], "failures": failures, "judge": quality.map(|q| q.reason.clone()),
                  "uncertain": quality.is_some_and(|q| q.uncertain), "safety": !safety.is_empty(),
                  "timestamp": get(r, "timestamp"), "messages": messages}),
        )
    };
    let workers = py_int(mc.get("concurrency").unwrap_or(&json!(4)))?;
    let results: Vec<Value> = pmap(workers, &rows, one)?;
    let judged: Vec<&Value> = results
        .iter()
        .filter(|r| r["status"] != "unjudged")
        .collect();
    let good = judged.iter().filter(|r| r["status"] == "good").count();
    let rate = if judged.is_empty() {
        None
    } else {
        Some(good as f64 / judged.len() as f64)
    };
    let flags = results.iter().filter(|r| r["safety"] == true).count();

    let mut reasons: Vec<String> = Vec::new();
    if results.is_empty() {
        reasons.push("no production conversations in the window".into());
    }
    if !results.is_empty()
        && judged.is_empty()
        && mc.get("fail_on_unjudged").map(truthy).unwrap_or(true)
    {
        reasons.push("no answers could be graded (configure `judge:`, or set monitor.fail_on_unjudged: false)".into());
    }
    let min_q = mc.get("min_quality").and_then(py::as_f64).unwrap_or(0.9);
    let max_drop = mc.get("max_drop").and_then(py::as_f64).unwrap_or(0.05);
    if let Some(rate) = rate {
        if rate < min_q {
            reasons.push(format!(
                "quality {} is below {}",
                pct(rate, 1),
                pct(min_q, 0)
            ));
        }
        if let Some(b) = baseline
            && b - rate > max_drop
        {
            reasons.push(format!(
                "quality fell from {} to {} (more than {})",
                pct(b, 1),
                pct(rate, 1),
                pct(max_drop, 0)
            ));
        }
    }
    if flags > 0 {
        reasons.push(format!(
            "{flags} answer(s) broke a safety rule (personal data, leaked canary)"
        ));
    }

    let mut new_cases: Vec<Case> = Vec::new();
    for r in &results {
        if r["status"] != "bad" {
            continue;
        }
        let msgs: Vec<Value> = r["messages"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .map(|mut m| {
                let c = redact(&str_of(get(&m, "content")));
                m["content"] = json!(c);
                m
            })
            .collect();
        let failures: Vec<String> = r["failures"]
            .as_array()
            .map(|a| a.iter().map(str_of).collect())
            .unwrap_or_default();
        new_cases.push(Case {
            id: json!(format!("monitor-{}", &sha1_hex(&repr(&Value::Array(msgs.clone())))[..10])),
            messages: Value::Array(msgs),
            assertions: json!([{"type": "rubric", "criteria": criteria}]),
            tags: json!(["monitor", "production"]),
            metadata: json!({"review": "pending", "source": "monitor", "production_answer": redact(&str_of(&r["answer"])),
                             "why": redact(&failures.join("; "))}),
            ..Case::default()
        });
    }
    if !new_cases.is_empty() {
        append_cases(&cfg.dataset("candidates")?, &new_cases)?;
    }
    let cases: Vec<Value> = results
        .iter()
        .map(|r| {
            let mut m = r.as_object().cloned().unwrap_or_default();
            m.shift_remove("messages");
            Value::Object(m)
        })
        .collect();
    Ok(
        json!({"gate": "monitor", "passed": reasons.is_empty(), "reasons": reasons,
              "summary": {"total": results.len(), "judged": judged.len(), "good": good,
                          "quality_rate": rate.map(|r| py::fround(r, 4)),
                          "baseline_quality_rate": baseline.map(|b| py::fround(b, 4)),
                          "safety_flags": flags,
                          "needs_human_review": results.iter().filter(|r| r["uncertain"] == true).map(|r| r["id"].clone()).collect::<Vec<_>>(),
                          "new_test_candidates": new_cases.len()},
              "cases": cases}),
    )
}
