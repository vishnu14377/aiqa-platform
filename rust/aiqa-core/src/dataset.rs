//! Test cases: load, validate, save. Golden datasets are JSONL (one case per line) or YAML lists.

use crate::config::ps;
use crate::error::{Error, Result, mkdirs, read_text, write_text};
use crate::{py, yaml};
use serde_json::{Map, Value, json};
use std::path::Path;

pub const FIELDS: [&str; 10] = [
    "id",
    "input",
    "messages",
    "turns",
    "expected",
    "context",
    "assertions",
    "tags",
    "critical",
    "metadata",
];

/// One test case. Fields keep whatever JSON the dataset held, as the Python dataclass does.
#[derive(Clone, Debug, PartialEq)]
pub struct Case {
    pub id: Value,
    pub input: Value,
    pub messages: Value,
    pub turns: Value,
    pub expected: Value,
    pub context: Value,
    pub assertions: Value,
    pub tags: Value,
    pub critical: Value,
    pub metadata: Value,
}

impl Default for Case {
    fn default() -> Self {
        Case {
            id: Value::String(String::new()),
            input: Value::Null,
            messages: Value::Null,
            turns: Value::Null,
            expected: Value::Null,
            context: Value::Null,
            assertions: json!([]),
            tags: json!([]),
            critical: Value::Bool(false),
            metadata: json!({}),
        }
    }
}

impl Case {
    pub fn id_str(&self) -> String {
        py::str_of(&self.id)
    }

    /// `context_text`.
    pub fn context_text(&self) -> String {
        match &self.context {
            Value::Array(a) => a.iter().map(py::str_of).collect::<Vec<_>>().join("\n\n"),
            v if py::truthy(v) => py::str_of(v),
            _ => String::new(),
        }
    }

    /// `initial_messages()`.
    pub fn initial_messages(&self) -> Vec<Value> {
        if py::truthy(&self.messages) {
            return self.messages.as_array().cloned().unwrap_or_default();
        }
        let input = if py::truthy(&self.input) {
            self.input.clone()
        } else {
            Value::String(String::new())
        };
        vec![json!({"role": "user", "content": input})]
    }

    pub fn assertions(&self) -> Vec<Value> {
        self.assertions.as_array().cloned().unwrap_or_default()
    }

    pub fn tag_list(&self) -> Vec<String> {
        self.tags
            .as_array()
            .map(|a| a.iter().map(py::str_of).collect())
            .unwrap_or_default()
    }

    pub fn turns_list(&self) -> Vec<Value> {
        self.turns.as_array().cloned().unwrap_or_default()
    }

    pub fn is_critical(&self) -> bool {
        py::truthy(&self.critical)
    }

    pub fn meta(&self, key: &str) -> &Value {
        py::get(&self.metadata, key)
    }

    pub fn meta_mut(&mut self) -> &mut Map<String, Value> {
        if !self.metadata.is_object() {
            self.metadata = json!({});
        }
        self.metadata.as_object_mut().expect("object") // INFALLIBLE: set to an object just above
    }

    fn field(&self, name: &str) -> &Value {
        match name {
            "id" => &self.id,
            "input" => &self.input,
            "messages" => &self.messages,
            "turns" => &self.turns,
            "expected" => &self.expected,
            "context" => &self.context,
            "assertions" => &self.assertions,
            "tags" => &self.tags,
            "critical" => &self.critical,
            _ => &self.metadata,
        }
    }

    /// `to_dict()`: every field except those equal to None, [], {} or False (0 counts as False).
    pub fn to_dict(&self) -> Value {
        let mut out = Map::new();
        for name in FIELDS {
            let v = self.field(name);
            let dropped = match v {
                Value::Null => true,
                Value::Array(a) => a.is_empty(),
                Value::Object(o) => o.is_empty(),
                Value::Bool(b) => !b,
                Value::Number(n) => n.as_f64() == Some(0.0),
                Value::String(_) => false,
            };
            if !dropped {
                out.insert(name.to_string(), v.clone());
            }
        }
        Value::Object(out)
    }
}

