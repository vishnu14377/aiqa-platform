//! The model clients used by the judge, the test generator, the attacker and the QA agent:
//! any OpenAI-compatible `/chat/completions` endpoint, or Claude through the Messages API.

use crate::auth::{Auth, build_auth};
use crate::error::{Error, Result};
use crate::http::{RateLimiter, call_with_auth, headers_of};
use crate::{cost, py, pyre};
use serde_json::{Map, Value, json};
use std::sync::LazyLock;
use std::time::Duration;

pub struct OpenAiClient {
    pub base_url: String,
    pub model: String,
    api_key: String,
    timeout_s: f64,
    temperature: Value,
    json_mode: bool,
    extra_headers: Vec<(String, String)>,
    max_retries: u32,
    auth: Auth,
    limiter: RateLimiter,
}

pub struct AnthropicClient {
    pub model: String,
    pub effort: Option<String>,
    api_key: String,
    base_url: String,
    max_tokens: Value,
    timeout_s: f64,
    max_retries: u32,
    limiter: RateLimiter,
}

pub enum LlmClient {
    OpenAi(OpenAiClient),
    Anthropic(AnthropicClient),
}

fn llm_err(e: impl std::fmt::Display) -> Error {
    Error::Llm(e.to_string())
}

impl LlmClient {
    pub fn model(&self) -> &str {
        match self {
            LlmClient::OpenAi(c) => &c.model,
            LlmClient::Anthropic(c) => &c.model,
        }
    }

    pub fn effort(&self) -> Option<&str> {
        match self {
            LlmClient::OpenAi(_) => None,
            LlmClient::Anthropic(c) => c.effort.as_deref(),
        }
    }

    pub fn supports_prompt_cache(&self) -> bool {
        matches!(self, LlmClient::Anthropic(_))
    }

    /// `chat(messages, temperature)` returning the reply text.
    pub fn chat(
        &self,
        messages: &[Value],
        temperature: Option<f64>,
        json_mode: bool,
        schema: Option<&Value>,
    ) -> Result<String> {
        match self {
            LlmClient::OpenAi(c) => c.chat(messages, temperature, json_mode),
            LlmClient::Anthropic(c) => c.chat(messages, schema),
        }
    }

    /// `chat_json(messages, temperature, schema)`.
    pub fn chat_json(
        &self,
        messages: &[Value],
        temperature: Option<f64>,
        schema: Option<&Value>,
    ) -> Result<Map<String, Value>> {
        match self {
            LlmClient::OpenAi(c) => c.chat_json(messages, temperature),
            LlmClient::Anthropic(c) => c.chat_json(messages, schema),
        }
    }
}

impl OpenAiClient {
    pub fn from_config(section: &Value) -> Option<OpenAiClient> {
        if !py::truthy(section)
            || section
                .get("provider")
                .map(py::str_of)
                .as_deref()
                .unwrap_or("openai_compatible")
                == "none"
        {
            return None;
        }
        if !section.get("base_url").is_some_and(py::truthy)
            || !section.get("model").is_some_and(py::truthy)
        {
            return None;
        }
        let base = py::str_of(&section["base_url"]);
        Some(OpenAiClient {
            base_url: base.trim_end_matches('/').to_string(),
            model: py::str_of(&section["model"]),
            api_key: section.get("api_key").map(py::str_of).unwrap_or_default(),
            timeout_s: section
                .get("timeout_s")
                .and_then(py::as_f64)
                .unwrap_or(90.0),
            temperature: section.get("temperature").cloned().unwrap_or(json!(0.0)),
            json_mode: section.get("json_mode").map(py::truthy).unwrap_or(true),
            extra_headers: headers_of(py::get(section, "headers")),
            max_retries: 4,
            auth: build_auth(py::get(section, "auth")).unwrap_or_default(),
            limiter: RateLimiter::from_value(py::get(section, "rate_limit_rpm")),
        })
    }

