//! Load qa.yaml, expand ${ENV_VARS}, and resolve relative paths against the config file.

use crate::error::{Error, Result, mkdirs, read_text};
use crate::{py, yaml};
use regex::{Captures, Regex};
use serde_json::{Map, Value, json};
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

static ENV: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\$\{([A-Za-z_][A-Za-z0-9_]*)(?::-([^}]*))?\}").unwrap());

/// `_expand`: `${NAME}` and `${NAME:-default}` in every string; a missing variable reads as "".
pub fn expand(v: &Value) -> Value {
    match v {
        Value::String(s) => Value::String(
            ENV.replace_all(s, |c: &Captures| {
                let name = &c[1];
                match std::env::var(name) {
                    Ok(val) => val,
                    Err(_) => c.get(2).map(|m| m.as_str().to_string()).unwrap_or_default(),
                }
            })
            .into_owned(),
        ),
        Value::Object(m) => Value::Object(m.iter().map(|(k, v)| (k.clone(), expand(v))).collect()),
        Value::Array(a) => Value::Array(a.iter().map(expand).collect()),
        other => other.clone(),
    }
}

pub fn defaults() -> Value {
    json!({
        "project": "ai-app",
        "reports_dir": "reports",
        "reports": {"redact_pii": true},
        "datasets": {
            "golden": "datasets/golden.jsonl",
            "candidates": "datasets/candidates.jsonl",
            "calibration": "datasets/judge_calibration.jsonl",
        },
        "judge": {
            "provider": "openai_compatible",
            "votes": 3,
            "temperature": 0.0,
            "json_mode": true,
            "timeout_s": 90,
            "uncertain_policy": "fail",
            "require_calibration": false,
            "min_agreement": 0.9,
            "max_false_pass_rate": 0.05,
            "early_stop": true,
            "cache": true,
            "escalate_to": null,
        },
        "notify": {"webhook_url": null, "on": "fail"},
        "roi": {"manual_minutes_per_case": 5, "hourly_cost": 50, "currency": "USD"},
        "defaults": {"assertions": [{"type": "no_error"}]},
        "eval": {
            "repeats": 1,
            "repeat_policy": "all",
            "min_pass_rate": 1.0,
            "concurrency": 4,
            "fail_on_skipped": true,
        },
        "redteam": {
            "categories": "all",
            "mutations": true,
            "canaries": [],
            "forbidden_tools": [],
            "max_failures": 0,
            "llm_attacks": 0,
            "purpose": "",
            "concurrency": 4,
        },
        "shadow": {
            "sample_rate": 1.0,
            "max_regression_rate": 0.02,
            "concurrency": 4,
            "seed": "aiqa",
        },
    })
}

/// `_merge`: nested dicts merge, everything else in `over` replaces.
pub fn merge(base: &Value, over: &Value) -> Value {
    let mut out = base.as_object().cloned().unwrap_or_default();
    if let Some(o) = over.as_object() {
        for (k, v) in o {
            let merged = match (v, out.get(k)) {
                (Value::Object(_), Some(b @ Value::Object(_))) => merge(b, v),
                _ => v.clone(),
            };
            out.insert(k.clone(), merged);
        }
    }
    Value::Object(out)
}

/// A path as Python's `PurePath` spells it: `.` parts, doubled and trailing slashes removed.
pub fn pypath(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        out
    }
}

/// `str(path)`.
pub fn ps(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

#[derive(Clone, Debug)]
pub struct Config {
    pub data: Value,
    pub root: PathBuf,
}

impl Config {
    pub fn new(data: Value, root: PathBuf) -> Config {
        Config { data, root }
    }

    /// `cfg[key]` (KeyError when missing).
    pub fn at(&self, key: &str) -> Result<&Value> {
        self.data.get(key).ok_or_else(|| Error::key(key))
    }

    /// `cfg.get(key)`: None when missing.
    pub fn get(&self, key: &str) -> &Value {
        py::get(&self.data, key)
    }

    /// `cfg[section]` as a mapping (the merged defaults guarantee most sections exist).
    pub fn section(&self, key: &str) -> &Value {
        self.get(key)
    }

    /// `cfg.path(p)`: absolute paths as they are, others under the config's folder.
    pub fn path(&self, p: &str) -> Option<PathBuf> {
        if p.is_empty() {
            return None;
        }
        let pp = pypath(Path::new(p));
        Some(if pp.is_absolute() {
            pp
        } else {
            pypath(&self.root.join(pp))
        })
    }

    /// `cfg.path(v)` for a config value that should be a path string.
    pub fn path_v(&self, v: &Value) -> Option<PathBuf> {
        match v {
            Value::String(s) => self.path(s),
            _ => None,
        }
    }

    /// `cfg.path(cfg["datasets"][name])`.
    pub fn dataset(&self, name: &str) -> Result<PathBuf> {
        let ds = self.at("datasets")?;
        let v = ds.get(name).ok_or_else(|| Error::key(name))?;
        self.path_v(v).ok_or_else(|| {
            Error::Type("expected str, bytes or os.PathLike object, not NoneType".into())
        })
    }

    /// The `reports_dir` property: created on first use.
    pub fn reports_dir(&self) -> PathBuf {
        let d = self
            .path_v(self.get("reports_dir"))
            .unwrap_or_else(|| self.root.clone());
        let _ = mkdirs(&d);
        d
    }

    pub fn project(&self) -> String {
        py::str_of(self.get("project"))
    }
}

/// `load_config(path)`.
pub fn load_config(path: &str) -> Result<Config> {
    let p = pypath(Path::new(path));
    if !p.exists() {
        return Err(Error::Config(format!(
            "Config file not found: {}. Run `aiqa init` to create one.",
            ps(&p)
        )));
    }
    let text = read_text(&p)?;
    let raw = yaml::safe_load(&text).map_err(|e| Error::Other("ScannerError".into(), e))?;
    let raw = if py::truthy(&raw) {
        raw
    } else {
        Value::Object(Map::new())
    };
    if !raw.is_object() {
        return Err(Error::Config(
            "qa.yaml must be a mapping at the top level".into(),
        ));
    }
    let data = merge(&defaults(), &expand(&raw));
    if data.get("target").is_none() {
        return Err(Error::Config(
            "qa.yaml needs a `target:` section describing the AI app under test".into(),
        ));
    }
    let resolved = std::fs::canonicalize(&p).unwrap_or(p.clone());
    let root = resolved.parent().map(Path::to_path_buf).unwrap_or_default();
    Ok(Config::new(data, root))
}
