//! YAML as PyYAML's `safe_load` reads it (YAML 1.1 rules: `yes`/`on` are booleans, `0x1F` and
//! `017` are ints, `1:30` is base 60, `<<` merges), and `safe_dump` for the files aiqa writes.
//!
//! The parser is yaml-rust2's event stream; resolving plain scalars is done here with PyYAML's own
//! resolver patterns, because yaml-rust2 follows YAML 1.2 and would read `on: x` as a string key.

use crate::py;
use regex::Regex;
use serde_json::{Map, Number, Value};
use std::collections::HashMap;
use std::sync::LazyLock;
use yaml_rust2::parser::{Event, MarkedEventReceiver, Parser, Tag};
use yaml_rust2::scanner::{Marker, TScalarStyle};

/// Keys that were not strings in the YAML (`on:`, `1:`) keep Python's view: they do not equal the
/// string spelling. They are stored behind this prefix so `cfg.get("on")` misses them as Python does.
pub const NON_STR_KEY: &str = "\u{0}";

static BOOL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:yes|Yes|YES|no|No|NO|true|True|TRUE|false|False|FALSE|on|On|ON|off|Off|OFF)$")
        .unwrap()
});
static FLOAT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^(?:[-+]?(?:[0-9][0-9_]*)\.[0-9_]*(?:[eE][-+][0-9]+)?|\.[0-9][0-9_]*(?:[eE][-+][0-9]+)?|[-+]?[0-9][0-9_]*(?::[0-5]?[0-9])+\.[0-9_]*|[-+]?\.(?:inf|Inf|INF)|\.(?:nan|NaN|NAN))$",
    )
    .unwrap()
});
static INT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^(?:[-+]?0b[0-1_]+|[-+]?0[0-7_]+|[-+]?(?:0|[1-9][0-9_]*)|[-+]?0x[0-9a-fA-F_]+|[-+]?[1-9][0-9_]*(?::[0-5]?[0-9])+)$",
    )
    .unwrap()
});
static NULL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:~|null|Null|NULL|)$").unwrap());
static TIMESTAMP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]|[0-9][0-9][0-9][0-9]-[0-9][0-9]?-[0-9][0-9]?(?:[Tt]|[ \t]+)[0-9][0-9]?:[0-9][0-9]:[0-9][0-9](?:\.[0-9]*)?(?:[ \t]*(?:Z|[-+][0-9][0-9]?(?::[0-9][0-9])?))?)$").unwrap()
});

fn base60(parts: &str) -> f64 {
    let mut value = 0.0;
    for p in parts.split(':') {
        value = value * 60.0 + p.parse::<f64>().unwrap_or(0.0);
    }
    value
}

fn int_value(text: &str) -> Value {
    let mut s = text.replace('_', "");
    let mut sign = 1i128;
    if let Some(r) = s.strip_prefix('-') {
        sign = -1;
        s = r.to_string();
    } else if let Some(r) = s.strip_prefix('+') {
        s = r.to_string();
    }
    let v: i128 = if s == "0" {
        0
    } else if let Some(b) = s.strip_prefix("0b") {
        i128::from_str_radix(b, 2).unwrap_or(0)
    } else if let Some(x) = s.strip_prefix("0x") {
        i128::from_str_radix(x, 16).unwrap_or(0)
    } else if s.starts_with('0') {
        i128::from_str_radix(&s, 8).unwrap_or(0)
    } else if s.contains(':') {
        base60(&s) as i128
    } else {
        s.parse().unwrap_or(0)
    };
    let v = sign * v;
    if let Ok(i) = i64::try_from(v) {
        Value::from(i)
    } else {
        py::f(v as f64)
    }
}

fn float_value(text: &str) -> Value {
    let s = text.replace('_', "").to_lowercase();
    let (sign, s) = match s.strip_prefix('-') {
        Some(r) => (-1.0, r.to_string()),
        None => (1.0, s.strip_prefix('+').unwrap_or(&s).to_string()),
    };
    if s == ".inf" || s == ".nan" {
        // JSON values cannot hold them; no aiqa setting takes one.
        return Value::String(text.to_string());
    }
    let v = if s.contains(':') {
        base60(&s)
    } else {
        s.parse::<f64>().unwrap_or(0.0)
    };
    py::f(sign * v)
}