    pub fn chat(
        &self,
        messages: &[Value],
        temperature: Option<f64>,
        json_mode: bool,
    ) -> Result<String> {
        cost::check().map_err(llm_err)?;
        let mut body = Map::new();
        body.insert("model".into(), json!(self.model));
        body.insert("messages".into(), Value::Array(messages.to_vec()));
        body.insert(
            "temperature".into(),
            temperature
                .map(py::f)
                .unwrap_or_else(|| self.temperature.clone()),
        );
        if json_mode && self.json_mode {
            body.insert("response_format".into(), json!({"type": "json_object"}));
        }
        let mut headers = self.extra_headers.clone();
        if !self.api_key.is_empty() {
            headers.retain(|(k, _)| k != "Authorization");
            headers.push(("Authorization".into(), format!("Bearer {}", self.api_key)));
        }
        let url = format!("{}/chat/completions", self.base_url);
        let resp = call_with_auth(
            "POST",
            &url,
            Some(&Value::Object(body)),
            &headers,
            Some(&self.auth),
            Some(&self.limiter),
            self.timeout_s,
            self.max_retries,
        )
        .map_err(llm_err)?;
        if let Value::Object(r) = &resp
            && let Some(u) = r.get("usage").filter(|u| py::truthy(u))
        {
            let n = |k: &str| u.get(k).and_then(Value::as_i64).unwrap_or(0);
            cost::add(
                &self.model,
                n("prompt_tokens"),
                n("completion_tokens"),
                0,
                0,
            );
        }
        let content = resp
            .get("choices")
            .and_then(|c| c.get(0))
            .and_then(|c| c.get("message"))
            .and_then(|m| m.get("content"));
        match content {
            Some(c) if resp.is_object() => Ok(if py::truthy(c) {
                py::str_of(c)
            } else {
                String::new()
            }),
            _ => Err(Error::Llm(format!(
                "Unexpected LLM response shape: {}",
                py::head(&py::str_of(&resp), 300)
            ))),
        }
    }

    pub fn chat_json(
        &self,
        messages: &[Value],
        temperature: Option<f64>,
    ) -> Result<Map<String, Value>> {
        let mut msgs = messages.to_vec();
        let mut last = String::new();
        for _ in 0..2 {
            last = self.chat(&msgs, temperature, true)?;
            if let Some(p) = parse_json_object(&last) {
                return Ok(p);
            }
            msgs.push(json!({"role": "assistant", "content": last}));
            msgs.push(json!({"role": "user", "content": "That was not valid JSON. Reply with only the JSON object."}));
        }
        Err(Error::Llm(format!(
            "LLM did not return valid JSON: {}",
            py::head(&last, 300)
        )))
    }
}

/// `split_system`: Anthropic takes the system prompt as a top-level field.
pub fn split_system(messages: &[Value]) -> (String, Vec<Value>) {
    let system: Vec<String> = messages
        .iter()
        .filter(|m| m.get("role").and_then(Value::as_str) == Some("system"))
        .map(|m| py::str_of(py::get(m, "content")))
        .collect();
    let rest = messages
        .iter()
        .filter(|m| m.get("role").and_then(Value::as_str) != Some("system"))
        .map(|m| json!({"role": m["role"], "content": m["content"]}))
        .collect();
    (system.join("\n\n"), rest)
}

impl AnthropicClient {
    pub fn from_config(s: &Value) -> Result<AnthropicClient> {
        let model = s.get("model").ok_or_else(|| Error::key("model"))?;
        let api_key = s.get("api_key").map(py::str_of).filter(|k| !k.is_empty());
        let base = s
            .get("anthropic_base_url")
            .filter(|v| py::truthy(v))
            .map(py::str_of);
        Ok(AnthropicClient {
            model: py::str_of(model),
            effort: s.get("effort").filter(|v| py::truthy(v)).map(py::str_of),
            api_key: api_key
                .or_else(|| std::env::var("ANTHROPIC_API_KEY").ok())
                .unwrap_or_default(),
            base_url: base
                .or_else(|| std::env::var("ANTHROPIC_BASE_URL").ok())
                .unwrap_or_else(|| "https://api.anthropic.com".into())
                .trim_end_matches('/')
                .to_string(),
            max_tokens: s.get("max_tokens").cloned().unwrap_or(json!(16000)),
            timeout_s: s.get("timeout_s").and_then(py::as_f64).unwrap_or(120.0),
            max_retries: 4,
            limiter: RateLimiter::from_value(py::get(s, "rate_limit_rpm")),
        })
    }

