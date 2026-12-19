//! Append-only audit log of human decisions: approvals, rejections, labels, release sign-offs.

use crate::config::Config;
use crate::error::{Result, read_text};
use crate::py;
use crate::report::now_iso;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Mutex;

static LOCK: Mutex<()> = Mutex::new(());

pub fn path(cfg: &Config) -> PathBuf {
    cfg.reports_dir().join("audit_log.jsonl")
}

pub fn record(
    cfg: &Config,
    user: Option<&str>,
    action: &str,
    detail: Value,
    role: Option<&str>,
) -> Result<Value> {
    let row = json!({"at": now_iso(), "user": user.filter(|u| !u.is_empty()).unwrap_or("unknown"), "role": role,
                     "action": action, "detail": if py::truthy(&detail) { detail } else { json!({}) }});
    let _g = LOCK.lock().unwrap_or_else(|p| p.into_inner());
    crate::error::append_text(&path(cfg), &(py::dumps_u(&row) + "\n"))?;
    Ok(row)
}

pub fn read(cfg: &Config, limit: Option<usize>) -> Result<Vec<Value>> {
    let p = path(cfg);
    if !p.exists() {
        return Ok(vec![]);
    }
    let rows: Vec<Value> = py::splitlines(&read_text(&p)?)
        .into_iter()
        .filter_map(|l| py::loads(l).ok())
        .collect();
    Ok(match limit {
        Some(n) if n > 0 => rows[rows.len().saturating_sub(n)..].to_vec(),
        _ => rows,
    })
}

pub fn latest_signoff(cfg: &Config) -> Result<Option<Value>> {
    Ok(read(cfg, None)?
        .into_iter()
        .rfind(|r| r.get("action").and_then(Value::as_str) == Some("signoff")))
}
