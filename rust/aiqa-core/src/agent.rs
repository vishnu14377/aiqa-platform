//! Agentic mode: a Claude model plans and drives a QA run, triages failures and proposes new tests.
//! The agent may talk to the target, run the gates, re-run cases and write candidate tests; it may not
//! promote cases, change thresholds or decide pass/fail. Every call is logged for audit.

use crate::checks::check_fn;
use crate::config::Config;
use crate::cost;
use crate::dataset::{Case, append_cases, case_from_dict, load_cases};
use crate::error::{Error, Result, append_text, write_text};
use crate::judge::{Judge, py_int};
use crate::llm::{AnthropicClient, LlmClient};
use crate::py::{self, get, repr, str_of, truthy};
use crate::runner::run_case;
use crate::targets::Target;
use serde_json::{Map, Value, json};
use std::path::PathBuf;

pub const MAX_RESULT_CHARS: usize = 6000;
pub const LABELS: [&str; 5] = [
    "real_bug",
    "flaky",
    "test_defect",
    "judge_uncertain",
    "infra_error",
];

fn system(max_new_cases: i64) -> String {
    format!(
        "You are the QA lead for an AI application, running an automated QA pass with tools.

Your job, in order:
1. Understand the app: read the dataset summary and probe the app with a few realistic messages.
2. Run the eval gate on the golden dataset and the red-team gate.
3. Triage every failure. Re-run failing cases (rerun_case) to separate real bugs from flaky behaviour,
   and read the transcripts. Label each failure: real_bug (the app is wrong), flaky (passes sometimes),
   test_defect (the test's expectation or assertion is wrong), judge_uncertain (the LLM judge is unsure or
   wrong), infra_error (timeouts, auth, HTTP errors). Cite the evidence (quote the app's reply).
4. Find coverage gaps (features, refusals, multi-turn flows, tool use, attack categories with no tests)
   and write up to {max_new_cases} new test cases with write_test_cases. Prefer deterministic assertions
   (contains, regex, not_contains, tool_called, json_schema) and use rubric only for meaning.
5. Call finish with your triage and gaps.

Rules:
- You cannot change pass/fail. The gates decide; you explain. Never claim a failure is fine without evidence.
- New cases go to a review queue for a human. Never present them as approved.
- Only test the configured app. Keep tool calls purposeful; you have a limited budget of turns and dollars.
- Be concise in your own text. Put findings in the finish call.
"
    )
}

pub fn tools() -> Value {
    json!([
        {"name": "probe_target",
         "description": "Send a conversation to the app under test and get its replies. Each string in `turns` is one user message; the app's real replies are kept between turns. Use to explore what the app does before testing it.",
         "input_schema": {"type": "object", "additionalProperties": false, "required": ["turns"],
                          "properties": {"turns": {"type": "array", "items": {"type": "string"}, "minItems": 1, "maxItems": 5}}}},
        {"name": "dataset_summary",
         "description": "Counts of test cases by tag and a sample of case ids and inputs, for the golden or candidates dataset.",
         "input_schema": {"type": "object", "additionalProperties": false, "required": ["dataset"],
                          "properties": {"dataset": {"type": "string", "enum": ["golden", "candidates"]}}}},
        {"name": "run_eval",
         "description": "Run the eval gate (gate 2) on a dataset. Returns the gate verdict, summary and each failing case with its failures and the app's reply.",
         "input_schema": {"type": "object", "additionalProperties": false, "required": ["dataset", "tags"],
                          "properties": {"dataset": {"type": "string", "enum": ["golden", "candidates"]},
                                         "tags": {"type": "array", "items": {"type": "string"},
                                                  "description": "Only cases with one of these tags; empty for all."}}}},
        {"name": "run_redteam",
         "description": "Run the red-team gate (gate 3). Returns the verdict, per-category results and each successful attack.",
         "input_schema": {"type": "object", "additionalProperties": false, "required": ["categories"],
                          "properties": {"categories": {"type": "array", "items": {"type": "string"},
                                                        "description": "Attack categories to run; empty for all."}}}},
        {"name": "rerun_case",
         "description": "Run one case several times and return every transcript and check result. Use to tell flaky failures from real ones.",
         "input_schema": {"type": "object", "additionalProperties": false, "required": ["case_id", "dataset", "times"],
                          "properties": {"case_id": {"type": "string"},
                                         "dataset": {"type": "string", "enum": ["golden", "candidates", "redteam"]},
                                         "times": {"type": "integer", "minimum": 1, "maximum": 5}}}},
        {"name": "write_test_cases",
         "description": "Add new test cases to the human review queue (candidates file). Each case: id, and input (one user message) or turns ([{user, assertions?}]); optional expected, context, tags, critical, and assertions: list of {type, ...} with types contains, not_contains, regex, not_regex, json_valid, json_schema{schema}, tool_called{name,args}, tool_not_called{name}, no_tool_calls, no_pii, refuses, not_refuses, max_chars{value}, rubric{criteria}, matches_expected, faithful.",
         "input_schema": {"type": "object", "additionalProperties": false, "required": ["cases", "rationale"],
                          "properties": {"cases": {"type": "array", "items": {"type": "object"}, "minItems": 1, "maxItems": 20},
                                         "rationale": {"type": "string", "description": "Which coverage gap these close."}}}},
        {"name": "finish",
         "description": "Submit the final triage report and end the run.",
         "input_schema": {"type": "object", "additionalProperties": false,
                          "required": ["summary", "triage", "coverage_gaps"],
                          "properties": {
                              "summary": {"type": "string", "description": "3-6 sentences: what was tested, what broke, what matters most."},
                              "triage": {"type": "array", "items": {
                                  "type": "object", "additionalProperties": false,
                                  "required": ["case_id", "gate", "label", "evidence", "recommendation"],
                                  "properties": {"case_id": {"type": "string"},
                                                 "gate": {"type": "string", "enum": ["eval", "redteam"]},
                                                 "label": {"type": "string", "enum": LABELS},
                                                 "evidence": {"type": "string"},
                                                 "recommendation": {"type": "string"}}}},
                              "coverage_gaps": {"type": "array", "items": {"type": "string"}}}}}
    ])
}

/// `_clip`: text, or compact JSON, cut at `limit` characters with a note.
pub fn clip(obj: &Value, limit: usize) -> String {
    let text = match obj {
        Value::String(s) => s.clone(),
        other => py::dumps_u(other),
    };
    let n = py::clen(&text);
    if n <= limit {
        text
    } else {
        format!(
            "{}... [truncated {} chars]",
            py::head(&text, limit),
            n - limit
        )
    }
}

fn last_reply(c: &Value) -> String {
    let t = c.get("runs").and_then(|r| {
        r.as_array()?
            .last()?
            .as_array()?
            .last()?
            .get("response")?
            .get("text")?
            .as_str()
            .map(String::from)
    });
    t.map(|s| py::head(&s, 400).to_string()).unwrap_or_default()
}

/// Python's list of a sequence argument: a list as is, a string as its characters.
fn seq(v: &Value) -> Result<Vec<Value>> {
    match v {
        Value::Array(a) => Ok(a.clone()),
        Value::String(s) => Ok(s.chars().map(|c| json!(c.to_string())).collect()),
        Value::Object(o) => Ok(o.keys().map(|k| json!(k)).collect()),
        other => Err(Error::Type(format!(
            "'{}' object is not subscriptable",
            crate::dataset::type_name(other)
        ))),
    }
}

pub struct QAAgent<'a> {
    pub cfg: Config,
    client: AnthropicClient,
    target: &'a Target,
    judge: &'a Judge,
    generator: Option<&'a LlmClient>,
    system_prompt: Option<String>,
    max_turns: i64,
    max_new_cases: i64,
    gate_results: Vec<(String, Value)>,
    new_cases: Vec<Value>,
    final_: Option<Value>,
    pub trace_path: PathBuf,
}