    /// `messages.create` with budget check, rate limit, usage accounting and typed error mapping.
    /// `Error::Budget` is returned as is (the agent stops on it); the rest are `Error::Llm`.
    pub fn create(&self, mut params: Map<String, Value>) -> Result<Value> {
        cost::check()?;
        self.limiter.wait();
        if let Some(effort) = &self.effort {
            let mut oc = Map::new();
            oc.insert("effort".into(), json!(effort));
            if let Some(Value::Object(existing)) = params.get("output_config") {
                for (k, v) in existing {
                    oc.insert(k.clone(), v.clone());
                }
            }
            params.insert("output_config".into(), Value::Object(oc));
        }
        let mut body = Map::new();
        body.insert("model".into(), json!(self.model));
        body.insert(
            "max_tokens".into(),
            params
                .remove("max_tokens")
                .unwrap_or_else(|| self.max_tokens.clone()),
        );
        for (k, v) in params {
            body.insert(k, v);
        }
        let resp = self.send(&Value::Object(body))?;
        let u = py::get(&resp, "usage");
        let n = |k: &str| u.get(k).and_then(Value::as_i64).unwrap_or(0);
        cost::add(
            &self.model,
            n("input_tokens"),
            n("output_tokens"),
            n("cache_read_input_tokens"),
            n("cache_creation_input_tokens"),
        );
        match resp.get("stop_reason").and_then(Value::as_str) {
            Some("refusal") => {
                let cat = resp
                    .get("stop_details")
                    .filter(|d| py::truthy(d))
                    .map(|d| py::str_of(py::get(d, "category")));
                return Err(Error::Llm(format!(
                    "model declined the request (refusal, category={})",
                    cat.unwrap_or_else(|| "None".into())
                )));
            }
            Some("max_tokens") => {
                return Err(Error::Llm("model hit max_tokens before finishing".into()));
            }
            _ => {}
        }
        Ok(resp)
    }

    /// POST /v1/messages with the SDK's retry policy (4 retries, 0.5s doubling to 8s, retry-after).
    fn send(&self, body: &Value) -> Result<Value> {
        let url = format!("{}/v1/messages", self.base_url);
        let payload = py::dumps(body).into_bytes();
        let headers = vec![
            ("x-api-key".to_string(), self.api_key.clone()),
            ("anthropic-version".to_string(), "2023-06-01".to_string()),
            ("content-type".to_string(), "application/json".to_string()),
            ("accept".to_string(), "application/json".to_string()),
        ];
        let mut retries = 0;
        loop {
            let res = crate::http::send("POST", &url, Some(&payload), &headers, self.timeout_s);
            let (retry, wait_hint, outcome): (bool, Option<f64>, Result<Value>) = match res {
                Ok(r) if r.status < 400 => {
                    return serde_json::from_slice::<Value>(&r.body).map_err(|_| {
                        Error::Llm("cannot reach the Anthropic API: Connection error.".into())
                    });
                }
                Ok(r) => {
                    let h = |n: &str| {
                        r.headers
                            .iter()
                            .find(|(k, _)| k.eq_ignore_ascii_case(n))
                            .map(|(_, v)| v.clone())
                    };
                    let should = match h("x-should-retry").as_deref() {
                        Some("true") => true,
                        Some("false") => false,
                        _ => matches!(r.status, 408 | 409 | 429) || r.status >= 500,
                    };
                    let hint = h("retry-after-ms")
                        .and_then(|v| v.parse::<f64>().ok().map(|x| x / 1000.0))
                        .or_else(|| h("retry-after").and_then(|v| v.parse::<f64>().ok()));
                    let text = String::from_utf8_lossy(&r.body).trim().to_string();
                    let shown = match serde_json::from_str::<Value>(&text) {
                        Ok(v) => py::str_of(&v),
                        Err(_) => text.clone(),
                    };
                    let e = match r.status {
                        401 => Error::Llm(
                            "Anthropic API key rejected (check ANTHROPIC_API_KEY)".into(),
                        ),
                        429 => {
                            Error::Llm("Anthropic rate limit still exceeded after retries".into())
                        }
                        s => Error::Llm(format!(
                            "Anthropic API error {s}: Error code: {s} - {shown}"
                        )),
                    };
                    (should, hint, Err(e))
                }
                Err(crate::http::Transport::Failed(m)) => {
                    let msg = if m == "timed out" {
                        "Request timed out."
                    } else {
                        "Connection error."
                    };
                    (
                        true,
                        None,
                        Err(Error::Llm(format!("cannot reach the Anthropic API: {msg}"))),
                    )
                }
                Err(crate::http::Transport::BadUrl(_)) => (
                    false,
                    None,
                    Err(Error::Llm(
                        "cannot reach the Anthropic API: Connection error.".into(),
                    )),
                ),
            };
            if !retry || retries >= self.max_retries {
                return outcome;
            }
            let wait = match wait_hint {
                Some(w) if w > 0.0 && w <= 60.0 => w,
                _ => {
                    let base = f64::min(0.5 * 2f64.powi(retries as i32), 8.0);
                    base * (1.0 - 0.25 * rand::random::<f64>())
                }
            };
            std::thread::sleep(Duration::from_secs_f64(wait));
            retries += 1;
        }
    }

