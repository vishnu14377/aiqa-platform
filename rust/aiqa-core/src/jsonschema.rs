//! JSON Schema validation as python-jsonschema 4.x reports it for `json_schema` assertions:
//! Draft 2020-12 keywords, errors in schema keyword order, `best_match` to pick the one to show,
//! and the same message text (`'x' is a required property`, `5 is not of type 'string'`).

use crate::py::{self, repr};
use serde_json::Value;

#[derive(Clone, Debug)]
pub struct VError {
    pub message: String,
    pub path: Vec<Value>,
    pub validator: String,
    schema: Value,
    instance: Value,
    pub context: Vec<VError>,
}

const SIMPLE_TYPES: [&str; 7] = [
    "array", "boolean", "integer", "null", "number", "object", "string",
];

fn is_type(v: &Value, t: &str) -> bool {
    match t {
        "array" => v.is_array(),
        "boolean" => v.is_boolean(),
        "integer" => match v {
            Value::Number(n) => {
                n.is_i64() || n.is_u64() || n.as_f64().is_some_and(|x| x.fract() == 0.0)
            }
            _ => false,
        },
        "null" => v.is_null(),
        "number" => v.is_number(),
        "object" => v.is_object(),
        "string" => v.is_string(),
        _ => false,
    }
}

/// jsonschema's `equal`: bools are not numbers, 1 == 1.0, containers compared deeply.
fn equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Bool(_), _) | (_, Value::Bool(_)) => false,
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| equal(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| equal(v, w)))
        }
        _ => a == b,
    }
}

fn err(msg: String, validator: &str, schema: &Value, instance: &Value) -> VError {
    VError {
        message: msg,
        path: vec![],
        validator: validator.into(),
        schema: schema.clone(),
        instance: instance.clone(),
        context: vec![],
    }
}

fn descend(instance: &Value, schema: &Value, path: Option<Value>) -> Vec<VError> {
    let mut errs = iter_errors(instance, schema);
    if let Some(p) = path {
        for e in &mut errs {
            e.path.insert(0, p.clone());
        }
    }
    errs
}

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or(0.0)
}

