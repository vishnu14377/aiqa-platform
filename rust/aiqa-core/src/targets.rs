//! Adapters for the AI application under test.
//!
//! type: http   - any HTTP endpoint. format "openai_chat" for OpenAI-style /chat/completions,
//!                or "custom" with a JSON body template and a response path.
//! type: python - a Python function `module:function` taking a list of chat messages and returning
//!                a string or {"text": ..., "tool_calls": [...]}. Rust cannot import Python, so a
//!                small Python helper process runs the function (python3, or AIQA_PYTHON).

use crate::auth::{Auth, build_auth};
use crate::error::{Error, Result, read_text};
use crate::http::{RateLimiter, call_with_auth, headers_of};
use crate::py;
use serde_json::{Map, Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::Mutex;
use std::time::Instant;

#[derive(Clone, Debug, Default)]
pub struct TargetResponse {
    pub text: String,
    pub tool_calls: Vec<Value>,
    pub latency_ms: f64,
    pub error: Option<String>,
    pub usage: Option<Value>,
}

impl TargetResponse {
    pub fn text(text: impl Into<String>) -> TargetResponse {
        TargetResponse {
            text: text.into(),
            ..Default::default()
        }
    }

    pub fn to_dict(&self) -> Value {
        let mut d = json!({"text": self.text, "tool_calls": self.tool_calls,
                           "latency_ms": py::fround(self.latency_ms, 1),
                           "error": self.error});
        if let Some(u) = &self.usage
            && py::truthy(u)
        {
            d["usage"] = u.clone();
        }
        d
    }
}

/// `get_path`: dotted path lookup with list indices, `choices.0.message.content`.
pub fn get_path<'a>(obj: &'a Value, path: Option<&str>) -> Option<&'a Value> {
    let Some(path) = path.filter(|p| !p.is_empty()) else {
        return Some(obj);
    };
    let mut cur = obj;
    for part in path.split('.') {
        match cur {
            Value::Null => return None,
            Value::Array(a) => {
                let i: i64 = py_int(part)?;
                let idx = if i < 0 { a.len() as i64 + i } else { i };
                cur = a.get(usize::try_from(idx).ok()?)?;
            }
            Value::Object(m) => cur = m.get(part).unwrap_or(&Value::Null),
            _ => return None,
        }
    }
    if cur.is_null() { None } else { Some(cur) }
}

/// `int(s)` for an index: digits with an optional sign and surrounding whitespace.
fn py_int(s: &str) -> Option<i64> {
    let t = py::strip(s).replace('_', "");
    if t.is_empty() {
        return None;
    }
    t.parse().ok()
}

fn render(template: &Value, messages: &[Value], extra: &Map<String, Value>) -> Value {
    let last_user = messages
        .iter()
        .rev()
        .find(|m| m.get("role").and_then(Value::as_str) == Some("user"))
        .map(|m| py::str_of(py::get(m, "content")))
        .unwrap_or_default();
    fn walk(
        node: &Value,
        messages: &[Value],
        last_user: &str,
        extra: &Map<String, Value>,
    ) -> Value {
        match node {
            Value::String(s) => {
                if s == "{{messages}}" {
                    return Value::Array(messages.to_vec());
                }
                if s == "{{history}}" {
                    return Value::Array(messages[..messages.len().saturating_sub(1)].to_vec());
                }
                let mut out = s.replace("{{input}}", last_user);
                for (k, v) in extra {
                    out = out.replace(&format!("{{{{{k}}}}}"), &py::str_of(v));
                }
                Value::String(out)
            }
            Value::Object(m) => Value::Object(
                m.iter()
                    .map(|(k, v)| (k.clone(), walk(v, messages, last_user, extra)))
                    .collect(),
            ),
            Value::Array(a) => Value::Array(
                a.iter()
                    .map(|v| walk(v, messages, last_user, extra))
                    .collect(),
            ),
            other => other.clone(),
        }
    }
    walk(template, messages, &last_user, extra)
}