/// What a plain scalar means under PyYAML's implicit resolvers.
pub fn resolve_plain(text: &str) -> Value {
    if NULL.is_match(text) {
        return Value::Null;
    }
    if BOOL.is_match(text) {
        return Value::Bool(matches!(
            text,
            "yes" | "Yes" | "YES" | "true" | "True" | "TRUE" | "on" | "On" | "ON"
        ));
    }
    if INT.is_match(text) {
        return int_value(text);
    }
    if FLOAT.is_match(text) {
        return float_value(text);
    }
    if TIMESTAMP.is_match(text) {
        // PyYAML builds a date/datetime; aiqa only ever prints it, which reads as the text.
        return Value::String(text.to_string());
    }
    Value::String(text.to_string())
}

fn tagged(text: &str, tag: &Tag) -> Value {
    let t = format!("{}{}", tag.handle, tag.suffix);
    match t.as_str() {
        "!!str" | "tag:yaml.org,2002:str" => Value::String(text.to_string()),
        "!!int" | "tag:yaml.org,2002:int" => int_value(text),
        "!!float" | "tag:yaml.org,2002:float" => float_value(text),
        "!!bool" | "tag:yaml.org,2002:bool" => resolve_plain(text),
        "!!null" | "tag:yaml.org,2002:null" => Value::Null,
        _ => resolve_plain(text),
    }
}

/// A mapping key as a string: strings as they are, other scalars behind [`NON_STR_KEY`].
fn key_string(k: &Value) -> String {
    match k {
        Value::String(s) => s.clone(),
        other => format!("{NON_STR_KEY}{}", py::str_of(other)),
    }
}

enum Frame {
    Seq(Vec<Value>, usize),
    Map(Vec<(Value, Value, bool)>, Option<(Value, bool)>, usize),
}

#[derive(Default)]
struct Composer {
    stack: Vec<Frame>,
    anchors: HashMap<usize, Value>,
    docs: Vec<Value>,
    error: Option<String>,
}

impl Composer {
    fn push_value(&mut self, v: Value, is_merge_key: bool) {
        match self.stack.last_mut() {
            None => self.docs.push(v),
            Some(Frame::Seq(items, _)) => items.push(v),
            Some(Frame::Map(pairs, pending, _)) => match pending.take() {
                None => *pending = Some((v, is_merge_key)),
                Some((k, merge)) => pairs.push((k, v, merge)),
            },
        }
    }
}

fn build_map(pairs: Vec<(Value, Value, bool)>) -> Value {
    let mut out = Map::new();
    let mut merged: Vec<Map<String, Value>> = Vec::new();
    for (k, v, merge) in pairs {
        if merge {
            match v {
                Value::Object(m) => merged.push(m),
                Value::Array(items) => {
                    for it in items {
                        if let Value::Object(m) = it {
                            merged.push(m);
                        }
                    }
                }
                _ => {}
            }
            continue;
        }
        out.insert(key_string(&k), v);
    }
    if merged.is_empty() {
        return Value::Object(out);
    }
    // merged keys come first, then the mapping's own keys override them
    let mut base = Map::new();
    for m in merged {
        for (k, v) in m {
            base.entry(k).or_insert(v);
        }
    }
    for (k, v) in out {
        base.insert(k, v);
    }
    Value::Object(base)
}