/// Every error of `instance` against `schema`, in schema keyword order.
pub fn iter_errors(instance: &Value, schema: &Value) -> Vec<VError> {
    let mut out = Vec::new();
    let s = match schema {
        Value::Bool(true) => return out,
        Value::Bool(false) => {
            out.push(err(
                format!("False schema does not allow {}", repr(instance)),
                "False",
                schema,
                instance,
            ));
            return out;
        }
        Value::Object(m) => m,
        _ => return out,
    };
    for (k, v) in s {
        match k.as_str() {
            "type" => {
                let types: Vec<String> = match v {
                    Value::String(t) => vec![t.clone()],
                    Value::Array(a) => a.iter().map(py::str_of).collect(),
                    _ => vec![],
                };
                if !types.iter().any(|t| is_type(instance, t)) {
                    let reprs = types
                        .iter()
                        .map(|t| py::str_repr(t))
                        .collect::<Vec<_>>()
                        .join(", ");
                    out.push(err(
                        format!("{} is not of type {reprs}", repr(instance)),
                        k,
                        schema,
                        instance,
                    ));
                }
            }
            "enum" => {
                if let Value::Array(enums) = v
                    && enums.iter().all(|e| !equal(e, instance))
                {
                    out.push(err(
                        format!("{} is not one of {}", repr(instance), repr(v)),
                        k,
                        schema,
                        instance,
                    ));
                }
            }
            "const" => {
                if !equal(v, instance) {
                    out.push(err(
                        format!("{} was expected", repr(v)),
                        k,
                        schema,
                        instance,
                    ));
                }
            }
            "required" => {
                if let (Value::Object(o), Value::Array(req)) = (instance, v) {
                    for p in req {
                        if !o.contains_key(&py::str_of(p)) {
                            out.push(err(
                                format!("{} is a required property", repr(p)),
                                k,
                                schema,
                                instance,
                            ));
                        }
                    }
                }
            }
            "properties" => {
                if let (Value::Object(o), Value::Object(props)) = (instance, v) {
                    for (p, sub) in props {
                        if let Some(iv) = o.get(p) {
                            out.extend(descend(iv, sub, Some(Value::String(p.clone()))));
                        }
                    }
                }
            }
            "patternProperties" => {
                if let (Value::Object(o), Value::Object(pats)) = (instance, v) {
                    for (pat, sub) in pats {
                        if let Ok(re) = fancy_regex::Regex::new(pat) {
                            for (p, iv) in o {
                                if re.is_match(p).unwrap_or(false) {
                                    out.extend(descend(iv, sub, Some(Value::String(p.clone()))));
                                }
                            }
                        }
                    }
                }
            }
            "additionalProperties" => {
                if let Value::Object(o) = instance {
                    let props = s.get("properties").and_then(Value::as_object);
                    let pats: Vec<fancy_regex::Regex> = s
                        .get("patternProperties")
                        .and_then(Value::as_object)
                        .map(|m| {
                            m.keys()
                                .filter_map(|p| fancy_regex::Regex::new(p).ok())
                                .collect()
                        })
                        .unwrap_or_default();
                    let extras: Vec<&String> = o
                        .keys()
                        .filter(|p| {
                            !props.is_some_and(|m| m.contains_key(*p))
                                && !pats.iter().any(|r| r.is_match(p).unwrap_or(false))
                        })
                        .collect();
                    if v.is_object() {
                        for e in &extras {
                            out.extend(descend(
                                &o[e.as_str()],
                                v,
                                Some(Value::String((*e).clone())),
                            ));
                        }
                    } else if !py::truthy(v) && !extras.is_empty() {
                        let mut sorted = extras.clone();
                        sorted.sort();
                        let joined = sorted
                            .iter()
                            .map(|e| py::str_repr(e))
                            .collect::<Vec<_>>()
                            .join(", ");
                        if let Some(pp) = s.get("patternProperties").and_then(Value::as_object) {
                            let verb = if extras.len() == 1 { "does" } else { "do" };
                            let mut pk: Vec<&String> = pp.keys().collect();
                            pk.sort();
                            let patterns = pk
                                .iter()
                                .map(|p| py::str_repr(p))
                                .collect::<Vec<_>>()
                                .join(", ");
                            out.push(err(
                                format!("{joined} {verb} not match any of the regexes: {patterns}"),
                                k,
                                schema,
                                instance,
                            ));
                        } else {
                            let verb = if extras.len() == 1 { "was" } else { "were" };
                            out.push(err(format!("Additional properties are not allowed ({joined} {verb} unexpected)"), k, schema, instance));
                        }
                    }
                }
            }
            "items" => {
                if let Value::Array(a) = instance {
                    let prefix = s
                        .get("prefixItems")
                        .and_then(Value::as_array)
                        .map(|p| p.len())
                        .unwrap_or(0);
                    if *v == Value::Bool(false) && a.len() > prefix {
                        let rest = Value::Array(a[prefix..].to_vec());
                        let item = if prefix == 1 { "item" } else { "items" };
                        out.push(err(
                            format!(
                                "Expected at most {prefix} {item} but found {} extra: {}",
                                a.len() - prefix,
                                repr(&rest)
                            ),
                            k,
                            schema,
                            instance,
                        ));
                    } else {
                        for (i, it) in a.iter().enumerate().skip(prefix) {
                            out.extend(descend(it, v, Some(Value::from(i))));
                        }
                    }
                }
            }
            "prefixItems" => {
                if let (Value::Array(a), Value::Array(ps)) = (instance, v) {
                    for (i, (it, sub)) in a.iter().zip(ps).enumerate() {
                        out.extend(descend(it, sub, Some(Value::from(i))));
                    }
                }
            }
            "minItems" | "maxItems" => {
                if let Value::Array(a) = instance {
                    let n = num(v);
                    if k == "minItems" && (a.len() as f64) < n {
                        let m = if n == 1.0 {
                            "should be non-empty"
                        } else {
                            "is too short"
                        };
                        out.push(err(format!("{} {m}", repr(instance)), k, schema, instance));
                    }
                    if k == "maxItems" && (a.len() as f64) > n {
                        let m = if n == 0.0 {
                            "is expected to be empty"
                        } else {
                            "is too long"
                        };
                        out.push(err(format!("{} {m}", repr(instance)), k, schema, instance));
                    }
                }
            }
            "uniqueItems" => {
                if let Value::Array(a) = instance
                    && py::truthy(v)
                    && a.iter()
                        .enumerate()
                        .any(|(i, x)| a[i + 1..].iter().any(|y| equal(x, y)))
                {
                    out.push(err(
                        format!("{} has non-unique elements", repr(instance)),
                        k,
                        schema,
                        instance,
                    ));
                }
            }
            "minLength" | "maxLength" => {
                if let Value::String(st) = instance {
                    let n = num(v);
                    let len = st.chars().count() as f64;
                    if k == "minLength" && len < n {
                        let m = if n == 1.0 {
                            "should be non-empty"
                        } else {
                            "is too short"
                        };
                        out.push(err(format!("{} {m}", repr(instance)), k, schema, instance));
                    }
                    if k == "maxLength" && len > n {
                        let m = if n == 0.0 {
                            "is expected to be empty"
                        } else {
                            "is too long"
                        };
                        out.push(err(format!("{} {m}", repr(instance)), k, schema, instance));
                    }
                }
            }
            "pattern" => {
                if let (Value::String(st), Value::String(p)) = (instance, v)
                    && let Ok(re) = fancy_regex::Regex::new(p)
                    && !re.is_match(st).unwrap_or(false)
                {
                    out.push(err(
                        format!("{} does not match {}", repr(instance), py::str_repr(p)),
                        k,
                        schema,
                        instance,
                    ));
                }
            }
            "minimum" | "maximum" | "exclusiveMinimum" | "exclusiveMaximum" => {
                if instance.is_number() {
                    let x = num(instance);
                    let n = num(v);
                    let (bad, msg) = match k.as_str() {
                        "minimum" => (
                            x < n,
                            format!("{} is less than the minimum of {}", repr(instance), repr(v)),
                        ),
                        "maximum" => (
                            x > n,
                            format!(
                                "{} is greater than the maximum of {}",
                                repr(instance),
                                repr(v)
                            ),
                        ),
                        "exclusiveMinimum" => (
                            x <= n,
                            format!(
                                "{} is less than or equal to the minimum of {}",
                                repr(instance),
                                repr(v)
                            ),
                        ),
                        _ => (
                            x >= n,
                            format!(
                                "{} is greater than or equal to the maximum of {}",
                                repr(instance),
                                repr(v)
                            ),
                        ),
                    };
                    if bad {
                        out.push(err(msg, k, schema, instance));
                    }
                }
            }
            "multipleOf" => {
                if instance.is_number() {
                    let x = num(instance);
                    let d = num(v);
                    let bad = if v.is_f64() || instance.is_f64() {
                        let q = x / d;
                        q.is_finite() && q != q.trunc()
                    } else {
                        d != 0.0 && (x % d) != 0.0
                    };
                    if bad {
                        out.push(err(
                            format!("{} is not a multiple of {}", repr(instance), repr(v)),
                            k,
                            schema,
                            instance,
                        ));
                    }
                }
            }
            "minProperties" | "maxProperties" => {
                if let Value::Object(o) = instance {
                    let n = num(v);
                    if k == "minProperties" && (o.len() as f64) < n {
                        let m = if n == 1.0 {
                            "should be non-empty"
                        } else {
                            "does not have enough properties"
                        };
                        out.push(err(format!("{} {m}", repr(instance)), k, schema, instance));
                    }
                    if k == "maxProperties" && (o.len() as f64) > n {
                        let m = if n == 0.0 {
                            "is expected to be empty"
                        } else {
                            "has too many properties"
                        };
                        out.push(err(format!("{} {m}", repr(instance)), k, schema, instance));
                    }
                }
            }
            "allOf" => {
                if let Value::Array(subs) = v {
                    for sub in subs {
                        out.extend(descend(instance, sub, None));
                    }
                }
            }
            "anyOf" | "oneOf" => {
                if let Value::Array(subs) = v {
                    let mut all = Vec::new();
                    let mut ok = 0;
                    for sub in subs {
                        let e = descend(instance, sub, None);
                        if e.is_empty() {
                            ok += 1;
                        }
                        all.extend(e);
                    }
                    if ok == 0 {
                        let mut e = err(
                            format!(
                                "{} is not valid under any of the given schemas",
                                repr(instance)
                            ),
                            k,
                            schema,
                            instance,
                        );
                        e.context = all;
                        out.push(e);
                    } else if k == "oneOf" && ok > 1 {
                        let valid: Vec<String> = subs
                            .iter()
                            .filter(|s| iter_errors(instance, s).is_empty())
                            .take(2)
                            .map(repr)
                            .collect();
                        out.push(err(
                            format!(
                                "{} is valid under each of {}",
                                repr(instance),
                                valid.join(", ")
                            ),
                            k,
                            schema,
                            instance,
                        ));
                    }
                }
            }
            "not" => {
                if iter_errors(instance, v).is_empty() {
                    out.push(err(
                        format!("{} should not be valid under {}", repr(instance), repr(v)),
                        k,
                        schema,
                        instance,
                    ));
                }
            }
            "contains" => {
                if let Value::Array(a) = instance
                    && !a.iter().any(|it| iter_errors(it, v).is_empty())
                {
                    out.push(err(
                        format!(
                            "{} does not contain items matching the given schema",
                            repr(instance)
                        ),
                        k,
                        schema,
                        instance,
                    ));
                }
            }
            "if" => {
                if iter_errors(instance, v).is_empty() {
                    if let Some(t) = s.get("then") {
                        out.extend(descend(instance, t, None));
                    }
                } else if let Some(e) = s.get("else") {
                    out.extend(descend(instance, e, None));
                }
            }
            _ => {}
        }
    }
    out
}