/// `_usage`: token counts from an OpenAI-style or Anthropic-style `usage`.
pub fn usage_of(raw: Option<&Value>) -> Option<Value> {
    let raw = raw?.as_object()?;
    // raw.get("prompt_tokens", raw.get("input_tokens")): a present key wins even when it is None
    let pick = |a: &str, b: &str| -> Value {
        match raw.get(a) {
            Some(v) => v.clone(),
            None => raw.get(b).cloned().unwrap_or(Value::Null),
        }
    };
    let i = pick("prompt_tokens", "input_tokens");
    let o = pick("completion_tokens", "output_tokens");
    if i.is_null() && o.is_null() {
        return None;
    }
    let as_int = |v: &Value| -> i64 {
        if !py::truthy(v) {
            return 0;
        }
        match v {
            Value::Number(n) => n
                .as_i64()
                .unwrap_or_else(|| n.as_f64().unwrap_or(0.0).trunc() as i64),
            Value::Bool(b) => *b as i64,
            Value::String(s) => py::strip(s).parse().unwrap_or(0),
            _ => 0,
        }
    };
    Some(json!({"input_tokens": as_int(&i), "output_tokens": as_int(&o)}))
}

/// `_normalize_tool_calls`.
pub fn normalize_tool_calls(raw: Option<&Value>) -> Vec<Value> {
    let mut calls = Vec::new();
    let items = match raw {
        Some(Value::Array(a)) => a.clone(),
        Some(v) if !py::truthy(v) => vec![],
        Some(Value::Object(m)) => m.keys().map(|k| Value::String(k.clone())).collect(),
        Some(Value::String(s)) => s.chars().map(|c| Value::String(c.to_string())).collect(),
        _ => vec![],
    };
    for c in items {
        let Value::Object(cm) = &c else { continue };
        let fn_ = cm.get("function").cloned().unwrap_or_else(|| c.clone());
        let args = match fn_.get("arguments") {
            Some(a) => a.clone(),
            None => fn_.get("args").cloned().unwrap_or_else(|| json!({})),
        };
        let args = match args {
            Value::String(s) => match serde_json::from_str::<Value>(&s) {
                Ok(v) => v,
                Err(_) => json!({"_raw": s}),
            },
            other => other,
        };
        let args = if py::truthy(&args) { args } else { json!({}) };
        calls.push(json!({"name": py::get(&fn_, "name"), "arguments": args}));
    }
    calls
}

pub enum Target {
    Http(Box<HttpTarget>),
    Python(PythonTarget),
}

impl Target {
    pub fn call(&self, messages: &[Value]) -> TargetResponse {
        match self {
            Target::Http(t) => t.call(messages, &Map::new()),
            Target::Python(t) => t.call(messages),
        }
    }
}

pub struct HttpTarget {
    pub url: String,
    headers: Vec<(String, String)>,
    auth: Auth,
    limiter: RateLimiter,
    format: String,
    model: Value,
    timeout: f64,
    retries: u32,
    extra_body: Value,
    body_template: Value,
    response_path: Value,
    tool_calls_path: Value,
    usage_path: Value,
    system_prompt: Value,
}

impl HttpTarget {
    pub fn new(spec: &Value, root: &Path) -> Result<HttpTarget> {
        let url = spec.get("url").ok_or_else(|| Error::key("url"))?;
        let sp = if let Some(f) = spec.get("system_prompt_file").filter(|v| py::truthy(v)) {
            Value::String(read_text(&crate::config::pypath(
                &root.join(py::str_of(f)),
            ))?)
        } else {
            py::get(spec, "system_prompt").clone()
        };
        let t = HttpTarget {
            url: py::str_of(url),
            headers: headers_of(py::get(spec, "headers")),
            auth: build_auth(py::get(spec, "auth"))?,
            limiter: RateLimiter::from_value(py::get(spec, "rate_limit_rpm")),
            format: spec
                .get("format")
                .map(py::str_of)
                .unwrap_or_else(|| "openai_chat".into()),
            model: py::get(spec, "model").clone(),
            timeout: spec.get("timeout_s").and_then(py::as_f64).unwrap_or(60.0),
            retries: spec
                .get("retries")
                .and_then(py::as_f64)
                .map(|x| x.max(0.0) as u32)
                .unwrap_or(2),
            extra_body: spec.get("extra_body").cloned().unwrap_or_else(|| json!({})),
            body_template: py::get(spec, "body").clone(),
            response_path: py::get(spec, "response_path").clone(),
            tool_calls_path: py::get(spec, "tool_calls_path").clone(),
            usage_path: spec
                .get("usage_path")
                .cloned()
                .unwrap_or_else(|| json!("usage")),
            system_prompt: sp,
        };
        if t.format == "custom" && (t.body_template.is_null() || !py::truthy(&t.response_path)) {
            return Err(Error::Value(
                "custom http target needs `body` and `response_path`".into(),
            ));
        }
        Ok(t)
    }