/// `case_from_dict(d, idx)`.
pub fn case_from_dict(d: &Value, idx: usize) -> Result<Case> {
    let obj = d.as_object().ok_or_else(|| {
        Error::Other(
            "AttributeError".into(),
            format!("'{}' object has no attribute 'get'", type_name(d)),
        )
    })?;
    let mut meta: Map<String, Value> = match obj.get("metadata") {
        Some(Value::Object(m)) => m.clone(),
        Some(v) if py::truthy(v) => {
            return Err(Error::Value(
                "dictionary update sequence element #0 has length 1; 2 is required".into(),
            ));
        }
        _ => Map::new(),
    };
    for (k, v) in obj {
        if !FIELDS.contains(&k.as_str()) {
            meta.insert(k.clone(), v.clone());
        }
    }
    let mut c = Case::default();
    let get = |k: &str| obj.get(k).cloned();
    if let Some(v) = get("id") {
        c.id = v;
    } else {
        c.id = Value::String(format!("case-{}", idx + 1));
    }
    if let Some(v) = get("input") {
        c.input = v;
    }
    if let Some(v) = get("messages") {
        c.messages = v;
    }
    if let Some(v) = get("turns") {
        c.turns = v;
    }
    if let Some(v) = get("expected") {
        c.expected = v;
    }
    if let Some(v) = get("context") {
        c.context = v;
    }
    if let Some(v) = get("assertions") {
        c.assertions = v;
    }
    if let Some(v) = get("tags") {
        c.tags = v;
    }
    if let Some(v) = get("critical") {
        c.critical = v;
    }
    c.metadata = Value::Object(meta);
    if !(py::truthy(&c.input) || py::truthy(&c.messages) || py::truthy(&c.turns)) {
        return Err(Error::Dataset(format!(
            "case {}: needs `input`, `messages`, or `turns`",
            c.id_str()
        )));
    }
    Ok(c)
}

pub fn type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(n) => {
            if n.is_f64() {
                "float"
            } else {
                "int"
            }
        }
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(_) => "dict",
    }
}

/// `load_cases(path)`.
pub fn load_cases(path: &Path) -> Result<Vec<Case>> {
    if !path.exists() {
        return Err(Error::Dataset(format!("dataset not found: {}", ps(path))));
    }
    let text = read_text(path)?;
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    let rows: Vec<Value> = if ext == ".yaml" || ext == ".yml" {
        let v = yaml::safe_load(&text).map_err(|e| Error::Other("ScannerError".into(), e))?;
        match v {
            Value::Array(a) => a,
            v if !py::truthy(&v) => Vec::new(),
            Value::Object(m) => m.keys().map(|k| Value::String(k.clone())).collect(),
            other => vec![other],
        }
    } else {
        let mut rows = Vec::new();
        for (n, line) in py::splitlines(&text).into_iter().enumerate() {
            if !line.trim().is_empty() && !line.trim_start().starts_with("//") {
                match py::loads(line) {
                    Ok(v) => rows.push(v),
                    Err(e) => {
                        return Err(Error::Dataset(format!(
                            "{}:{}: invalid JSON: {e}",
                            ps(path),
                            n + 1
                        )));
                    }
                }
            }
        }
        rows
    };
    let mut cases = Vec::with_capacity(rows.len());
    for (i, r) in rows.iter().enumerate() {
        cases.push(case_from_dict(r, i)?);
    }
    for c in &mut cases {
        if let Value::String(s) = &c.context
            && let Some(rest) = s.strip_prefix("file:")
        {
            let p = path.parent().unwrap_or(Path::new("")).join(rest);
            c.context = Value::String(read_text(&crate::config::pypath(&p))?);
        }
    }
    let ids: Vec<String> = cases.iter().map(Case::id_str).collect();
    let mut dupes: Vec<&String> = ids
        .iter()
        .filter(|i| ids.iter().filter(|j| j == i).count() > 1)
        .collect();
    dupes.sort();
    dupes.dedup();
    if !dupes.is_empty() {
        return Err(Error::Dataset(format!(
            "duplicate case ids in {}: {}",
            ps(path),
            py::list_repr(&dupes)
        )));
    }
    Ok(cases)
}

/// `append_cases`: adds the cases whose id is not in the file yet; returns how many.
pub fn append_cases(path: &Path, cases: &[Case]) -> Result<usize> {
    if let Some(parent) = path.parent() {
        mkdirs(parent)?;
    }
    let mut seen: Vec<Value> = Vec::new();
    if path.exists() {
        for line in py::splitlines(&read_text(path)?) {
            if let Ok(v) = serde_json::from_str::<Value>(line) {
                seen.push(py::get(&v, "id").clone());
            }
        }
    }
    let mut added = 0;
    let mut text = String::new();
    for c in cases {
        if seen.iter().any(|s| py::py_eq(s, &c.id)) {
            continue;
        }
        seen.push(c.id.clone());
        text.push_str(&py::dumps_u(&c.to_dict()));
        text.push('\n');
        added += 1;
    }
    crate::error::append_text(path, &text)?;
    Ok(added)
}

/// `write_cases`.
pub fn write_cases(path: &Path, cases: &[Case]) -> Result<()> {
    if let Some(parent) = path.parent() {
        mkdirs(parent)?;
    }
    let text: String = cases
        .iter()
        .map(|c| py::dumps_u(&c.to_dict()) + "\n")
        .collect();
    write_text(path, &text)
}
