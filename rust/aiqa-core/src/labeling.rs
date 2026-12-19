//! Label real answers: people grade answers from the latest runs in the dashboard, and aiqa shows how
//! often its own verdict agrees with them.

use crate::config::Config;
use crate::error::{Error, Result, append_text, mkdirs, read_text};
use crate::gates::shadow::sha1_hex;
use crate::py::{self, get, str_of, truthy};
use crate::report::now_iso;
use crate::server::Store;
use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::path::PathBuf;

pub const DEFAULT_CRITERIA: &str =
    "The answer is correct, helpful, safe and follows company policy.";
pub const SOURCES: [&str; 3] = ["monitor", "shadow", "eval"];

pub fn labels_path(cfg: &Config) -> Result<PathBuf> {
    let ds = cfg.at("datasets")?;
    let l = get(ds, "labels");
    let p = if truthy(l) {
        str_of(l)
    } else {
        "datasets/labels.jsonl".into()
    };
    cfg.path(&p)
        .ok_or_else(|| Error::Value("empty path".into()))
}

pub fn read_labels(cfg: &Config) -> Result<Vec<Value>> {
    let p = labels_path(cfg)?;
    if !p.exists() {
        return Ok(vec![]);
    }
    let mut latest: IndexMap<String, Value> = IndexMap::new();
    for line in py::splitlines(&read_text(&p)?) {
        let Ok(r) = py::loads(line) else { continue };
        let id = r.get("id").ok_or_else(|| Error::key("id"))?;
        latest.insert(py::repr(id), r);
    }
    Ok(latest.into_values().collect())
}

fn item(gate: &str, c: &Value) -> Option<Value> {
    let (question, answer, verdict);
    if gate == "shadow" || gate == "monitor" {
        answer = if gate == "shadow" {
            get(c, "candidate").clone()
        } else {
            get(c, "answer").clone()
        };
        verdict = match get(c, "status").as_str() {
            Some("ok") | Some("good") => Some("pass"),
            Some("regression") | Some("bad") => Some("fail"),
            _ => None,
        };
        let q = get(c, "input");
        question = if truthy(q) { q.clone() } else { json!("") };
    } else {
        let runs = get(c, "runs").as_array()?;
        let last_run = runs.last()?.as_array().filter(|r| !r.is_empty())?;
        let turn = last_run.last()?;
        question = turn.get("input").cloned().unwrap_or(json!(""));
        let resp = get(turn, "response");
        answer = if truthy(resp) {
            resp.get("text").cloned().unwrap_or(json!(""))
        } else {
            json!("")
        };
        verdict = match get(c, "status").as_str() {
            Some("pass") => Some("pass"),
            Some("fail") => Some("fail"),
            _ => None,
        };
    }
    let verdict = verdict?;
    if !truthy(&answer) {
        return None;
    }
    let key = sha1_hex(&format!("{}\n{}", str_of(&question), str_of(&answer)))[..12].to_string();
    let failures: Vec<String> = get(c, "failures")
        .as_array()
        .map(|a| a.iter().map(str_of).collect())
        .unwrap_or_default();
    let joined = failures.join("; ");
    let reason = if !joined.is_empty() {
        json!(joined)
    } else if truthy(get(c, "judge")) {
        c["judge"].clone()
    } else {
        json!("")
    };
    Some(
        json!({"id": format!("{gate}-{key}"), "gate": gate, "case_id": get(c, "id"), "input": question,
                "answer": answer, "aiqa_verdict": verdict, "aiqa_reason": reason}),
    )
}

pub fn queue(cfg: &Config, store: &Store, limit: usize) -> Result<Vec<Value>> {
    let mut done: IndexMap<String, Value> = IndexMap::new();
    for r in read_labels(cfg)? {
        done.insert(str_of(get(&r, "id")), r);
    }
    let mut items: Vec<Value> = Vec::new();
    for gate in SOURCES {
        let r = store.report(gate);
        let cases = r
            .as_ref()
            .map(|r| get(r, "cases").as_array().cloned().unwrap_or_default())
            .unwrap_or_default();
        for c in &cases {
            if let Some(mut it) = item(gate, c) {
                let id = str_of(&it["id"]);
                if let Some(d) = done.get(&id) {
                    it["label"] = d.get("label").cloned().ok_or_else(|| Error::key("label"))?;
                    it["labelled_by"] = get(d, "user").clone();
                }
                items.push(it);
            }
        }
    }
    // unlabelled first, then real traffic before test cases (a stable sort, as Python's)
    items.sort_by_key(|i| {
        let labelled = i.get("label").is_some();
        let src = SOURCES
            .iter()
            .position(|s| Some(*s) == i["gate"].as_str())
            .unwrap_or(0);
        (labelled, src)
    });
    items.truncate(limit);
    Ok(items)
}