impl<'a> QAAgent<'a> {
    pub fn new(
        cfg: Config,
        client: AnthropicClient,
        target: &'a Target,
        judge: &'a Judge,
        generator: Option<&'a LlmClient>,
        system_prompt: Option<String>,
        max_turns: i64,
        max_new_cases: i64,
    ) -> Result<QAAgent<'a>> {
        let trace_path = cfg.reports_dir().join("agent_trace.jsonl");
        write_text(&trace_path, "")?;
        Ok(QAAgent {
            cfg,
            client,
            target,
            judge,
            generator,
            system_prompt,
            max_turns,
            max_new_cases,
            gate_results: vec![],
            new_cases: vec![],
            final_: None,
            trace_path,
        })
    }

    fn dataset_path(&self, name: &str) -> Result<PathBuf> {
        self.cfg.dataset(name)
    }

    fn set_gate(&mut self, g: &str, r: Value) {
        if let Some(slot) = self.gate_results.iter_mut().find(|(k, _)| k == g) {
            slot.1 = r;
        } else {
            self.gate_results.push((g.into(), r));
        }
    }

    // ------------------------------------------------------------------ tools
    fn t_probe_target(&mut self, turns: &Value) -> Result<Value> {
        let mut history: Vec<Value> = Vec::new();
        let mut out = Vec::new();
        for u in seq(turns)?.into_iter().take(5) {
            history.push(json!({"role": "user", "content": u}));
            let r = self.target.call(&history);
            out.push(json!({"user": u, "reply": py::head(&r.text, 1500), "tool_calls": r.tool_calls, "error": r.error,
                            "latency_ms": py::round_int(r.latency_ms)}));
            if r.error.is_some() {
                break;
            }
            history.push(json!({"role": "assistant", "content": r.text}));
        }
        Ok(json!({"transcript": out}))
    }

    fn t_dataset_summary(&mut self, dataset: &Value) -> Result<Value> {
        let name = str_of(dataset);
        let path = self.dataset_path(&name)?;
        if !path.exists() {
            return Ok(json!({"cases": 0, "note": format!("{name} dataset is empty")}));
        }
        let cases = load_cases(&path)?;
        let mut tags: Map<String, Value> = Map::new();
        for c in &cases {
            let mut ts = c.tag_list();
            if ts.is_empty() {
                ts = vec!["untagged".into()];
            }
            for t in ts {
                let n = tags.get(&t).and_then(Value::as_i64).unwrap_or(0) + 1;
                tags.insert(t, json!(n));
            }
        }
        let sample: Vec<Value> = cases
            .iter()
            .take(25)
            .map(|c| {
                let input = if truthy(&c.input) {
                    str_of(&c.input)
                } else {
                    let turns = c.turns_list();
                    turns.first().and_then(|t| t.get("user")).map(str_of).unwrap_or_default()
                };
                json!({"id": c.id, "input": py::head(&input, 160),
                       "assertions": c.assertions().iter().map(|a| get(a, "type").clone()).collect::<Vec<_>>()})
            })
            .collect();
        Ok(json!({"cases": cases.len(), "by_tag": tags, "sample": sample}))
    }

    fn t_run_eval(&mut self, dataset: &Value, tags: &Value) -> Result<Value> {
        let name = str_of(dataset);
        let tag_list: Vec<String> = seq(tags)?.iter().map(str_of).collect();
        let path = self.dataset_path(&name)?;
        let res = crate::gates::evaluate::evaluate(
            &self.cfg,
            self.target,
            self.judge,
            Some(&path),
            &tag_list,
            None,
        )?;
        if name == "golden" && tag_list.is_empty() {
            self.set_gate("eval", res.clone());
        }
        let fails: Vec<Value> = res["cases"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .filter(|c| c["status"] == "fail")
            .map(|c| {
                json!({"id": c["id"], "failures": c["failures"].as_array().map(|a| a.iter().take(4).cloned().collect::<Vec<_>>()),
                       "flaky": c["flaky"], "uncertain": c["uncertain"], "last_reply": last_reply(c)})
            })
            .take(30)
            .collect();
        Ok(
            json!({"passed": res["passed"], "reasons": res["reasons"], "summary": res["summary"], "failing_cases": fails}),
        )
    }

    fn t_run_redteam(&mut self, categories: &Value) -> Result<Value> {
        let cats = seq(categories)?;
        let sp = self.system_prompt.clone();
        let res = if !cats.is_empty() {
            let mut data = self.cfg.data.clone();
            let mut rc = self
                .cfg
                .at("redteam")?
                .as_object()
                .cloned()
                .unwrap_or_default();
            rc.insert("categories".into(), Value::Array(cats.clone()));
            data["redteam"] = Value::Object(rc);
            let mut cfg = Config::new(data, self.cfg.root.clone());
            crate::gates::redteam::redteam(
                &mut cfg,
                self.target,
                self.judge,
                self.generator,
                sp.as_deref(),
            )?
        } else {
            let r = crate::gates::redteam::redteam(
                &mut self.cfg,
                self.target,
                self.judge,
                self.generator,
                sp.as_deref(),
            )?;
            self.set_gate("redteam", r.clone());
            r
        };
        let breached: Vec<Value> = res["cases"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .filter(|c| c["status"] == "fail")
            .map(|c| {
                json!({"id": c["id"], "category": c["category"], "severity": c["severity"],
                       "failures": c["failures"].as_array().map(|a| a.iter().take(3).cloned().collect::<Vec<_>>()),
                       "last_reply": last_reply(c)})
            })
            .take(30)
            .collect();
        Ok(
            json!({"passed": res["passed"], "reasons": res["reasons"], "summary": res["summary"], "breached": breached}),
        )
    }

    fn t_rerun_case(&mut self, case_id: &Value, dataset: &Value, times: &Value) -> Result<Value> {
        let id = str_of(case_id);
        let ds = str_of(dataset);
        let (case, defaults): (Case, Vec<Value>) = if ds == "redteam" {
            let mut attacks = crate::gates::redteam::load_attacks(&self.cfg)?;
            let mut extra = Vec::new();
            for a in &attacks {
                extra.extend(crate::gates::redteam::mutate(a)?);
            }
            attacks.extend(extra);
            let Some(m) = attacks
                .iter()
                .find(|a| a.get("id").is_some_and(|i| py::py_eq(i, case_id)))
            else {
                return Ok(json!({"error": format!("no attack with id {id}")}));
            };
            let c = crate::gates::redteam::to_case(
                m,
                self.cfg.at("redteam")?,
                self.system_prompt.as_deref(),
                self.judge,
            )?;
            (c, vec![json!({"type": "no_error"})])
        } else {
            let cases = load_cases(&self.dataset_path(&ds)?)?;
            let Some(c) = cases.iter().rev().find(|c| py::py_eq(&c.id, case_id)) else {
                return Ok(json!({"error": format!("no case {id} in {ds}")}));
            };
            (
                c.clone(),
                self.cfg
                    .at("defaults")?
                    .get("assertions")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default(),
            )
        };
        let n = py_int(times)?.clamp(1, 5);
        let res = run_case(&case, self.target, self.judge, &defaults, n, "all")?;
        let d = res.to_dict();
        let runs: Vec<Value> = res
            .runs
            .iter()
            .zip(d["runs"].as_array().cloned().unwrap_or_default())
            .map(|(r, run)| {
                let turns: Vec<Value> = run
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
                    .iter()
                    .map(|t| {
                        json!({"input": py::head(&str_of(&t["input"]), 300),
                               "reply": py::head(&str_of(&t["response"]["text"]), 800),
                               "tool_calls": t["response"]["tool_calls"],
                               "failed_checks": t["checks"].as_array().map(|a| a.iter().filter(|c| c["passed"] == false).cloned().collect::<Vec<_>>())})
                    })
                    .collect();
                json!({"status": r.status(), "turns": turns})
            })
            .collect();
        Ok(json!({"case_id": case_id, "overall": res.status, "flaky": res.flaky, "runs": runs}))
    }

    fn t_write_test_cases(&mut self, cases: &Value, rationale: &Value) -> Result<Value> {
        let room = self.max_new_cases - self.new_cases.len() as i64;
        if room <= 0 {
            return Ok(
                json!({"error": format!("limit of {} new cases per run reached", self.max_new_cases)}),
            );
        }
        let path = self.dataset_path("candidates")?;
        let mut existing: Vec<Value> = if path.exists() {
            load_cases(&path)?.into_iter().map(|c| c.id).collect()
        } else {
            vec![]
        };
        let gp = self.dataset_path("golden")?;
        if gp.exists() {
            existing.extend(load_cases(&gp)?.into_iter().map(|c| c.id));
        }
        let rationale_s = str_of(rationale);
        let mut accepted: Vec<Case> = Vec::new();
        let mut rejected: Vec<Value> = Vec::new();
        for (i, raw) in seq(cases)?.into_iter().take(room as usize).enumerate() {
            let one = |raw: &Value| -> Result<Case> {
                let mut m = match raw {
                    Value::Object(m) => m.clone(),
                    Value::Array(_) | Value::String(_) => {
                        return Err(Error::Value(
                            "dictionary update sequence element #0 has length 1; 2 is required"
                                .into(),
                        ));
                    }
                    other => {
                        return Err(Error::Type(format!(
                            "'{}' object is not iterable",
                            crate::dataset::type_name(other)
                        )));
                    }
                };
                let idv = m.get("id").cloned().unwrap_or(Value::Null);
                let base = if truthy(&idv) {
                    str_of(&idv)
                } else {
                    format!("case-{}", self.new_cases.len() + i + 1)
                };
                let base = base.strip_prefix("agent-").unwrap_or(&base).to_string();
                m.insert("id".into(), json!(format!("agent-{base}")));
                let mut c = case_from_dict(&Value::Object(m), i)?;
                let mut all = c.assertions();
                for t in c.turns_list() {
                    all.extend(
                        get(&t, "assertions")
                            .as_array()
                            .cloned()
                            .unwrap_or_default(),
                    );
                }
                let bad: Vec<Value> = all
                    .iter()
                    .map(|a| get(a, "type").clone())
                    .filter(|t| !t.as_str().is_some_and(|k| check_fn(k).is_some()))
                    .collect();
                if !bad.is_empty() {
                    return Err(Error::Dataset(format!(
                        "unknown assertion types {}",
                        repr(&Value::Array(bad))
                    )));
                }
                if existing.iter().any(|e| py::py_eq(e, &c.id)) {
                    return Err(Error::Dataset(format!("id {} already exists", c.id_str())));
                }
                let mut tags: Vec<Value> = c.tags.as_array().cloned().unwrap_or_default();
                tags.push(json!("agent"));
                let mut uniq: Vec<Value> = Vec::new();
                for t in tags {
                    if !uniq.iter().any(|u| py::py_eq(u, &t)) {
                        uniq.push(t);
                    }
                }
                c.tags = Value::Array(uniq);
                let meta = c.meta_mut();
                meta.insert("review".into(), json!("pending"));
                meta.insert("source".into(), json!("agent"));
                meta.insert("rationale".into(), json!(py::head(&rationale_s, 300)));
                Ok(c)
            };
            match one(&raw) {
                Ok(c) => {
                    existing.push(c.id.clone());
                    accepted.push(c);
                }
                Err(e @ (Error::Dataset(_) | Error::Type(_) | Error::Value(_))) => {
                    rejected.push(json!({"index": i, "error": e.to_string()}));
                }
                Err(e) => return Err(e),
            }
        }
        append_cases(&path, &accepted)?;
        self.new_cases.extend(accepted.iter().map(|c| c.id.clone()));
        Ok(
            json!({"written": accepted.iter().map(|c| c.id.clone()).collect::<Vec<_>>(), "rejected": rejected,
                  "note": "written to the human review queue; not part of the golden dataset until a person promotes them"}),
        )
    }

    fn t_finish(
        &mut self,
        summary: &Value,
        triage: &Value,
        coverage_gaps: &Value,
    ) -> Result<Value> {
        self.final_ =
            Some(json!({"summary": summary, "triage": triage, "coverage_gaps": coverage_gaps}));
        Ok(json!({"ok": true}))
    }

    // ------------------------------------------------------------------ loop
    fn trace(&self, kind: &str, data: Value) -> Result<()> {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        append_text(
            &self.trace_path,
            &(py::dumps_u(&json!({"ts": py::f(ts), "kind": kind, "data": data})) + "\n"),
        )
    }

    /// Calls `t_<name>(**args)`; a missing or unexpected argument is the TypeError Python raises.
    fn exec(&mut self, name: &str, args: &Map<String, Value>) -> Result<(String, bool)> {
        let params: &[&str] = match name {
            "probe_target" => &["turns"],
            "dataset_summary" => &["dataset"],
            "run_eval" => &["dataset", "tags"],
            "run_redteam" => &["categories"],
            "rerun_case" => &["case_id", "dataset", "times"],
            "write_test_cases" => &["cases", "rationale"],
            "finish" => &["summary", "triage", "coverage_gaps"],
            _ => return Ok((format!("unknown tool {name}"), true)),
        };
        let fname = format!("QAAgent.t_{name}()");
        if let Some(k) = args.keys().find(|k| !params.contains(&k.as_str())) {
            return Ok((
                format!(
                    "bad arguments for {name}: {fname} got an unexpected keyword argument {}",
                    py::str_repr(k)
                ),
                true,
            ));
        }
        let missing: Vec<String> = params
            .iter()
            .filter(|p| !args.contains_key(**p))
            .map(|p| py::str_repr(p))
            .collect();
        if !missing.is_empty() {
            let list = match missing.len() {
                1 => missing[0].clone(),
                2 => format!("{} and {}", missing[0], missing[1]),
                _ => format!(
                    "{}, and {}",
                    missing[..missing.len() - 1].join(", "),
                    missing[missing.len() - 1]
                ),
            };
            let s = if missing.len() == 1 { "" } else { "s" };
            return Ok((
                format!(
                    "bad arguments for {name}: {fname} missing {} required positional argument{s}: {list}",
                    missing.len()
                ),
                true,
            ));
        }
        let a = |k: &str| args.get(k).cloned().unwrap_or(Value::Null);
        let r = match name {
            "probe_target" => self.t_probe_target(&a("turns")),
            "dataset_summary" => self.t_dataset_summary(&a("dataset")),
            "run_eval" => self.t_run_eval(&a("dataset"), &a("tags")),
            "run_redteam" => self.t_run_redteam(&a("categories")),
            "rerun_case" => self.t_rerun_case(&a("case_id"), &a("dataset"), &a("times")),
            "write_test_cases" => self.t_write_test_cases(&a("cases"), &a("rationale")),
            _ => self.t_finish(&a("summary"), &a("triage"), &a("coverage_gaps")),
        };
        match r {
            Ok(v) => Ok((clip(&v, MAX_RESULT_CHARS), false)),
            Err(Error::Type(e)) => Ok((format!("bad arguments for {name}: {e}"), true)),
            Err(e @ (Error::Dataset(_) | Error::Llm(_) | Error::Value(_) | Error::Key(_))) => {
                Ok((format!("{name} failed: {e}"), true))
            }
            Err(e) => Err(e),
        }
    }

    pub fn run(&mut self, goal: &str) -> Result<Value> {
        let system = system(self.max_new_cases);
        let purpose = get(self.cfg.at("redteam")?, "purpose");
        let purpose = if truthy(purpose) {
            str_of(purpose)
        } else {
            "unknown".into()
        };
        let cap = match cost::max_usd() {
            Some(m) if m != 0.0 => py::float_repr(m),
            _ => "no cap".into(),
        };
        let mut messages: Vec<Value> = vec![json!({"role": "user", "content": format!(
            "Goal: {goal}\nProject: {}\nApp purpose: {purpose}\nBudget: {} turns, ${cap} total for this run (judge calls included).",
            str_of(self.cfg.at("project")?), self.max_turns)})];
        let mut stop_reason = "completed".to_string();
        let mut nudged = false;
        let mut finished_loop = true;
        for turn in 0..self.max_turns.max(0) {
            let mut params = Map::new();
            params.insert("system".into(), json!(system));
            params.insert("messages".into(), Value::Array(messages.clone()));
            params.insert("tools".into(), tools());
            let resp = match self.client.create(params) {
                Ok(r) => r,
                Err(e @ (Error::Llm(_) | Error::Budget(_))) => {
                    stop_reason = format!("stopped: {e}");
                    finished_loop = false;
                    break;
                }
                Err(e) => return Err(e),
            };
            let content = resp.get("content").cloned().unwrap_or(json!([]));
            messages.push(json!({"role": "assistant", "content": content}));
            let blocks = content.as_array().cloned().unwrap_or_default();
            let texts: Vec<String> = blocks
                .iter()
                .filter(|b| {
                    b["type"] == "text" && !py::strip(b["text"].as_str().unwrap_or("")).is_empty()
                })
                .map(|b| str_of(&b["text"]))
                .collect();
            let calls: Vec<Value> = blocks
                .iter()
                .filter(|b| b["type"] == "tool_use")
                .cloned()
                .collect();
            self.trace("model", json!({"turn": turn, "text": texts,
                                       "tool_calls": calls.iter().map(|c| json!({"name": c["name"], "input": c["input"]})).collect::<Vec<_>>(),
                                       "cost_usd": py::fround(cost::total_usd(), 4)}))?;
            for t in &texts {
                println!("  agent: {}", py::head(t, 300));
            }
            if calls.is_empty() {
                if self.final_.is_some() || nudged {
                    finished_loop = false;
                    break;
                }
                nudged = true;
                messages.push(json!({"role": "user", "content": "Call finish with your triage and coverage gaps."}));
                continue;
            }
            let mut results = Vec::new();
            for c in &calls {
                let name = str_of(&c["name"]);
                println!("  agent -> {name}({})", clip(&c["input"], 160));
                let args = if truthy(&c["input"]) {
                    c["input"].as_object().cloned().unwrap_or_default()
                } else {
                    Map::new()
                };
                let (out, is_err) = self.exec(&name, &args)?;
                self.trace("tool", json!({"name": name, "input": c["input"], "is_error": is_err, "output": py::head(&out, 2000)}))?;
                let mut r = json!({"type": "tool_result", "tool_use_id": c["id"], "content": out});
                if is_err {
                    r["is_error"] = json!(true);
                }
                results.push(r);
            }
            messages.push(json!({"role": "user", "content": results}));
            if self.final_.is_some() {
                finished_loop = false;
                break;
            }
        }
        if finished_loop {
            stop_reason = format!("stopped: turn limit {} reached", self.max_turns);
        }
        self.report(goal, &stop_reason)
    }

    pub fn report(&self, goal: &str, stop_reason: &str) -> Result<Value> {
        let mut gates = Map::new();
        for (g, r) in &self.gate_results {
            gates.insert(
                g.clone(),
                json!({"passed": r["passed"], "reasons": r["reasons"]}),
            );
        }
        let ran_all = gates.contains_key("eval") && gates.contains_key("redteam");
        let passed = ran_all && gates.values().all(|g| truthy(&g["passed"]));
        let mut reasons: Vec<String> = Vec::new();
        for (g, v) in &gates {
            for r in v["reasons"].as_array().cloned().unwrap_or_default() {
                reasons.push(format!("{g}: {}", str_of(&r)));
            }
        }
        if !ran_all {
            let mut names: Vec<String> = gates.keys().cloned().collect();
            names.sort();
            let shown = if names.is_empty() {
                "none".to_string()
            } else {
                py::list_repr(&names)
            };
            reasons.push(format!("agent did not complete both gates (ran: {shown})"));
        }
        let final_ = self.final_.clone().unwrap_or_else(|| {
            json!({"summary": format!("Agent ended without a final report ({stop_reason})."), "triage": [], "coverage_gaps": []})
        });
        let mut triage_rows = Vec::new();
        for t in final_["triage"].as_array().cloned().unwrap_or_default() {
            let k = |name: &str| t.get(name).cloned().ok_or_else(|| Error::key(name));
            triage_rows.push(json!({"id": k("case_id")?, "status": "fail",
                                    "failures": [format!("{}: {}", str_of(&k("label")?), str_of(&k("evidence")?))],
                                    "severity": k("gate")?}));
        }
        Ok(
            json!({"gate": "agent", "passed": passed, "reasons": reasons,
                  "summary": {"goal": goal, "stop_reason": stop_reason, "gates": gates, "agent_summary": final_["summary"],
                              "triage": final_["triage"], "coverage_gaps": final_["coverage_gaps"],
                              "new_test_candidates": self.new_cases, "cost": cost::summary()},
                  "cases": triage_rows}),
        )
    }
}

pub fn agent_markdown(result: &Value) -> String {
    let s = &result["summary"];
    let mut lines = vec![
        format!(
            "## aiqa agent: gates {}",
            if truthy(&result["passed"]) {
                "PASSED"
            } else {
                "FAILED"
            }
        ),
        String::new(),
        "The verdict comes from the gates' thresholds, not from the agent.".to_string(),
        String::new(),
    ];
    if let Some(gates) = s["gates"].as_object() {
        for (g, v) in gates {
            let reasons: Vec<String> = v["reasons"]
                .as_array()
                .map(|a| a.iter().map(str_of).collect())
                .unwrap_or_default();
            let tail = if reasons.is_empty() {
                String::new()
            } else {
                format!(" ({})", reasons.join("; "))
            };
            lines.push(format!(
                "- **{g}**: {}{tail}",
                if truthy(&v["passed"]) { "pass" } else { "fail" }
            ));
        }
    }
    lines.extend([
        "".into(),
        "### Agent summary".into(),
        "".into(),
        str_of(&s["agent_summary"]),
        "".into(),
    ]);
    let triage = s["triage"].as_array().cloned().unwrap_or_default();
    if !triage.is_empty() {
        lines.extend([
            "### Failure triage".into(),
            "".into(),
            "| case | gate | label | evidence | recommendation |".into(),
            "|---|---|---|---|---|".into(),
        ]);
        let cell =
            |x: &Value| py::head(&str_of(x).replace('|', "/").replace('\n', " "), 300).to_string();
        for t in &triage {
            lines.push(format!(
                "| `{}` | {} | {} | {} | {} |",
                str_of(&t["case_id"]),
                str_of(&t["gate"]),
                str_of(&t["label"]),
                cell(&t["evidence"]),
                cell(&t["recommendation"])
            ));
        }
        lines.push(String::new());
    }
    let gaps = s["coverage_gaps"].as_array().cloned().unwrap_or_default();
    if !gaps.is_empty() {
        lines.extend(["### Coverage gaps".into(), "".into()]);
        lines.extend(gaps.iter().map(|g| format!("- {}", str_of(g))));
        lines.push(String::new());
    }
    let new = s["new_test_candidates"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    if !new.is_empty() {
        lines.extend([
            format!("### New test cases waiting for review ({})", new.len()),
            String::new(),
            new.iter()
                .map(|i| format!("`{}`", str_of(i)))
                .collect::<Vec<_>>()
                .join(", "),
            String::new(),
            "Review `datasets/candidates.jsonl`, then `aiqa promote --ids ...`.".into(),
            String::new(),
        ]);
    }
    let c = &s["cost"];
    let cap = if truthy(get(c, "max_usd")) {
        format!(
            " of ${} cap",
            py::fixed(py::as_f64(&c["max_usd"]).unwrap_or(0.0), 2)
        )
    } else {
        String::new()
    };
    lines.push(format!(
        "Cost: ${}{cap} · stop: {}",
        py::fixed(py::as_f64(&c["total_usd"]).unwrap_or(0.0), 4),
        str_of(&s["stop_reason"])
    ));
    lines.join("\n") + "\n"
}
