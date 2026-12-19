//! Gate 2: run the golden dataset on every change and decide pass/fail.

use crate::config::{Config, ps};
use crate::dataset::{Case, load_cases};
use crate::error::{Result, read_text};
use crate::judge::{Judge, py_int};
use crate::py::{self, get, pct, repr, str_of, truthy};
use crate::runner::{CaseResult, pmap, run_case};
use crate::targets::Target;
use indexmap::IndexMap;
use serde_json::{Value, json};
use std::path::Path;

pub fn evaluate(
    cfg: &Config,
    target: &Target,
    judge: &Judge,
    dataset: Option<&Path>,
    tags: &[String],
    baseline: Option<&Path>,
) -> Result<Value> {
    let ec = cfg.at("eval")?;
    let path = match dataset {
        Some(p) => p.to_path_buf(),
        None => cfg.dataset("golden")?,
    };
    let mut cases: Vec<Case> = load_cases(&path)?;
    if !tags.is_empty() {
        cases.retain(|c| c.tag_list().iter().any(|t| tags.contains(t)));
    }
    let defaults = cfg
        .at("defaults")?
        .get("assertions")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let workers = py_int(ec.get("concurrency").unwrap_or(&json!(4)))?;
    let repeats = py_int(ec.get("repeats").unwrap_or(&json!(1)))?;
    let policy = ec
        .get("repeat_policy")
        .map(str_of)
        .unwrap_or_else(|| "all".into());
    let results: Vec<CaseResult> = pmap(workers, &cases, |c| {
        run_case(c, target, judge, &defaults, repeats, &policy)
    })?;

    let total = results.len();
    let passed = results.iter().filter(|r| r.status == "pass").count();
    let failed: Vec<&CaseResult> = results.iter().filter(|r| r.status == "fail").collect();
    let skipped = results.iter().filter(|r| r.status == "skipped").count();
    let judged = total - skipped;
    let pass_rate = if judged > 0 {
        passed as f64 / judged as f64
    } else {
        0.0
    };

    let mut by_tag: IndexMap<String, [i64; 3]> = IndexMap::new();
    for r in &results {
        let mut ts = r.case.tag_list();
        if ts.is_empty() {
            ts = vec!["untagged".into()];
        }
        for t in ts {
            let e = by_tag.entry(t).or_insert([0, 0, 0]);
            e[1] += 1;
            e[0] += i64::from(r.status == "pass");
            e[2] += i64::from(r.status == "skipped");
        }
    }
    by_tag.sort_keys();

    let mut reasons: Vec<String> = Vec::new();
    if total == 0 || judged == 0 {
        reasons.push("no cases could be evaluated".into());
    }
    let min_rate = ec
        .get("min_pass_rate")
        .map(|v| py::as_f64(v).unwrap_or(0.0))
        .unwrap_or(1.0);
    if pass_rate < min_rate {
        let shown = ec
            .get("min_pass_rate")
            .ok_or_else(|| crate::error::Error::key("min_pass_rate"))?;
        reasons.push(format!(
            "pass rate {} is below required {}",
            pct(pass_rate, 1),
            pct(py::as_f64(shown).unwrap_or(0.0), 1)
        ));
    }
    let crit: Vec<Value> = failed
        .iter()
        .filter(|r| r.case.is_critical())
        .map(|r| r.case.id.clone())
        .collect();
    if !crit.is_empty() {
        reasons.push(format!(
            "critical cases failed: {}",
            repr(&Value::Array(crit))
        ));
    }
    if skipped > 0 && ec.get("fail_on_skipped").map(truthy).unwrap_or(true) {
        reasons.push(format!("{skipped} cases could not be judged (no judge configured, judge error, or judge declined; or set eval.fail_on_skipped: false)"));
    }
    if judge.available()
        && let Some(problem) = judge.trust_problem()
    {
        reasons.push(problem);
    }

    let mut regressions: Vec<Value> = Vec::new();
    if let Some(b) = baseline.filter(|b| b.exists()) {
        let prev_doc =
            py::loads(&read_text(b)?).map_err(|e| crate::error::Error::Value(e.to_string()))?;
        let mut prev: IndexMap<String, Value> = IndexMap::new();
        for c in get(&prev_doc, "cases")
            .as_array()
            .cloned()
            .unwrap_or_default()
        {
            let id = c.get("id").ok_or_else(|| crate::error::Error::key("id"))?;
            let st = c
                .get("status")
                .ok_or_else(|| crate::error::Error::key("status"))?;
            prev.insert(repr(id), st.clone());
        }
        regressions = results
            .iter()
            .filter(|r| {
                prev.get(&repr(&r.case.id)).and_then(Value::as_str) == Some("pass")
                    && r.status != "pass"
            })
            .map(|r| r.case.id.clone())
            .collect();
        if !regressions.is_empty() {
            let first: Vec<Value> = regressions.iter().take(10).cloned().collect();
            reasons.push(format!(
                "{} cases regressed vs baseline: {}",
                regressions.len(),
                repr(&Value::Array(first))
            ));
        }
    }

    let by_tag_v: serde_json::Map<String, Value> = by_tag
        .iter()
        .map(|(t, [p, n, k])| (t.clone(), json!({"passed": p, "total": n, "skipped": k})))
        .collect();
    Ok(json!({
        "gate": "eval",
        "passed": reasons.is_empty(),
        "reasons": reasons,
        "summary": {
            "dataset": ps(&path), "total": total, "passed": passed, "failed": failed.len(),
            "skipped": skipped, "pass_rate": py::fround(pass_rate, 4),
            "flaky": results.iter().filter(|r| r.flaky).map(|r| r.case.id.clone()).collect::<Vec<_>>(),
            "needs_human_review": results.iter().filter(|r| r.uncertain()).map(|r| r.case.id.clone()).collect::<Vec<_>>(),
            "regressions": regressions,
            "by_tag": by_tag_v,
        },
        "cases": results.iter().map(CaseResult::to_dict).collect::<Vec<_>>(),
    }))
}