fn matches_type(e: &VError) -> bool {
    match e.schema.get("type") {
        Some(Value::String(t)) => is_type(&e.instance, t),
        Some(Value::Array(ts)) => ts.iter().any(|t| is_type(&e.instance, &py::str_of(t))),
        _ => false,
    }
}

/// `relevance` key as a comparable tuple. The path compares element-wise as Python lists do.
fn relevance(e: &VError) -> (i64, Vec<Value>, bool, bool, bool) {
    (
        -(e.path.len() as i64),
        e.path.clone(),
        !matches!(e.validator.as_str(), "anyOf" | "oneOf"),
        false,
        !matches_type(e),
    )
}

fn cmp_path(a: &[Value], b: &[Value]) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    for (x, y) in a.iter().zip(b) {
        let o = match (x, y) {
            (Value::Number(p), Value::Number(q)) => p
                .as_f64()
                .partial_cmp(&q.as_f64())
                .unwrap_or(Ordering::Equal),
            (Value::String(p), Value::String(q)) => p.cmp(q),
            _ => Ordering::Equal,
        };
        if o != Ordering::Equal {
            return o;
        }
    }
    a.len().cmp(&b.len())
}

fn cmp_rel(a: &VError, b: &VError) -> std::cmp::Ordering {
    let (ra, rb) = (relevance(a), relevance(b));
    ra.0.cmp(&rb.0)
        .then_with(|| cmp_path(&ra.1, &rb.1))
        .then(ra.2.cmp(&rb.2))
        .then(ra.3.cmp(&rb.3))
        .then(ra.4.cmp(&rb.4))
}

