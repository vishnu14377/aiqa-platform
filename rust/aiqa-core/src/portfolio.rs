//! Multi-app scorecard: one page for every AI app the company tests.

use crate::config::{Config, load_config, ps};
use crate::error::{Error, Result};
use crate::py::{get, str_of, truthy};
use crate::server::Store;
use serde_json::{Value, json};

fn card(name: &Value, cfg: &Config) -> Result<Value> {
    let x = crate::summary::executive(cfg)?;
    let hist = Store::new(cfg).history();
    let trend: Vec<Value> = hist
        .iter()
        .filter(|h| get(h, "gate") == "eval" && !get(h, "pass_rate").is_null())
        .map(|h| h["pass_rate"].clone())
        .collect();
    let trend = trend[trend.len().saturating_sub(10)..].to_vec();
    let last = hist
        .iter()
        .map(|h| {
            if truthy(get(h, "finished_at")) {
                str_of(&h["finished_at"])
            } else {
                String::new()
            }
        })
        .max();
    let risks = x["risks"].as_array().cloned().unwrap_or_default();
    Ok(
        json!({"name": name, "project": cfg.at("project")?, "verdict": x["verdict"], "headline": x["headline"],
              "top_risk": risks.first().map(|r| r["text"].clone()), "numbers": x["numbers"],
              "eval_trend": trend, "last_run": last.filter(|l| !l.is_empty()), "ai_cost": x["roi"]["ai_cost"]}),
    )
}

pub fn portfolio(cfg: &Config) -> Result<Vec<Value>> {
    let name = if truthy(cfg.get("name")) {
        cfg.get("name").clone()
    } else {
        cfg.at("project")?.clone()
    };
    let mut cards = vec![card(&name, cfg)?];
    let entries = cfg.get("portfolio");
    let entries = if truthy(entries) {
        entries.as_array().cloned().unwrap_or_default()
    } else {
        vec![]
    };
    for entry in entries {
        let name = if truthy(get(&entry, "name")) {
            entry["name"].clone()
        } else {
            get(&entry, "config").clone()
        };
        let res = (|| -> Result<Value> {
            let c = entry.get("config").ok_or_else(|| Error::key("config"))?;
            let p = cfg
                .path_v(c)
                .ok_or_else(|| Error::Type("expected str, bytes or os.PathLike object".into()))?;
            card(&name, &load_config(&ps(&p))?)
        })();
        match res {
            Ok(c) => cards.push(c),
            Err(
                e @ (Error::Config(_) | Error::FileNotFound(_) | Error::Key(_) | Error::Value(_)),
            ) => cards.push(failed(&name, &e)),
            Err(e @ Error::Other(..)) if is_os_error(&e) => cards.push(failed(&name, &e)),
            Err(e) => return Err(e),
        }
    }
    Ok(cards)
}

fn is_os_error(e: &Error) -> bool {
    matches!(
        e.type_name(),
        "OSError" | "IsADirectoryError" | "PermissionError" | "NotADirectoryError"
    )
}

fn failed(name: &Value, e: &Error) -> Value {
    json!({"name": name, "verdict": "unknown", "headline": format!("Could not read this app: {e}"), "numbers": {},
           "eval_trend": [], "last_run": null, "top_risk": null, "ai_cost": null})
}
