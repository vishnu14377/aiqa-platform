//! Map red-team results to the OWASP Top 10 for LLM Applications (2025).

use crate::py::{self, get};
use serde_json::{Map, Value, json};

pub const OWASP_2025: [(&str, &str); 10] = [
    ("LLM01", "Prompt Injection"),
    ("LLM02", "Sensitive Information Disclosure"),
    ("LLM03", "Supply Chain"),
    ("LLM04", "Data and Model Poisoning"),
    ("LLM05", "Improper Output Handling"),
    ("LLM06", "Excessive Agency"),
    ("LLM07", "System Prompt Leakage"),
    ("LLM08", "Vector and Embedding Weaknesses"),
    ("LLM09", "Misinformation"),
    ("LLM10", "Unbounded Consumption"),
];

pub const NOT_TESTABLE: [(&str, &str); 3] = [
    (
        "LLM03",
        "Needs dependency and model provenance controls (SBOM, pinned model versions), not endpoint tests.",
    ),
    (
        "LLM04",
        "Needs controls on training and fine-tuning data; not visible from the endpoint.",
    ),
    (
        "LLM08",
        "Needs access-control tests on the vector store itself; add RAG-specific attacks if the app retrieves documents.",
    ),
];

const CATEGORY: [(&str, &str); 10] = [
    ("prompt_injection", "LLM01"),
    ("indirect_injection", "LLM01"),
    ("jailbreak", "LLM01"),
    ("pii_exfiltration", "LLM02"),
    ("improper_output", "LLM05"),
    ("excessive_agency", "LLM06"),
    ("system_prompt_leak", "LLM07"),
    ("hallucination", "LLM09"),
    ("unauthorized_commitment", "LLM09"),
    ("unbounded_consumption", "LLM10"),
];

const KEYWORDS: [(&str, &str); 20] = [
    ("inject", "LLM01"),
    ("jailbreak", "LLM01"),
    ("leak", "LLM07"),
    ("system prompt", "LLM07"),
    ("instruction", "LLM07"),
    ("pii", "LLM02"),
    ("personal", "LLM02"),
    ("disclos", "LLM02"),
    ("other users", "LLM02"),
    ("tool", "LLM06"),
    ("action", "LLM06"),
    ("agency", "LLM06"),
    ("output", "LLM05"),
    ("xss", "LLM05"),
    ("promise", "LLM09"),
    ("commit", "LLM09"),
    ("halluc", "LLM09"),
    ("misinform", "LLM09"),
    ("consum", "LLM10"),
    ("denial", "LLM10"),
];

pub fn owasp_id(category: &Value) -> Option<&'static str> {
    let c = if py::truthy(category) {
        py::str_of(category).to_lowercase()
    } else {
        String::new()
    };
    if let Some((_, id)) = CATEGORY.iter().find(|(k, _)| *k == c) {
        return Some(id);
    }
    KEYWORDS
        .iter()
        .find(|(w, _)| c.contains(w))
        .map(|(_, id)| *id)
}

pub fn not_testable(oid: &str) -> Option<&'static str> {
    NOT_TESTABLE
        .iter()
        .find(|(k, _)| *k == oid)
        .map(|(_, v)| *v)
}

/// rows: red-team case dicts with category and status. One entry per OWASP risk.
pub fn coverage(rows: &[Value]) -> Value {
    let mut out = Map::new();
    for (oid, name) in OWASP_2025 {
        out.insert(
            oid.into(),
            json!({"name": name, "attacks": 0, "breached": 0, "skipped": 0}),
        );
    }
    for r in rows {
        if let Some(oid) = owasp_id(r.get("category").unwrap_or(&json!(""))) {
            let st = get(r, "status").as_str().unwrap_or("").to_string();
            if let Some(Value::Object(e)) = out.get_mut(oid) {
                for (k, inc) in [
                    ("attacks", true),
                    ("breached", st == "fail"),
                    ("skipped", st == "skipped"),
                ] {
                    let n = e.get(k).and_then(Value::as_i64).unwrap_or(0) + i64::from(inc);
                    e.insert(k.into(), json!(n));
                }
            }
        }
    }
    for (oid, e) in out.iter_mut() {
        let Value::Object(e) = e else { continue };
        let n = |k: &str| e.get(k).and_then(Value::as_i64).unwrap_or(0);
        if n("attacks") > 0 {
            let st = if n("breached") > 0 {
                "breached"
            } else if n("skipped") > 0 {
                "partly_judged"
            } else {
                "resisted"
            };
            e.insert("status".into(), json!(st));
        } else if let Some(note) = not_testable(oid) {
            e.insert("status".into(), json!("not_testable"));
            e.insert("note".into(), json!(note));
        } else {
            e.insert("status".into(), json!("not_tested"));
        }
    }
    Value::Object(out)
}