    pub fn call(&self, messages: &[Value], extra: &Map<String, Value>) -> TargetResponse {
        let mut msgs = messages.to_vec();
        let body = if self.format == "openai_chat" {
            if py::truthy(&self.system_prompt)
                && !msgs
                    .iter()
                    .any(|m| m.get("role").and_then(Value::as_str) == Some("system"))
            {
                msgs.insert(0, json!({"role": "system", "content": self.system_prompt}));
            }
            let mut b = Map::new();
            b.insert("messages".into(), Value::Array(msgs));
            if let Some(eb) = self.extra_body.as_object() {
                for (k, v) in eb {
                    b.insert(k.clone(), v.clone());
                }
            }
            if py::truthy(&self.model) {
                b.insert("model".into(), self.model.clone());
            }
            Value::Object(b)
        } else {
            render(&self.body_template, &msgs, extra)
        };
        let t0 = Instant::now();
        let resp = match call_with_auth(
            "POST",
            &self.url,
            Some(&body),
            &self.headers,
            Some(&self.auth),
            Some(&self.limiter),
            self.timeout,
            self.retries,
        ) {
            Ok(r) => r,
            Err(e) => {
                return TargetResponse {
                    error: Some(e.to_string()),
                    latency_ms: ms(t0),
                    ..Default::default()
                };
            }
        };
        let latency = ms(t0);
        if self.format == "openai_chat" {
            let msg = get_path(&resp, Some("choices.0.message"))
                .filter(|v| py::truthy(v))
                .cloned()
                .unwrap_or(json!({}));
            let content = msg
                .get("content")
                .filter(|v| py::truthy(v))
                .map(py::str_of)
                .unwrap_or_default();
            if !msg.is_object() {
                return TargetResponse {
                    error: Some(format!(
                        "'{}' object has no attribute 'get'",
                        crate::dataset::type_name(&msg)
                    )),
                    latency_ms: latency,
                    ..Default::default()
                };
            }
            return TargetResponse {
                text: content,
                tool_calls: normalize_tool_calls(msg.get("tool_calls")),
                latency_ms: latency,
                error: None,
                usage: usage_of(get_path(&resp, Some("usage"))),
            };
        }
        let rp = py::str_of(&self.response_path);
        let Some(text) = get_path(&resp, Some(&rp)) else {
            return TargetResponse {
                error: Some(format!("response_path '{rp}' not found in response")),
                latency_ms: latency,
                ..Default::default()
            };
        };
        let text = match text {
            Value::String(s) => s.clone(),
            other => py::dumps(other),
        };
        let tcp = self.tool_calls_path.as_str().filter(|s| !s.is_empty());
        let tool_raw = if tcp.is_none() {
            Some(&resp)
        } else {
            get_path(&resp, tcp)
        };
        let up = self.usage_path.as_str().filter(|s| !s.is_empty());
        let usage_raw = if up.is_none() {
            Some(&resp)
        } else {
            get_path(&resp, up)
        };
        TargetResponse {
            text,
            tool_calls: normalize_tool_calls(tool_raw),
            latency_ms: latency,
            error: None,
            usage: usage_of(usage_raw),
        }
    }
}

fn ms(t0: Instant) -> f64 {
    t0.elapsed().as_secs_f64() * 1000.0
}

/// A Python-function target, run by a helper process that imports the function once.
pub struct PythonTarget {
    proc: Mutex<(Child, ChildStdin, BufReader<ChildStdout>)>,
}

const HELPER: &str = r#"
import importlib, json, sys
root, spec = sys.argv[1], sys.argv[2]
mod_name, _, fn_name = spec.partition(":")
if root not in sys.path:
    sys.path.insert(0, root)
try:
    fn = getattr(importlib.import_module(mod_name), fn_name)
except BaseException as e:
    print(json.dumps({"fatal": type(e).__name__, "message": str(e)}), flush=True)
    sys.exit(0)