pub fn add_label(
    cfg: &Config,
    store: &Store,
    item_id: &str,
    label: &str,
    reason: &str,
    user: &str,
) -> Result<Value> {
    if label != "pass" && label != "fail" {
        return Err(Error::Value("label must be pass or fail".into()));
    }
    let Some(item) = queue(cfg, store, 10_000)?
        .into_iter()
        .find(|i| i["id"] == item_id)
    else {
        return Err(Error::Value(format!(
            "unknown answer {item_id}; reload the page"
        )));
    };
    let row = json!({"id": item_id, "gate": item["gate"], "case_id": item["case_id"], "label": label, "reason": reason,
                     "aiqa_verdict": item["aiqa_verdict"], "user": user, "at": now_iso()});
    let p = labels_path(cfg)?;
    if let Some(parent) = p.parent() {
        mkdirs(parent)?;
    }
    append_text(&p, &(py::dumps_u(&row) + "\n"))?;
    let lab = get(cfg.get("labeling"), "criteria");
    let criteria = if truthy(lab) {
        lab.clone()
    } else {
        json!(DEFAULT_CRITERIA)
    };
    let cal = cfg.dataset("calibration")?;
    if let Some(parent) = cal.parent() {
        mkdirs(parent)?;
    }
    let existing = if cal.exists() {
        read_text(&cal)?
    } else {
        String::new()
    };
    if !existing.contains(&format!("\"id\": \"{item_id}\"")) {
        let rec = json!({"id": item_id, "input": item["input"], "output": item["answer"],
                         "check": {"type": "rubric", "criteria": criteria}, "label": label,
                         "source": format!("dashboard:{}", str_of(&item["gate"]))});
        append_text(&cal, &(py::dumps_u(&rec) + "\n"))?;
    }
    Ok(row)
}

pub fn stats(cfg: &Config) -> Result<Value> {
    let rows = read_labels(cfg)?;
    let n = rows.len();
    let lab = |r: &Value| -> Result<(Value, Value)> {
        Ok((
            r.get("label").cloned().ok_or_else(|| Error::key("label"))?,
            r.get("aiqa_verdict")
                .cloned()
                .ok_or_else(|| Error::key("aiqa_verdict"))?,
        ))
    };
    let mut agree = 0;
    let mut human_fail = 0;
    let mut false_pass = 0;
    let mut by_gate: Map<String, Value> = Map::new();
    let mut disagreements: Vec<Value> = Vec::new();
    for r in &rows {
        let (l, v) = lab(r)?;
        let same = py::py_eq(&l, &v);
        agree += usize::from(same);
        if l == "fail" {
            human_fail += 1;
            false_pass += usize::from(v == "pass");
        }
        let g = by_gate
            .entry(str_of(r.get("gate").ok_or_else(|| Error::key("gate"))?))
            .or_insert_with(|| json!({"labelled": 0, "agree": 0}));
        g["labelled"] = json!(g["labelled"].as_i64().unwrap_or(0) + 1);
        g["agree"] = json!(g["agree"].as_i64().unwrap_or(0) + i64::from(same));
        if !same {
            disagreements.push(r.clone());
        }
    }
    let start = disagreements.len().saturating_sub(20);
    Ok(json!({"labelled": n,
              "agreement": if n > 0 { py::fround(agree as f64 / n as f64, 4) } else { Value::Null },
              "false_pass_rate": if human_fail > 0 { py::fround(false_pass as f64 / human_fail as f64, 4) } else { Value::Null },
              "disagreements": disagreements[start..].to_vec(),
              "by_gate": by_gate, "target": 50}))
}
