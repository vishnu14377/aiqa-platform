//! Run one case (single or multi-turn) against a target and apply its assertions.

use crate::checks::{CheckResult, Ctx, run_checks};
use crate::dataset::Case;
use crate::error::{Error, Result};
use crate::judge::Judge;
use crate::py;
use crate::targets::Target;
use serde_json::{Value, json};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

pub struct Turn {
    pub input: Value,
    pub response: Value,
    pub checks: Vec<CheckResult>,
}

#[derive(Default)]
pub struct RunResult {
    pub turns: Vec<Turn>,
}

impl RunResult {
    pub fn checks(&self) -> impl Iterator<Item = &CheckResult> {
        self.turns.iter().flat_map(|t| t.checks.iter())
    }

    pub fn status(&self) -> &'static str {
        if self.checks().any(|c| c.passed == Some(false)) {
            "fail"
        } else if self.checks().any(|c| c.passed.is_none()) {
            "skipped"
        } else {
            "pass"
        }
    }
}

pub struct CaseResult {
    pub case: Case,
    pub runs: Vec<RunResult>,
    pub status: String,
    pub flaky: bool,
}

impl CaseResult {
    pub fn uncertain(&self) -> bool {
        self.runs.iter().any(|r| r.checks().any(|c| c.uncertain))
    }

    pub fn failures(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for r in &self.runs {
            for c in r.checks() {
                if c.passed == Some(false) {
                    let s = format!("{}: {}", c.kind, c.reason);
                    if !out.contains(&s) {
                        out.push(s);
                    }
                }
            }
        }
        out
    }

    pub fn to_dict(&self) -> Value {
        let runs: Vec<Value> = self
            .runs
            .iter()
            .map(|r| {
                Value::Array(
                    r.turns
                        .iter()
                        .map(|t| {
                            json!({"input": t.input, "response": t.response,
                                   "checks": t.checks.iter().map(CheckResult::to_dict).collect::<Vec<_>>()})
                        })
                        .collect(),
                )
            })
            .collect();
        json!({
            "id": self.case.id, "status": self.status, "flaky": self.flaky, "uncertain": self.uncertain(),
            "tags": self.case.tags, "critical": self.case.critical, "failures": self.failures(),
            "runs": runs,
        })
    }
}

fn item<'a>(v: &'a Value, key: &str) -> Result<&'a Value> {
    v.get(key).ok_or_else(|| Error::key(key))
}

pub fn run_once(
    case: &Case,
    target: &Target,
    judge: &Judge,
    default_assertions: &[Value],
) -> Result<RunResult> {
    let mut result = RunResult::default();
    let turns = case.turns_list();
    if !turns.is_empty() {
        let mut history: Vec<Value> = case.messages.as_array().cloned().unwrap_or_default();
        for (i, turn) in turns.iter().enumerate() {
            let user = item(turn, "user")?.clone();
            history.push(json!({"role": "user", "content": user}));
            let resp = target.call(&history);
            let is_last = i == turns.len() - 1;
            let mut specs: Vec<Value> = default_assertions.to_vec();
            specs.extend(
                py::get(turn, "assertions")
                    .as_array()
                    .cloned()
                    .unwrap_or_default(),
            );
            if is_last {
                specs.extend(case.assertions());
            }
            let te = py::get(turn, "expected");
            let expected = if py::truthy(te) {
                te.clone()
            } else if is_last {
                case.expected.clone()
            } else {
                Value::Null
            };
            let snapshot = history.clone();
            let ctx = Ctx {
                resp: &resp,
                conversation: &snapshot,
                expected,
                context: case.context_text(),
                judge,
            };
            let checks = run_checks(&specs, &ctx)?;
            result.turns.push(Turn {
                input: user,
                response: resp.to_dict(),
                checks,
            });
            if resp.error.is_some() {
                break;
            }
            history.push(json!({"role": "assistant", "content": resp.text}));
        }
        return Ok(result);
    }
    let messages = case.initial_messages();
    let resp = target.call(&messages);
    let ctx = Ctx {
        resp: &resp,
        conversation: &messages,
        expected: case.expected.clone(),
        context: case.context_text(),
        judge,
    };
    let mut specs: Vec<Value> = default_assertions.to_vec();
    specs.extend(case.assertions());
    let checks = run_checks(&specs, &ctx)?;
    let input = match messages.last() {
        Some(m) => item(m, "content")?.clone(),
        None => {
            return Err(Error::Other(
                "IndexError".into(),
                "list index out of range".into(),
            ));
        }
    };
    result.turns.push(Turn {
        input,
        response: resp.to_dict(),
        checks,
    });
    Ok(result)
}

pub fn run_case(
    case: &Case,
    target: &Target,
    judge: &Judge,
    default_assertions: &[Value],
    repeats: i64,
    policy: &str,
) -> Result<CaseResult> {
    let mut runs = Vec::new();
    for _ in 0..repeats.max(1) {
        runs.push(run_once(case, target, judge, default_assertions)?);
    }
    let statuses: Vec<&str> = runs.iter().map(RunResult::status).collect();
    let distinct = {
        let mut d: Vec<&str> = Vec::new();
        for s in &statuses {
            if !d.contains(s) {
                d.push(s);
            }
        }
        d
    };
    let flaky = distinct.len() > 1;
    let n_pass = statuses.iter().filter(|s| **s == "pass").count();
    let status = if distinct.contains(&"fail") {
        if policy == "majority" && n_pass as f64 > runs.len() as f64 / 2.0 {
            "pass"
        } else {
            "fail"
        }
    } else if distinct.contains(&"skipped") {
        "skipped"
    } else {
        "pass"
    };
    Ok(CaseResult {
        case: case.clone(),
        runs,
        status: status.into(),
        flaky,
    })
}

/// `ThreadPoolExecutor(max_workers).map(f, items)`: results in input order; the first error (in
/// input order) is raised after every item has run.
pub fn pmap<T: Sync, R: Send>(
    workers: i64,
    items: &[T],
    f: impl Fn(&T) -> Result<R> + Sync,
) -> Result<Vec<R>> {
    if workers <= 0 {
        return Err(Error::Value("max_workers must be greater than 0".into()));
    }
    let next = AtomicUsize::new(0);
    let slots: Vec<Mutex<Option<Result<R>>>> = items.iter().map(|_| Mutex::new(None)).collect();
    let n = (workers as usize).min(items.len()).max(1);
    std::thread::scope(|s| {
        for _ in 0..n {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    if i >= items.len() {
                        break;
                    }
                    let r = f(&items[i]);
                    *slots[i].lock().unwrap_or_else(|p| p.into_inner()) = Some(r);
                }
            });
        }
    });
    let mut out = Vec::with_capacity(items.len());
    for slot in slots {
        match slot.into_inner().unwrap_or_else(|p| p.into_inner()) {
            Some(r) => out.push(r?),
            None => {
                return Err(Error::Other(
                    "RuntimeError".into(),
                    "worker did not run".into(),
                ));
            }
        }
    }
    Ok(out)
}