    pub fn chat(&self, messages: &[Value], schema: Option<&Value>) -> Result<String> {
        let (system, msgs) = split_system(messages);
        let mut params = Map::new();
        params.insert("messages".into(), Value::Array(msgs));
        if !system.is_empty() {
            params.insert("system".into(), json!(system));
        }
        if let Some(s) = schema {
            params.insert(
                "output_config".into(),
                json!({"format": {"type": "json_schema", "schema": s}}),
            );
        }
        let resp = self.create(params).map_err(|e| match e {
            Error::Budget(m) => Error::Llm(m),
            other => other,
        })?;
        Ok(text_of(&resp))
    }

    pub fn chat_json(
        &self,
        messages: &[Value],
        schema: Option<&Value>,
    ) -> Result<Map<String, Value>> {
        let text = self.chat(messages, schema)?;
        let mut parsed = parse_json_object(&text);
        let mut text = text;
        if parsed.is_none() && schema.is_none() {
            let mut msgs = messages.to_vec();
            msgs.push(json!({"role": "assistant", "content": text}));
            msgs.push(json!({"role": "user", "content": "Reply with only the JSON object."}));
            text = self.chat(&msgs, None)?;
            parsed = parse_json_object(&text);
        }
        parsed.ok_or_else(|| {
            Error::Llm(format!(
                "model did not return valid JSON: {}",
                py::head(&text, 200)
            ))
        })
    }
}

/// The text blocks of a Messages API response, joined.
pub fn text_of(resp: &Value) -> String {
    resp.get("content")
        .and_then(Value::as_array)
        .map(|blocks| {
            blocks
                .iter()
                .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
                .map(|b| py::str_of(py::get(b, "text")))
                .collect::<String>()
        })
        .unwrap_or_default()
}

/// `build_llm(section)`.
pub fn build_llm(section: &Value) -> Result<Option<LlmClient>> {
    if !py::truthy(section)
        || section
            .get("provider")
            .map(py::str_of)
            .as_deref()
            .unwrap_or("openai_compatible")
            == "none"
        || !section.get("model").is_some_and(py::truthy)
    {
        return Ok(None);
    }
    if section.get("provider").and_then(Value::as_str) == Some("anthropic") {
        return Ok(Some(LlmClient::Anthropic(AnthropicClient::from_config(
            section,
        )?)));
    }
    Ok(OpenAiClient::from_config(section).map(LlmClient::OpenAi))
}

static FENCE: LazyLock<fancy_regex::Regex> = LazyLock::new(|| {
    pyre::compile(
        r"```(?:json)?\s*(.*?)```",
        pyre::Flags {
            ignore_case: false,
            dotall: true,
        },
    )
    .expect("valid")
});

/// `parse_json_object(text)`: the first JSON object in a reply, fenced or bare.
pub fn parse_json_object(text: &str) -> Option<Map<String, Value>> {
    let mut text = py::strip(text).to_string();
    if let Ok(Some(c)) = FENCE.captures(&text) {
        text = py::strip(c.get(1).map(|m| m.as_str()).unwrap_or("")).to_string();
    }
    if let Some(v) = loads_lenient(&text) {
        return v.as_object().cloned();
    }
    let start = text.find('{');
    let end = text.rfind('}');
    if let (Some(s), Some(e)) = (start, end)
        && e > s
    {
        return loads_lenient(&text[s..=e]).and_then(|v| v.as_object().cloned());
    }
    None
}

/// `json.loads` that succeeds exactly when Python's would.
pub fn loads_lenient(s: &str) -> Option<Value> {
    match serde_json::from_str::<Value>(s) {
        Ok(v) => Some(v),
        Err(_) => {
            if py::python_decode_error(s).is_none() {
                Some(Value::Null) // NaN/Infinity: valid for Python, not a dict either way
            } else {
                None
            }
        }
    }
}