impl MarkedEventReceiver for Composer {
    fn on_event(&mut self, ev: Event, _mark: Marker) {
        match ev {
            Event::Scalar(text, style, anchor, tag) => {
                let plain = matches!(style, TScalarStyle::Plain);
                let v = match (&tag, plain) {
                    (Some(t), _) => tagged(&text, t),
                    (None, true) => resolve_plain(&text),
                    (None, false) => Value::String(text.clone()),
                };
                if anchor > 0 {
                    self.anchors.insert(anchor, v.clone());
                }
                let in_key_slot = matches!(self.stack.last(), Some(Frame::Map(_, None, _)));
                self.push_value(v, in_key_slot && plain && text == "<<");
            }
            Event::SequenceStart(anchor, _) => self.stack.push(Frame::Seq(Vec::new(), anchor)),
            Event::MappingStart(anchor, _) => self.stack.push(Frame::Map(Vec::new(), None, anchor)),
            Event::SequenceEnd => {
                if let Some(Frame::Seq(items, anchor)) = self.stack.pop() {
                    let v = Value::Array(items);
                    if anchor > 0 {
                        self.anchors.insert(anchor, v.clone());
                    }
                    self.push_value(v, false);
                }
            }
            Event::MappingEnd => {
                if let Some(Frame::Map(pairs, _, anchor)) = self.stack.pop() {
                    let v = build_map(pairs);
                    if anchor > 0 {
                        self.anchors.insert(anchor, v.clone());
                    }
                    self.push_value(v, false);
                }
            }
            Event::Alias(id) => {
                let v = self.anchors.get(&id).cloned().unwrap_or(Value::Null);
                self.push_value(v, false);
            }
            Event::DocumentStart
            | Event::DocumentEnd
            | Event::StreamStart
            | Event::StreamEnd
            | Event::Nothing => {}
        }
    }
}

/// `yaml.safe_load(text)`: the first document, or None for an empty stream.
pub fn safe_load(text: &str) -> Result<Value, String> {
    let mut c = Composer::default();
    let mut parser = Parser::new_from_str(text);
    if let Err(e) = parser.load(&mut c, false) {
        return Err(e.to_string());
    }
    if let Some(e) = c.error {
        return Err(e);
    }
    Ok(c.docs.into_iter().next().unwrap_or(Value::Null))
}

// ------------------------------------------------------------------ safe_dump
/// `yaml.safe_dump(v, sort_keys=False, allow_unicode=True)` for the plain data aiqa writes
/// (block style, two-space indent, PyYAML's quoting rules for strings).
pub fn safe_dump(v: &Value) -> String {
    let mut out = String::new();
    match v {
        Value::Object(m) if !m.is_empty() => dump_map(&mut out, m, 0),
        Value::Array(a) if !a.is_empty() => dump_seq(&mut out, a, 0),
        other => {
            out.push_str(&scalar(other));
            out.push('\n');
            if matches!(other, Value::String(_)) || other.is_null() {
                out.push_str("...\n");
            }
        }
    }
    out
}

fn dump_map(out: &mut String, m: &Map<String, Value>, indent: usize) {
    for (k, v) in m {
        out.push_str(&" ".repeat(indent));
        out.push_str(&string_scalar(k, true));
        out.push(':');
        match v {
            Value::Object(c) if !c.is_empty() => {
                out.push('\n');
                dump_map(out, c, indent + 2);
            }
            Value::Array(a) if !a.is_empty() => {
                out.push('\n');
                dump_seq(out, a, indent);
            }
            other => {
                out.push(' ');
                out.push_str(&scalar(other));
                out.push('\n');
            }
        }
    }
}

fn dump_seq(out: &mut String, a: &[Value], indent: usize) {
    for item in a {
        out.push_str(&" ".repeat(indent));
        out.push_str("- ");
        match item {
            Value::Object(c) if !c.is_empty() => {
                let mut sub = String::new();
                dump_map(&mut sub, c, indent + 2);
                out.push_str(sub.trim_start_matches(' '));
            }
            Value::Array(inner) if !inner.is_empty() => {
                let mut sub = String::new();
                dump_seq(&mut sub, inner, indent + 2);
                out.push_str(sub.trim_start_matches(' '));
            }
            other => {
                out.push_str(&scalar(other));
                out.push('\n');
            }
        }
    }
}

