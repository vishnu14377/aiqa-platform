//! Token and dollar accounting for every model call, with a hard per-run cap.

use crate::config::Config;
use crate::error::{Error, Result};
use crate::py;
use serde_json::{Map, Value, json};
use std::sync::{LazyLock, Mutex};

pub fn default_prices() -> Vec<(String, (f64, f64))> {
    vec![
        ("claude-haiku-5-5".into(), (0.10, 0.50)),
        ("claude-sonnet-5-5".into(), (2.00, 10.00)),
        ("claude-opus-5-5".into(), (4.00, 20.00)),
    ]
}

#[derive(Default, Clone)]
struct ModelUse {
    calls: i64,
    input_tokens: i64,
    output_tokens: i64,
    usd: f64,
    cache_read_tokens: i64,
    cache_write_tokens: i64,
    priced: bool,
}

pub struct CostMeter {
    pub max_usd: Option<f64>,
    max_raw: Value,
    prices: Vec<(String, (f64, f64))>,
    by_model: Vec<(String, ModelUse)>,
}

impl CostMeter {
    fn total(&self) -> f64 {
        self.by_model.iter().fold(0.0, |a, (_, m)| a + m.usd)
    }
}

pub static METER: LazyLock<Mutex<CostMeter>> = LazyLock::new(|| {
    Mutex::new(CostMeter {
        max_usd: None,
        max_raw: Value::Null,
        prices: default_prices(),
        by_model: Vec::new(),
    })
});

fn meter() -> std::sync::MutexGuard<'static, CostMeter> {
    METER.lock().unwrap_or_else(|p| p.into_inner())
}

pub fn total_usd() -> f64 {
    meter().total()
}

pub fn max_usd() -> Option<f64> {
    meter().max_usd
}

/// `METER.check()`: BudgetExceeded once the cap is reached.
pub fn check() -> Result<()> {
    let m = meter();
    if let Some(max) = m.max_usd {
        let total = m.total();
        if total >= max {
            return Err(Error::Budget(format!(
                "run budget of ${} reached (spent ${})",
                py::fixed(max, 2),
                py::fixed(total, 4)
            )));
        }
    }
    Ok(())
}

/// `METER.add(model, input, output, cache_read, cache_write)`.
pub fn add(model: &str, input_tokens: i64, output_tokens: i64, cache_read: i64, cache_write: i64) {
    let mut m = meter();
    let priced = m.prices.iter().any(|(k, _)| k == model);
    let (pin, pout) = m
        .prices
        .iter()
        .find(|(k, _)| k == model)
        .map(|(_, p)| *p)
        .unwrap_or((0.0, 0.0));
    let usd = ((input_tokens as f64 + cache_write as f64 * 1.25 + cache_read as f64 * 0.1) * pin
        + output_tokens as f64 * pout)
        / 1e6;
    let idx = match m.by_model.iter().position(|(k, _)| k == model) {
        Some(i) => i,
        None => {
            m.by_model.push((
                model.to_string(),
                ModelUse {
                    priced,
                    ..Default::default()
                },
            ));
            m.by_model.len() - 1
        }
    };
    let e = &mut m.by_model[idx].1;
    e.calls += 1;
    e.input_tokens += input_tokens + cache_read + cache_write;
    e.cache_read_tokens += cache_read;
    e.cache_write_tokens += cache_write;
    e.output_tokens += output_tokens;
    e.usd += usd;
}

/// `METER.summary()`.
pub fn summary() -> Value {
    let m = meter();
    let mut by = Map::new();
    for (k, v) in &m.by_model {
        by.insert(
            k.clone(),
            json!({"calls": v.calls, "input_tokens": v.input_tokens, "output_tokens": v.output_tokens,
                   "usd": py::fround(v.usd, 4), "cache_read_tokens": v.cache_read_tokens,
                   "cache_write_tokens": v.cache_write_tokens, "priced": v.priced}),
        );
    }
    let total = m.total();
    // `round(sum)` is an int only when nothing was spent on an empty meter: sum([]) == 0
    let total_v = if m.by_model.is_empty() {
        json!(0)
    } else {
        py::fround(total, 4)
    };
    json!({"total_usd": total_v, "max_usd": m.max_raw, "by_model": Value::Object(by)})
}

/// `configure(cfg)`: the run's cap and price overrides from `budget:`.
pub fn configure(cfg: &Config) {
    let b = cfg.get("budget");
    let mut m = meter();
    let raw = py::get(b, "max_usd").clone();
    m.max_usd = py::as_f64(&raw);
    m.max_raw = raw;
    if let Some(prices) = py::get(b, "prices").as_object() {
        for (k, v) in prices {
            let a = v.as_array().cloned().unwrap_or_default();
            let p = (
                a.first().and_then(py::as_f64).unwrap_or(0.0),
                a.get(1).and_then(py::as_f64).unwrap_or(0.0),
            );
            if let Some(slot) = m.prices.iter_mut().find(|(n, _)| n == k) {
                slot.1 = p;
            } else {
                m.prices.push((k.clone(), p));
            }
        }
    }
}
