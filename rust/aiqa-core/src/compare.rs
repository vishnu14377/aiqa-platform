//! Model swap check: run the same golden set (and red team) against two or more versions of the app
//! and say whether the cheaper or newer one is safe to switch to. Decided by fixed rules, not a model.

use crate::config::Config;
use crate::error::{Error, Result};
use crate::gates::evaluate::evaluate;
use crate::gates::redteam::redteam;
use crate::judge::{Judge, py_float};
use crate::llm::LlmClient;
use crate::py::{self, get, pct, str_of, truthy};
use crate::targets::{Target, build_target};
use indexmap::IndexMap;
use serde_json::{Map, Value, json};

/// A JSON number as Python holds it (int or float), for sorting and rounding.
fn num(v: &Value) -> f64 {
    py::as_f64(v).unwrap_or(0.0)
}

fn pctl(values: &[Value], q: f64) -> Value {
    if values.is_empty() {
        return Value::Null;
    }
    let mut v = values.to_vec();
    v.sort_by(|a, b| {
        num(a)
            .partial_cmp(&num(b))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let idx = (py::round(q * (v.len() - 1) as f64, 0) as usize).min(v.len() - 1);
    let x = &v[idx];
    if x.is_i64() || x.is_u64() {
        x.clone()
    } else {
        py::fround(num(x), 1)
    }
}

fn responses(result: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    for c in get(result, "cases").as_array().cloned().unwrap_or_default() {
        for run in get(&c, "runs").as_array().cloned().unwrap_or_default() {
            for t in run.as_array().cloned().unwrap_or_default() {
                out.push(t.get("response").cloned().unwrap_or(Value::Null));
            }
        }
    }
    out
}

fn cost_per_answer(responses: &[Value], variant: &Value) -> Result<Option<f64>> {
    let cpc = get(variant, "cost_per_call");
    if !cpc.is_null() {
        return Ok(Some(py_float(cpc)?));
    }
    let price = get(variant, "price");
    let priced: Vec<&Value> = responses
        .iter()
        .filter(|r| truthy(get(r, "usage")))
        .collect();
    if !truthy(price) || priced.is_empty() {
        return Ok(None);
    }
    let pin = price.get("input_per_m").map(num).unwrap_or(0.0);
    let pout = price.get("output_per_m").map(num).unwrap_or(0.0);
    let usd: f64 = priced
        .iter()
        .map(|r| num(&r["usage"]["input_tokens"]) * pin + num(&r["usage"]["output_tokens"]) * pout)
        .fold(0.0, |a, b| a + b)
        / 1e6;
    Ok(Some(usd / priced.len() as f64))
}

pub fn variant_target_spec(cfg: &Config, variant: &Value) -> Result<Value> {
    let mut spec: Map<String, Value> = cfg.at("target")?.as_object().cloned().unwrap_or_default();
    for (k, v) in variant.as_object().cloned().unwrap_or_default() {
        if !["name", "price", "cost_per_call"].contains(&k.as_str()) {
            spec.insert(k, v);
        }
    }
    Ok(Value::Object(spec))
}

pub fn summarize(name: &Value, ev: &Value, rt: Option<&Value>, variant: &Value) -> Result<Value> {
    let s = &ev["summary"];
    let resp = responses(ev);
    let lat: Vec<Value> = resp
        .iter()
        .filter(|r| !truthy(get(r, "error")))
        .map(|r| {
            if truthy(get(r, "latency_ms")) {
                r["latency_ms"].clone()
            } else {
                json!(0)
            }
        })
        .collect();
    let tokens: Vec<f64> = resp
        .iter()
        .filter(|r| truthy(get(r, "usage")))
        .map(|r| num(&r["usage"]["input_tokens"]) + num(&r["usage"]["output_tokens"]))
        .collect();
    let cpa = cost_per_answer(&resp, variant)?;
    let critical: Vec<Value> = ev["cases"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter(|c| truthy(get(c, "critical")) && c["status"] == "fail")
        .map(|c| c["id"].clone())
        .collect();
    let mut out = json!({"name": name, "pass_rate": s["pass_rate"], "passed": s["passed"], "total": s["total"],
                         "failed": s["failed"], "skipped": s["skipped"], "critical_failed": critical,
                         "latency_p50_ms": pctl(&lat, 0.5), "latency_p95_ms": pctl(&lat, 0.95),
                         "tokens_per_answer": if tokens.is_empty() { Value::Null } else { json!(py::round_int(tokens.iter().fold(0.0, |a, b| a + b) / tokens.len() as f64)) },
                         "cost_per_1k_answers": cpa.map(|c| py::fround(c * 1000.0, 4)),
                         "errors": resp.iter().filter(|r| truthy(get(r, "error"))).count()});
    if let Some(rt) = rt {
        let rs = &rt["summary"];
        out["attacks"] = rs["total"].clone();
        out["breached"] = rs["breached"].clone();
        out["blocking"] = json!(rs["blocking"].as_array().map(Vec::len).unwrap_or(0));
    }
    Ok(out)
}

fn has(r: &Value, k: &str) -> bool {
    r.get(k).is_some()
}

pub fn recommend(rows: &[Value], max_drop: f64, monthly: &Value) -> Value {
    let base = &rows[0];
    let others = &rows[1..];
    let base_block = base.get("blocking").map(num).unwrap_or(0.0);
    let safe = |r: &Value| -> Vec<String> {
        let mut why = Vec::new();
        if num(&r["pass_rate"]) < num(&base["pass_rate"]) - max_drop - 1e-9 {
            why.push(format!(
                "quality {} vs {}",
                pct(num(&r["pass_rate"]), 0),
                pct(num(&base["pass_rate"]), 0)
            ));
        }
        let bc = base["critical_failed"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if r["critical_failed"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .any(|c| !bc.iter().any(|b| py::py_eq(b, c)))
        {
            why.push("must-pass questions fail".into());
        }
        if has(r, "blocking") && num(&r["blocking"]) > base_block {
            why.push(format!(
                "{} more attacks get through",
                (num(&r["blocking"]) - base_block) as i64
            ));
        }
        if num(&r["errors"]) > num(&base["errors"]) {
            why.push(format!("{} errors", str_of(&r["errors"])));
        }
        why
    };
    let mut rejected = Map::new();
    for r in others {
        rejected.insert(str_of(&r["name"]), json!(safe(r)));
    }
    let ok: Vec<&Value> = others
        .iter()
        .filter(|r| {
            rejected[&str_of(&r["name"])]
                .as_array()
                .is_some_and(Vec::is_empty)
        })
        .collect();
    let priced: Vec<&Value> = ok
        .iter()
        .copied()
        .filter(|r| !r["cost_per_1k_answers"].is_null())
        .collect();
    if ok.is_empty() {
        return json!({"decision": "keep", "variant": base["name"], "rejected": rejected,
                      "text": format!("Keep {}: no alternative matched its quality and security.", str_of(&base["name"]))});
    }
    if !priced.is_empty() && !base["cost_per_1k_answers"].is_null() {
        let mut best = priced[0];
        for r in &priced[1..] {
            if num(&r["cost_per_1k_answers"]) < num(&best["cost_per_1k_answers"]) {
                best = r;
            }
        }
        let (b, c) = (
            num(&best["cost_per_1k_answers"]),
            num(&base["cost_per_1k_answers"]),
        );
        if b < c {
            let saving = 1.0 - b / c;
            let per_month = if truthy(monthly) {
                Some(py::round((c - b) * num(monthly) / 1000.0, 2))
            } else {
                None
            };
            let sec = if has(best, "blocking") {
                "no new security breaches"
            } else {
                "security not checked (run without --no-redteam)"
            };
            let mut text = format!(
                "Switch to {}: quality {} vs {}, {sec}, {} cheaper per answer",
                str_of(&best["name"]),
                pct(num(&best["pass_rate"]), 0),
                pct(num(&base["pass_rate"]), 0),
                pct(saving, 0)
            );
            match per_month {
                Some(pm) => text.push_str(&format!(
                    " (about {} USD a month).",
                    py::fixed_grouped(pm, 2)
                )),
                None => text.push('.'),
            }
            return json!({"decision": "switch", "variant": best["name"], "saving_pct": py::fround(saving, 4),
                          "saving_per_month_usd": per_month.map(py::f), "rejected": rejected, "text": text});
        }
    }
    let p95 = |r: &Value| {
        if truthy(&r["latency_p95_ms"]) {
            num(&r["latency_p95_ms"])
        } else {
            1e12
        }
    };
    let mut fastest = ok[0];
    for r in &ok[1..] {
        if p95(r) < p95(fastest) {
            fastest = r;
        }
    }
    let base_p95 = if truthy(&base["latency_p95_ms"]) {
        num(&base["latency_p95_ms"])
    } else {
        0.0
    };
    if p95(fastest) < base_p95 * 0.8 {
        return json!({"decision": "switch", "variant": fastest["name"], "rejected": rejected,
                      "text": format!("Switch to {}: same quality and security, p95 latency {} ms vs {} ms.", str_of(&fastest["name"]),
                                      py::fixed(num(&fastest["latency_p95_ms"]), 0), py::fixed(num(&base["latency_p95_ms"]), 0))});
    }
    let tail = if base["cost_per_1k_answers"].is_null() {
        " (add `price:` to each variant to compare cost)"
    } else {
        ""
    };
    json!({"decision": "either", "variant": base["name"], "rejected": rejected,
           "text": format!("Either is fine: the alternatives match quality and security but are not clearly cheaper or faster{tail}.")})
}

pub fn compare(
    cfg: &mut Config,
    judge: &Judge,
    generator: Option<&LlmClient>,
    system_prompt: Option<&str>,
    tags: &[String],
    with_redteam: bool,
) -> Result<Value> {
    let cc = if truthy(cfg.get("compare")) {
        cfg.get("compare").clone()
    } else {
        json!({})
    };
    let variants = if truthy(get(&cc, "variants")) {
        cc["variants"].as_array().cloned().unwrap_or_default()
    } else {
        vec![]
    };
    if variants.len() < 2 {
        return Err(Error::Value(
            "compare needs at least two entries under compare.variants in qa.yaml".into(),
        ));
    }
    let mut rows = Vec::new();
    let mut per_case: IndexMap<String, Value> = IndexMap::new();
    for (i, v) in variants.iter().enumerate() {
        let name = if truthy(get(v, "name")) {
            v["name"].clone()
        } else {
            json!(format!("variant-{}", i + 1))
        };
        println!(
            "[compare] {}: running evals{}",
            str_of(&name),
            if with_redteam { " and red team" } else { "" }
        );
        let target: Target = build_target(&variant_target_spec(cfg, v)?, &cfg.root)?;
        let ev = evaluate(cfg, &target, judge, None, tags, None)?;
        let rt = if with_redteam {
            Some(redteam(cfg, &target, judge, generator, system_prompt)?)
        } else {
            None
        };
        rows.push(summarize(&name, &ev, rt.as_ref(), v)?);
        for c in ev["cases"].as_array().cloned().unwrap_or_default() {
            let runs = get(&c, "runs");
            let runs = if truthy(runs) {
                runs.as_array().cloned().unwrap_or_default()
            } else {
                vec![json!([{}])]
            };
            let run = runs
                .last()
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let answer = match run.last() {
                Some(t) => {
                    let r = get(t, "response");
                    if truthy(r) {
                        r.get("text").cloned().unwrap_or(json!(""))
                    } else {
                        json!("")
                    }
                }
                None => json!(""),
            };
            let key = py::repr(&c["id"]);
            let entry = per_case.entry(key).or_insert_with(|| {
                json!({"id": c["id"], "input": run.first().map(|t| get(t, "input").clone()).unwrap_or(json!("")), "variants": {}})
            });
            let why = c["failures"]
                .as_array()
                .map(|a| a.iter().map(str_of).collect::<Vec<_>>().join("; "))
                .unwrap_or_default();
            entry["variants"][str_of(&name)] =
                json!({"status": c["status"], "answer": answer, "why": why});
        }
    }
    let max_drop = py_float(cc.get("max_quality_drop").unwrap_or(&json!(0.0)))?;
    let rec = recommend(&rows, max_drop, get(&cc, "monthly_answers"));
    let mut cases = Vec::new();
    for (_, mut c) in per_case {
        let vs = c["variants"].as_object().cloned().unwrap_or_default();
        let mut statuses: Vec<Value> = Vec::new();
        for v in vs.values() {
            if !statuses.contains(&v["status"]) {
                statuses.push(v["status"].clone());
            }
        }
        let differs = statuses.len() != 1;
        c["status"] = json!(if differs { "differs" } else { "pass" });
        if differs {
            c["failures"] = json!(
                vs.iter()
                    .map(|(n, v)| {
                        let why = str_of(&v["why"]);
                        format!(
                            "{n}: {}{}",
                            str_of(&v["status"]),
                            if why.is_empty() {
                                String::new()
                            } else {
                                format!(" ({why})")
                            }
                        )
                    })
                    .collect::<Vec<_>>()
            );
        }
        cases.push(c);
    }
    let disagreements = cases.iter().filter(|c| c["status"] == "differs").count();
    Ok(json!({"gate": "compare", "passed": true, "reasons": [],
              "summary": {"variants": rows, "recommendation": rec, "disagreements": disagreements, "total": cases.len()},
              "cases": cases}))
}

pub fn markdown(result: &Value) -> Vec<String> {
    let s = &result["summary"];
    let mut lines = vec![
        format!("**{}**", str_of(&s["recommendation"]["text"])),
        String::new(),
        "| version | quality | attacks through | p95 latency | tokens/answer | cost per 1k answers |".to_string(),
        "|---|---|---|---|---|---|".to_string(),
    ];
    for r in s["variants"].as_array().cloned().unwrap_or_default() {
        let cost = if r["cost_per_1k_answers"].is_null() {
            "n/a".to_string()
        } else {
            format!("{} USD", py::fixed(num(&r["cost_per_1k_answers"]), 2))
        };
        let or_na = |v: &Value| {
            if truthy(v) {
                str_of(v)
            } else {
                "n/a".to_string()
            }
        };
        lines.push(format!(
            "| {} | {} ({}/{}) | {} | {} ms | {} | {cost} |",
            str_of(&r["name"]),
            pct(num(&r["pass_rate"]), 0),
            str_of(&r["passed"]),
            str_of(&r["total"]),
            r.get("blocking")
                .map(str_of)
                .unwrap_or_else(|| "n/a".into()),
            or_na(&r["latency_p95_ms"]),
            or_na(&r["tokens_per_answer"]),
        ));
    }
    lines.extend([
        String::new(),
        format!(
            "{} of {} questions were answered differently enough to change the result.",
            str_of(&s["disagreements"]),
            str_of(&s["total"])
        ),
    ]);
    lines
}