fn scalar(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => {
            if *b {
                "true".into()
            } else {
                "false".into()
            }
        }
        Value::Number(n) => yaml_number(n),
        Value::String(s) => string_scalar(s, false),
        Value::Array(_) => "[]".into(),
        Value::Object(_) => "{}".into(),
    }
}

fn yaml_number(n: &Number) -> String {
    if n.is_f64() {
        let x = n.as_f64().unwrap_or(0.0);
        if x.is_nan() {
            return ".nan".into();
        }
        if x.is_infinite() {
            return if x > 0.0 {
                ".inf".into()
            } else {
                "-.inf".into()
            };
        }
        let r = py::float_repr(x).to_lowercase();
        // PyYAML: repr, and a '.0' before an exponent without a point
        if !r.contains('.') && r.contains('e') {
            let (m, e) = r.split_once('e').unwrap_or((&r, ""));
            return format!("{m}.0e{e}");
        }
        r
    } else {
        py::num_str(n)
    }
}

/// PyYAML's choice between plain, single-quoted and double-quoted for one string
/// (`Emitter.analyze_scalar` + `choose_scalar_style`, block context, allow_unicode=True).
fn string_scalar(s: &str, simple_key: bool) -> String {
    if s.is_empty() {
        return "''".into();
    }
    // a string that would read back as something else (a number, bool, null) must be quoted
    let implicit_plain = matches!(resolve_plain(s), Value::String(_));
    let a = analyze(s);
    if a.needs_double {
        return double_quoted(s);
    }
    let multiline = s.contains('\n');
    if implicit_plain && !multiline && a.allow_block_plain && !(simple_key && a.multiline) {
        return s.to_string();
    }
    if !multiline && a.allow_single {
        return format!("'{}'", s.replace('\'', "''"));
    }
    double_quoted(s)
}

struct Analysis {
    multiline: bool,
    allow_block_plain: bool,
    allow_single: bool,
    needs_double: bool,
}

fn analyze(s: &str) -> Analysis {
    let chars: Vec<char> = s.chars().collect();
    let mut block_indicators = false;
    let mut flow_indicators = false;
    let mut line_breaks = false;
    let mut special = false;
    let mut leading_space = false;
    let mut leading_break = false;
    let mut trailing_space = false;
    let mut trailing_break = false;
    let mut break_space = false;
    let mut space_break = false;
    let mut preceded_by_whitespace = true;
    let mut previous_space = false;
    let mut previous_break = false;
    if s.starts_with("---") || s.starts_with("...") {
        block_indicators = true;
        flow_indicators = true;
    }
    let n = chars.len();
    for (index, &ch) in chars.iter().enumerate() {
        let followed_by_whitespace = index + 1 >= n
            || matches!(
                chars[index + 1],
                '\0' | ' ' | '\t' | '\r' | '\n' | '\u{85}' | '\u{2028}' | '\u{2029}'
            );
        if index == 0 {
            if "#,[]{}&*!|>'\"%@`".contains(ch) {
                flow_indicators = true;
                block_indicators = true;
            }
            if ch == '?' || ch == ':' {
                flow_indicators = true;
                if followed_by_whitespace {
                    block_indicators = true;
                }
            }
            if ch == '-' && followed_by_whitespace {
                flow_indicators = true;
                block_indicators = true;
            }
        } else {
            if ",?[]{}".contains(ch) {
                flow_indicators = true;
            }
            if ch == ':' {
                flow_indicators = true;
                if followed_by_whitespace {
                    block_indicators = true;
                }
            }
            if ch == '#' && preceded_by_whitespace {
                flow_indicators = true;
                block_indicators = true;
            }
        }
        if matches!(ch, '\n' | '\u{85}' | '\u{2028}' | '\u{2029}') {
            line_breaks = true;
        }
        let u = ch as u32;
        if !(ch == '\n' || (0x20..=0x7e).contains(&u)) {
            let unicode_ok = (u == 0x85
                || (0xa0..=0xd7ff).contains(&u)
                || (0xe000..=0xfffd).contains(&u)
                || (0x10000..0x110000).contains(&u))
                && u != 0xfeff;
            if !unicode_ok {
                special = true;
            }
        }
        if ch == ' ' {
            if index == 0 {
                leading_space = true;
            }
            if index == n - 1 {
                trailing_space = true;
            }
            if previous_break {
                break_space = true;
            }
            previous_space = true;
            previous_break = false;
        } else if matches!(ch, '\n' | '\u{85}' | '\u{2028}' | '\u{2029}') {
            if index == 0 {
                leading_break = true;
            }
            if index == n - 1 {
                trailing_break = true;
            }
            if previous_space {
                space_break = true;
            }
            previous_space = false;
            previous_break = true;
        } else {
            previous_space = false;
            previous_break = false;
        }
        preceded_by_whitespace = matches!(
            ch,
            '\0' | ' ' | '\t' | '\r' | '\n' | '\u{85}' | '\u{2028}' | '\u{2029}'
        );
    }
    let mut allow_flow_plain = true;
    let mut allow_block_plain = true;
    let mut allow_single = true;
    if leading_space || leading_break || trailing_space || trailing_break {
        allow_flow_plain = false;
        allow_block_plain = false;
    }
    if trailing_space {
        // block styles only
    }
    if break_space {
        allow_flow_plain = false;
        allow_block_plain = false;
        allow_single = false;
    }
    if space_break || special {
        allow_flow_plain = false;
        allow_block_plain = false;
        allow_single = false;
    }
    if line_breaks {
        allow_flow_plain = false;
        allow_block_plain = false;
    }
    if flow_indicators {
        allow_flow_plain = false;
    }
    if block_indicators {
        allow_block_plain = false;
    }
    let _ = allow_flow_plain;
    Analysis {
        multiline: line_breaks,
        allow_block_plain,
        allow_single,
        needs_double: special || space_break || break_space,
    }
}