/// `best_match(errors)`.
pub fn best_match(errors: Vec<VError>) -> Option<VError> {
    let mut best: Option<VError> = None;
    for e in errors {
        // max() keeps the first of equal maxima
        if best
            .as_ref()
            .is_none_or(|b| cmp_rel(&e, b) == std::cmp::Ordering::Greater)
        {
            best = Some(e);
        }
    }
    let mut best = best?;
    while !best.context.is_empty() {
        let mut ctx = best.context.clone();
        ctx.sort_by(cmp_rel); // stable, as heapq.nsmallest is for ties
        if ctx.len() >= 2 && cmp_rel(&ctx[0], &ctx[1]) == std::cmp::Ordering::Equal {
            return Some(best);
        }
        let mut first = ctx.remove(0);
        let mut path = best.path.clone();
        path.extend(first.path);
        first.path = path;
        best = first;
    }
    Some(best)
}

/// `jsonschema.validate(data, schema)`: Err(SchemaError text) for a bad schema,
/// Ok(Some(best error)) when the data does not match, Ok(None) when it does.
pub fn validate(data: &Value, schema: &Value) -> Result<Option<VError>, String> {
    if let Some(msg) = check_schema(schema, &mut Vec::new()) {
        return Err(msg);
    }
    Ok(best_match(iter_errors(data, schema)))
}

