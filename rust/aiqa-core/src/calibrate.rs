//! Measure how often the LLM judge agrees with your people, before you let it gate releases.

use crate::checks::{Ctx, run_checks};
use crate::error::{Error, Result, read_text, write_text};
use crate::judge::Judge;
use crate::py::{self, get, pct, str_of, truthy};
use crate::report::now_iso;
use crate::targets::TargetResponse;
use serde_json::{Value, json};
use std::path::Path;

fn key<'a>(r: &'a Value, k: &str) -> Result<&'a Value> {
    r.get(k).ok_or_else(|| Error::key(k))
}

pub fn calibrate(judge: &mut Judge, path: &Path, out_dir: &Path) -> Result<Value> {
    if !judge.available() {
        return Err(Error::Exit(
            "calibration needs a judge: configure `judge:` in qa.yaml".into(),
        ));
    }
    let mut rows: Vec<Value> = Vec::new();
    for line in py::splitlines(&read_text(path)?) {
        if !py::strip(line).is_empty() {
            rows.push(py::loads(line).map_err(|e| Error::Value(e.to_string()))?);
        }
    }
    let saved = judge.require_calibration;
    judge.require_calibration = false;
    let res = run_rows(judge, path, &mut rows);
    judge.require_calibration = saved;
    let (agree, false_pass, false_fail, uncertain, cases) = res?;
    let n = if rows.is_empty() { 1 } else { rows.len() };
    let negs = rows
        .iter()
        .filter(|r| r.get("label").and_then(Value::as_str) == Some("fail"))
        .count();
    let neg = if negs == 0 { 1 } else { negs };
    let agreement = agree as f64 / n as f64;
    let fpr = false_pass as f64 / neg as f64;
    let summary = json!({"total": rows.len(), "agreement": py::f(agreement), "false_pass_rate": py::f(fpr),
                         "false_fail": false_fail, "uncertain": uncertain});
    let model = judge
        .client
        .as_ref()
        .map(|c| c.model().to_string())
        .unwrap_or_default();
    let mut record = json!({"fingerprint": judge.fingerprint(), "model": model, "at": now_iso()});
    for (k, v) in summary.as_object().cloned().unwrap_or_default() {
        record[k] = v;
    }
    write_text(
        &out_dir.join("judge_calibration.json"),
        &py::dumps_indent(&record, true),
    )?;
    judge.calibration = Some(record);
    let mut ok = agreement >= judge.min_agreement && fpr <= judge.max_false_pass_rate;
    let mut reasons: Vec<String> = Vec::new();
    if !ok {
        reasons.push(format!(
            "judge agreement {} / false-pass {} misses targets ({} / {})",
            pct(agreement, 0),
            pct(fpr, 0),
            pct(judge.min_agreement, 0),
            pct(judge.max_false_pass_rate, 0)
        ));
    }
    if rows.len() < 30 {
        reasons.push(format!(
            "only {} labelled examples; use at least 30, ideally 100+, with real failures included",
            rows.len()
        ));
        ok = false;
    }
    Ok(
        json!({"gate": "calibrate", "passed": ok, "reasons": reasons, "summary": summary, "cases": cases}),
    )
}

type Tally = (i64, i64, i64, i64, Vec<Value>);

fn run_rows(judge: &Judge, path: &Path, rows: &mut [Value]) -> Result<Tally> {
    let (mut agree, mut false_pass, mut false_fail, mut uncertain) = (0, 0, 0, 0);
    let mut cases = Vec::new();
    for (i, r) in rows.iter_mut().enumerate() {
        let msgs: Vec<Value> = if truthy(get(r, "messages")) {
            r["messages"].as_array().cloned().unwrap_or_default()
        } else {
            vec![json!({"role": "user", "content": key(r, "input")?})]
        };
        let ctx_v = r.get("context").cloned().unwrap_or(json!(""));
        let ctx_s = if ctx_v.is_null() {
            "None".to_string()
        } else {
            str_of(&ctx_v)
        };
        if let Some(rest) = ctx_s.strip_prefix("file:") {
            let p = path.parent().unwrap_or(Path::new("")).join(rest);
            r["context"] = json!(read_text(&p)?);
        }
        let context = match r.get("context") {
            None | Some(Value::Null) => String::new(),
            Some(v) => str_of(v),
        };
        let resp = TargetResponse::text(str_of(key(r, "output")?));
        let ctx = Ctx {
            resp: &resp,
            conversation: &msgs,
            expected: get(r, "expected").clone(),
            context,
            judge,
        };
        let check = key(r, "check")?.clone();
        let res = run_checks(&[check], &ctx)?.remove(0);
        let label = key(r, "label")?.clone();
        let human = label == "pass";
        let got = res.passed == Some(true);
        agree += i64::from(got == human);
        false_pass += i64::from(got && !human);
        false_fail += i64::from(human && !got);
        uncertain += i64::from(res.uncertain);
        let said = if got { "pass" } else { "fail" };
        let failures: Vec<String> = if got == human {
            vec![]
        } else {
            vec![format!(
                "judge said {said}, human said {}: {}",
                str_of(&label),
                res.reason
            )]
        };
        cases.push(json!({"id": r.get("id").cloned().unwrap_or_else(|| json!(format!("cal-{}", i + 1))),
                          "status": if got == human { "pass" } else { "fail" },
                          "human": label, "judge": said, "reason": res.reason, "failures": failures}));
    }
    Ok((agree, false_pass, false_fail, uncertain, cases))
}