fn double_quoted(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\0' => out.push_str("\\0"),
            '\u{7}' => out.push_str("\\a"),
            '\u{8}' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\u{b}' => out.push_str("\\v"),
            '\u{c}' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            '\u{1b}' => out.push_str("\\e"),
            '\u{85}' => out.push_str("\\N"),
            '\u{a0}' => out.push_str("\\_"),
            '\u{2028}' => out.push_str("\\L"),
            '\u{2029}' => out.push_str("\\P"),
            c if (c as u32) < 0x20 || (0x7f..0xa0).contains(&(c as u32)) => {
                out.push_str(&format!("\\x{:02X}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn yaml_11_scalars() {
        let v = safe_load("a: yes\nb: 0x1F\nc: 017\nd: 1:30\ne: ~\nf: 1_000.5\ng: '1'\nh: 1e5\ni: 2026-12-01\non: x\n").unwrap();
        assert_eq!(v["a"], json!(true));
        assert_eq!(v["b"], json!(31));
        assert_eq!(v["c"], json!(15));
        assert_eq!(v["d"], json!(90));
        assert_eq!(v["e"], json!(null));
        assert_eq!(v["f"], json!(1000.5));
        assert_eq!(v["g"], json!("1"));
        assert_eq!(v["h"], json!("1e5"));
        assert_eq!(v["i"], json!("2026-12-01"));
        assert!(v.get("on").is_none());
    }

    #[test]
    fn merge_keys_and_anchors() {
        let v = safe_load("base: &b {x: 1, y: 2}\nuse:\n  <<: *b\n  y: 3\n").unwrap();
        assert_eq!(v["use"], json!({"x": 1, "y": 3}));
    }

    #[test]
    fn dump_quotes_like_pyyaml() {
        let v = json!({"a": "{{input}}", "b": "http://x/y", "c": "${KEY}", "d": "yes", "e": 5, "f": [{"t": 1, "u": "x y"}], "g": "", "h": "a: b"});
        assert_eq!(
            safe_dump(&v),
            "a: '{{input}}'\nb: http://x/y\nc: ${KEY}\nd: 'yes'\ne: 5\nf:\n- t: 1\n  u: x y\ng: ''\nh: 'a: b'\n"
        );
    }
}