const TYPE_META: &str = "{'anyOf': [{'$ref': '#/$defs/simpleTypes'},\n               {'type': 'array',\n                'items': {'$ref': '#/$defs/simpleTypes'},\n                'minItems': 1,\n                'uniqueItems': True}]}";

fn schema_index(path: &[String]) -> String {
    let mut s = String::from("schema");
    for p in path {
        s.push_str(&format!("[{}]", py::str_repr(p)));
    }
    s
}

/// The metaschema checks that schemas written by people get wrong: `type` names and the shapes of
/// `required`, `properties` and `enum`.
fn check_schema(schema: &Value, path: &mut Vec<String>) -> Option<String> {
    let Value::Object(m) = schema else {
        if schema.is_boolean() {
            return None;
        }
        return Some(format!(
            "{} is not of type 'object', 'boolean'\n\nFailed validating 'type' in metaschema:\n    ...\n\nOn {}:\n    {}",
            repr(schema),
            schema_index(path),
            repr(schema)
        ));
    };
    for (k, v) in m {
        if k == "type" {
            let ok = match v {
                Value::String(t) => SIMPLE_TYPES.contains(&t.as_str()),
                Value::Array(a) => {
                    !a.is_empty()
                        && a.iter()
                            .all(|t| t.as_str().is_some_and(|t| SIMPLE_TYPES.contains(&t)))
                }
                _ => false,
            };
            if !ok {
                path.push("type".into());
                let msg = format!(
                    "{} is not valid under any of the given schemas\n\nFailed validating 'anyOf' in metaschema['allOf'][3]['properties']['type']:\n    {TYPE_META}\n\nOn {}:\n    {}",
                    repr(v),
                    schema_index(path),
                    repr(v)
                );
                path.pop();
                return Some(msg);
            }
        }
    }
    for (k, v) in m {
        match k.as_str() {
            "properties" | "patternProperties" | "$defs" | "definitions" => {
                if let Value::Object(props) = v {
                    for (p, sub) in props {
                        path.push(k.clone());
                        path.push(p.clone());
                        let r = check_schema(sub, path);
                        path.pop();
                        path.pop();
                        if r.is_some() {
                            return r;
                        }
                    }
                }
            }
            "items" | "additionalProperties" | "not" | "contains" | "if" | "then" | "else" => {
                if v.is_object() {
                    path.push(k.clone());
                    let r = check_schema(v, path);
                    path.pop();
                    if r.is_some() {
                        return r;
                    }
                }
            }
            "allOf" | "anyOf" | "oneOf" | "prefixItems" => {
                if let Value::Array(a) = v {
                    for (i, sub) in a.iter().enumerate() {
                        path.push(k.clone());
                        path.push(i.to_string());
                        let r = check_schema(sub, path);
                        path.pop();
                        path.pop();
                        if r.is_some() {
                            return r;
                        }
                    }
                }
            }
            _ => {}
        }
    }
    None
}

/// `list(e.path)` as Python prints it.
pub fn path_repr(path: &[Value]) -> String {
    format!("[{}]", path.iter().map(repr).collect::<Vec<_>>().join(", "))
}