print(json.dumps({"ready": True}), flush=True)
for line in sys.stdin:
    messages = json.loads(line)
    try:
        out = fn(messages)
    except Exception as e:
        print(json.dumps({"error": f"{type(e).__name__}: {e}"}), flush=True)
        continue
    if isinstance(out, dict):
        print(json.dumps({"dict": out}, default=str), flush=True)
    else:
        print(json.dumps({"str": str(out)}), flush=True)
"#;

impl PythonTarget {
    pub fn new(spec: &Value, root: &Path) -> Result<PythonTarget> {
        let f = spec.get("function").ok_or_else(|| Error::key("function"))?;
        let python = std::env::var("AIQA_PYTHON").unwrap_or_else(|_| "python3".into());
        let mut child = Command::new(&python)
            .args(["-c", HELPER, &root.to_string_lossy(), &py::str_of(f)])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| {
                Error::Other(
                    "FileNotFoundError".into(),
                    format!("python target needs {python}: {e}"),
                )
            })?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| Error::Other("OSError".into(), "no stdin".into()))?;
        let mut stdout = BufReader::new(
            child
                .stdout
                .take()
                .ok_or_else(|| Error::Other("OSError".into(), "no stdout".into()))?,
        );
        let mut line = String::new();
        stdout
            .read_line(&mut line)
            .map_err(|e| Error::Other("OSError".into(), e.to_string()))?;
        let hello: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
        if let Some(kind) = hello.get("fatal") {
            let kind = py::str_of(kind);
            let msg = py::str_of(py::get(&hello, "message"));
            return Err(match kind.as_str() {
                "ModuleNotFoundError" | "ImportError" => Error::Other(kind, msg),
                "AttributeError" => Error::Other(kind, msg),
                "ValueError" => Error::Value(msg),
                "FileNotFoundError" => Error::FileNotFound(msg),
                _ => Error::Other(kind, msg),
            });
        }
        Ok(PythonTarget {
            proc: Mutex::new((child, stdin, stdout)),
        })
    }

    pub fn call(&self, messages: &[Value]) -> TargetResponse {
        let t0 = Instant::now();
        let reply = {
            let mut g = self.proc.lock().unwrap_or_else(|p| p.into_inner());
            let (_, stdin, stdout) = &mut *g;
            let mut line = String::new();
            let sent = writeln!(stdin, "{}", py::dumps(&Value::Array(messages.to_vec())))
                .and_then(|_| stdin.flush());
            match sent.and_then(|_| stdout.read_line(&mut line)) {
                Ok(n) if n > 0 => serde_json::from_str::<Value>(&line).unwrap_or(Value::Null),
                _ => json!({"error": "BrokenPipeError: python target process exited"}),
            }
        };
        let latency = ms(t0);
        if let Some(e) = reply.get("error") {
            return TargetResponse {
                error: Some(py::str_of(e)),
                latency_ms: latency,
                ..Default::default()
            };
        }
        if let Some(out) = reply.get("dict") {
            let text = match out.get("text") {
                Some(v) => py::str_of(v),
                None => String::new(),
            };
            return TargetResponse {
                text,
                tool_calls: normalize_tool_calls(out.get("tool_calls")),
                latency_ms: latency,
                error: None,
                usage: usage_of(out.get("usage")),
            };
        }
        TargetResponse {
            text: py::str_of(py::get(&reply, "str")),
            latency_ms: latency,
            ..Default::default()
        }
    }
}

impl Drop for PythonTarget {
    fn drop(&mut self) {
        let mut g = self.proc.lock().unwrap_or_else(|p| p.into_inner());
        let _ = g.0.kill();
        let _ = g.0.wait();
    }
}

/// `build_target(spec, root)`.
pub fn build_target(spec: &Value, root: &Path) -> Result<Target> {
    let kind = spec
        .get("type")
        .map(py::str_of)
        .unwrap_or_else(|| "http".into());
    match kind.as_str() {
        "http" => Ok(Target::Http(Box::new(HttpTarget::new(spec, root)?))),
        "python" => Ok(Target::Python(PythonTarget::new(spec, root)?)),
        other => Err(Error::Value(format!("unknown target type: {other}"))),
    }
}
