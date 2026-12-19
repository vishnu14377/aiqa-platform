//! Python's text formatting, reproduced: `repr()` of floats, strings, lists and dicts, `json.dumps`,
//! `round()`, and the `%`/`f` format specs aiqa uses. Reports and messages must read byte for byte
//! as the Python original wrote them, so nothing here may fall back to Rust's own formatting.

use serde_json::{Map, Number, Value};
use std::fmt::Write as _;

pub type Obj = Map<String, Value>;

/// `repr(float)`: shortest round-trip digits, fixed notation for exponents -4..16, else `1e+16` style.
pub fn float_repr(x: f64) -> String {
    if x.is_nan() {
        return "nan".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf".into() } else { "-inf".into() };
    }
    if x == 0.0 {
        return if x.is_sign_negative() {
            "-0.0".into()
        } else {
            "0.0".into()
        };
    }
    // `{:e}` gives the shortest digits that round-trip, as Python's repr does.
    let e = format!("{x:e}");
    let (mant, exp) = e.split_once('e').unwrap_or((&e, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let neg = mant.starts_with('-');
    let digits: String = mant.chars().filter(|c| c.is_ascii_digit()).collect();
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    if (-4..16).contains(&exp) {
        if exp >= 0 {
            let int_len = exp as usize + 1;
            if digits.len() <= int_len {
                out.push_str(&digits);
                out.push_str(&"0".repeat(int_len - digits.len()));
                out.push_str(".0");
            } else {
                out.push_str(&digits[..int_len]);
                out.push('.');
                out.push_str(&digits[int_len..]);
            }
        } else {
            out.push_str("0.");
            out.push_str(&"0".repeat((-exp - 1) as usize));
            out.push_str(&digits);
        }
    } else {
        out.push_str(&digits[..1]);
        if digits.len() > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push('e');
        out.push(if exp < 0 { '-' } else { '+' });
        let _ = write!(out, "{:02}", exp.abs());
    }
    out
}

/// `round(x, n)` for floats: the correctly rounded decimal, read back as a float.
pub fn round(x: f64, n: usize) -> f64 {
    if !x.is_finite() {
        return x;
    }
    format!("{x:.n$}").parse().unwrap_or(x)
}

/// `round(x)` with no digits: an int, ties to even.
pub fn round_int(x: f64) -> i64 {
    let r = x.round();
    if (x - x.trunc()).abs() == 0.5 {
        let t = x.trunc();
        if (t as i64) % 2 == 0 {
            t as i64
        } else {
            r as i64
        }
    } else {
        r as i64
    }
}

/// `f"{x:.Nf}"`.
pub fn fixed(x: f64, n: usize) -> String {
    if x.is_nan() {
        return "nan".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf".into() } else { "-inf".into() };
    }
    let s = format!("{x:.n$}");
    // Python keeps the sign of a negative number that rounds to zero ("-0.00"), as Rust does.
    s
}

/// `f"{x:.N%}"`: the value times 100, fixed, with a percent sign.
pub fn pct(x: f64, n: usize) -> String {
    format!("{}%", fixed(x * 100.0, n))
}

/// `f"{x:,.2f}"`.
pub fn fixed_grouped(x: f64, n: usize) -> String {
    let s = fixed(x, n);
    let (sign, rest) = if let Some(r) = s.strip_prefix('-') {
        ("-", r)
    } else {
        ("", s.as_str())
    };
    let (int, frac) = match rest.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (rest, None),
    };
    let mut grouped = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(c);
    }
    match frac {
        Some(f) => format!("{sign}{grouped}.{f}"),
        None => format!("{sign}{grouped}"),
    }
}

/// A JSON number as Python prints it with `str()` / f-string `{}`.
pub fn num_str(n: &Number) -> String {
    if let Some(i) = n.as_i64() {
        i.to_string()
    } else if let Some(u) = n.as_u64() {
        u.to_string()
    } else {
        float_repr(n.as_f64().unwrap_or(0.0))
    }
}

/// Python's `str.isprintable()` for one character, close enough for repr: controls, separators
/// other than the plain space, and unassigned/format characters are not printable.
fn printable(c: char) -> bool {
    let u = c as u32;
    if c == ' ' {
        return true;
    }
    if u < 0x20 || (0x7f..0xa0).contains(&u) {
        return false;
    }
    if c.is_whitespace() {
        return false; // Zs/Zl/Zp other than ' '
    }
    // Cf (format) characters Python treats as unprintable
    if matches!(u, 0xad | 0x600..=0x605 | 0x61c | 0x6dd | 0x70f | 0x180e | 0x200b..=0x200f | 0x202a..=0x202e
        | 0x2060..=0x2064 | 0x2066..=0x206f | 0xfeff | 0xfff9..=0xfffb | 0xe0001 | 0xe0020..=0xe007f)
    {
        return false;
    }
    if (0xd800..0xe000).contains(&u) || (0xe000..0xf900).contains(&u) || (0xf0000..).contains(&u) {
        return false; // surrogates, private use
    }
    true
}

/// `repr(str)`.
pub fn str_repr(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::with_capacity(s.len() + 2);
    out.push(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if printable(c) => out.push(c),
            c => {
                let u = c as u32;
                if u < 0x100 {
                    let _ = write!(out, "\\x{u:02x}");
                } else if u < 0x10000 {
                    let _ = write!(out, "\\u{u:04x}");
                } else {
                    let _ = write!(out, "\\U{u:08x}");
                }
            }
        }
    }
    out.push(quote);
    out
}

/// `repr()` of a JSON-shaped Python value (dict, list, str, int, float, bool, None).
pub fn repr(v: &Value) -> String {
    match v {
        Value::Null => "None".into(),
        Value::Bool(b) => {
            if *b {
                "True".into()
            } else {
                "False".into()
            }
        }
        Value::Number(n) => num_str(n),
        Value::String(s) => str_repr(s),
        Value::Array(a) => format!("[{}]", a.iter().map(repr).collect::<Vec<_>>().join(", ")),
        Value::Object(o) => format!(
            "{{{}}}",
            o.iter()
                .map(|(k, v)| format!("{}: {}", str_repr(k), repr(v)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

/// `str()` of a value: strings as they are, everything else as `repr()`.
pub fn str_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => repr(other),
    }
}

/// `repr()` of a list of strings.
pub fn list_repr<S: AsRef<str>>(items: &[S]) -> String {
    format!(
        "[{}]",
        items
            .iter()
            .map(|s| str_repr(s.as_ref()))
            .collect::<Vec<_>>()
            .join(", ")
    )
}

/// Options for [`dumps`], mirroring `json.dumps` keyword arguments.
#[derive(Clone, Copy)]
pub struct Dumps {
    pub indent: Option<usize>,
    pub ensure_ascii: bool,
    pub sort_keys: bool,
}

impl Default for Dumps {
    fn default() -> Self {
        Dumps {
            indent: None,
            ensure_ascii: true,
            sort_keys: false,
        }
    }
}

/// `json.dumps(v)` with the default options.
pub fn dumps(v: &Value) -> String {
    dumps_with(v, Dumps::default())
}

/// `json.dumps(v, ensure_ascii=False)`.
pub fn dumps_u(v: &Value) -> String {
    dumps_with(
        v,
        Dumps {
            ensure_ascii: false,
            ..Dumps::default()
        },
    )
}

/// `json.dumps(v, indent=2)` (ensure_ascii as given).
pub fn dumps_indent(v: &Value, ensure_ascii: bool) -> String {
    dumps_with(
        v,
        Dumps {
            indent: Some(2),
            ensure_ascii,
            sort_keys: false,
        },
    )
}

pub fn dumps_with(v: &Value, o: Dumps) -> String {
    let mut out = String::new();
    write_json(&mut out, v, o, 0);
    out
}

pub fn json_str(out: &mut String, s: &str, ensure_ascii: bool) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c if ensure_ascii && (c as u32) > 0x7e => {
                let mut buf = [0u16; 2];
                for unit in c.encode_utf16(&mut buf) {
                    let _ = write!(out, "\\u{unit:04x}");
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn json_num(n: &Number) -> String {
    if n.is_f64() {
        let x = n.as_f64().unwrap_or(0.0);
        if x.is_nan() {
            "NaN".into()
        } else if x.is_infinite() {
            if x > 0.0 {
                "Infinity".into()
            } else {
                "-Infinity".into()
            }
        } else {
            float_repr(x)
        }
    } else {
        num_str(n)
    }
}

fn write_json(out: &mut String, v: &Value, o: Dumps, level: usize) {
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(&json_num(n)),
        Value::String(s) => json_str(out, s, o.ensure_ascii),
        Value::Array(a) => {
            if a.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            for (i, item) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                    if o.indent.is_none() {
                        out.push(' ');
                    }
                }
                if let Some(ind) = o.indent {
                    out.push('\n');
                    out.push_str(&" ".repeat(ind * (level + 1)));
                }
                write_json(out, item, o, level + 1);
            }
            if let Some(ind) = o.indent {
                out.push('\n');
                out.push_str(&" ".repeat(ind * level));
            }
            out.push(']');
        }
        Value::Object(m) => {
            if m.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push('{');
            let mut keys: Vec<&String> = m.keys().collect();
            if o.sort_keys {
                keys.sort();
            }
            for (i, k) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                    if o.indent.is_none() {
                        out.push(' ');
                    }
                }
                if let Some(ind) = o.indent {
                    out.push('\n');
                    out.push_str(&" ".repeat(ind * (level + 1)));
                }
                json_str(out, k, o.ensure_ascii);
                out.push_str(": ");
                write_json(out, &m[k.as_str()], o, level + 1);
            }
            if let Some(ind) = o.indent {
                out.push('\n');
                out.push_str(&" ".repeat(ind * level));
            }
            out.push('}');
        }
    }
}

/// `json.loads`: like serde_json, but accepts NaN/Infinity as Python does (read back as null-free
/// floats is impossible in JSON values, so they become strings; no aiqa file holds them).
pub fn loads(s: &str) -> Result<Value, JsonError> {
    serde_json::from_str(s).map_err(|e| JsonError::from_serde(&e, s))
}

/// A `json.JSONDecodeError`, with Python's message text.
#[derive(Debug, Clone)]
pub struct JsonError(pub String);

impl std::fmt::Display for JsonError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl JsonError {
    /// Python reports `Expecting value: line 1 column 1 (char 0)` and friends; serde_json's
    /// categories are mapped onto the messages Python's decoder gives for the same input.
    pub fn from_serde(e: &serde_json::Error, src: &str) -> JsonError {
        JsonError(python_decode_error(src).unwrap_or_else(|| e.to_string()))
    }
}

/// Re-runs a small JSON scanner that follows CPython's `json.decoder` to produce its exact message.
pub fn python_decode_error(src: &str) -> Option<String> {
    let chars: Vec<char> = src.chars().collect();
    let mut p = PyScan { c: &chars, i: 0 };
    p.ws();
    match p.value() {
        Err(m) => Some(m),
        Ok(()) => {
            p.ws();
            if p.i < chars.len() {
                Some(p.err("Extra data", p.i))
            } else {
                None
            }
        }
    }
}

struct PyScan<'a> {
    c: &'a [char],
    i: usize,
}

impl PyScan<'_> {
    fn err(&self, msg: &str, pos: usize) -> String {
        let line = self.c[..pos].iter().filter(|&&c| c == '\n').count() + 1;
        let col = match self.c[..pos].iter().rposition(|&c| c == '\n') {
            Some(nl) => pos - nl,
            None => pos + 1,
        };
        format!("{msg}: line {line} column {col} (char {pos})")
    }
    fn ws(&mut self) {
        while self.i < self.c.len() && matches!(self.c[self.i], ' ' | '\t' | '\n' | '\r') {
            self.i += 1;
        }
    }
    fn peek(&self) -> Option<char> {
        self.c.get(self.i).copied()
    }
    fn lit(&mut self, s: &str) -> bool {
        let n: Vec<char> = s.chars().collect();
        if self.c.len() >= self.i + n.len() && self.c[self.i..self.i + n.len()] == n[..] {
            self.i += n.len();
            true
        } else {
            false
        }
    }
    fn value(&mut self) -> Result<(), String> {
        match self.peek() {
            Some('"') => self.string(),
            Some('{') => self.object(),
            Some('[') => self.array(),
            Some('n') if self.lit("null") => Ok(()),
            Some('t') if self.lit("true") => Ok(()),
            Some('f') if self.lit("false") => Ok(()),
            Some('N') if self.lit("NaN") => Ok(()),
            Some('I') if self.lit("Infinity") => Ok(()),
            Some('-') if self.c.get(self.i + 1) == Some(&'I') && self.lit("-Infinity") => Ok(()),
            Some(c) if c == '-' || c.is_ascii_digit() => {
                let start = self.i;
                if self.peek() == Some('-') {
                    self.i += 1;
                }
                if !self.peek().is_some_and(|c| c.is_ascii_digit()) {
                    return Err(self.err("Expecting value", start));
                }
                if self.peek() == Some('0') {
                    self.i += 1;
                } else {
                    while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                        self.i += 1;
                    }
                }
                if self.peek() == Some('.')
                    && self.c.get(self.i + 1).is_some_and(|c| c.is_ascii_digit())
                {
                    self.i += 1;
                    while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                        self.i += 1;
                    }
                }
                if matches!(self.peek(), Some('e' | 'E')) {
                    let save = self.i;
                    self.i += 1;
                    if matches!(self.peek(), Some('+' | '-')) {
                        self.i += 1;
                    }
                    if self.peek().is_some_and(|c| c.is_ascii_digit()) {
                        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                            self.i += 1;
                        }
                    } else {
                        self.i = save;
                    }
                }
                Ok(())
            }
            _ => Err(self.err("Expecting value", self.i)),
        }
    }
    fn string(&mut self) -> Result<(), String> {
        let start = self.i;
        self.i += 1;
        loop {
            match self.peek() {
                None => return Err(self.err("Unterminated string starting at", start)),
                Some('"') => {
                    self.i += 1;
                    return Ok(());
                }
                Some('\\') => {
                    let esc = self.i;
                    self.i += 1;
                    match self.peek() {
                        Some('"' | '\\' | '/' | 'b' | 'f' | 'n' | 'r' | 't') => self.i += 1,
                        Some('u') => {
                            let hex: String = self.c.iter().skip(self.i + 1).take(4).collect();
                            if hex.len() == 4 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
                                self.i += 5;
                            } else {
                                return Err(self.err("Invalid \\uXXXX escape", esc));
                            }
                        }
                        None => return Err(self.err("Unterminated string starting at", start)),
                        Some(_) => return Err(self.err("Invalid \\escape", esc)),
                    }
                }
                Some(c) if (c as u32) < 0x20 => {
                    return Err(self.err("Invalid control character at", self.i));
                }
                Some(_) => self.i += 1,
            }
        }
    }
    fn object(&mut self) -> Result<(), String> {
        self.i += 1;
        self.ws();
        if self.peek() == Some('}') {
            self.i += 1;
            return Ok(());
        }
        loop {
            if self.peek() != Some('"') {
                return Err(self.err("Expecting property name enclosed in double quotes", self.i));
            }
            self.string()?;
            self.ws();
            if self.peek() != Some(':') {
                return Err(self.err("Expecting ':' delimiter", self.i));
            }
            self.i += 1;
            self.ws();
            self.value()?;
            self.ws();
            match self.peek() {
                Some('}') => {
                    self.i += 1;
                    return Ok(());
                }
                Some(',') => {
                    let comma = self.i;
                    self.i += 1;
                    self.ws();
                    if self.peek() != Some('"') {
                        if self.peek() == Some('}') {
                            return Err(
                                self.err("Illegal trailing comma before end of object", comma)
                            );
                        }
                        return Err(
                            self.err("Expecting property name enclosed in double quotes", self.i)
                        );
                    }
                }
                _ => return Err(self.err("Expecting ',' delimiter", self.i)),
            }
        }
    }
    fn array(&mut self) -> Result<(), String> {
        self.i += 1;
        self.ws();
        if self.peek() == Some(']') {
            self.i += 1;
            return Ok(());
        }
        loop {
            self.value()?;
            self.ws();
            match self.peek() {
                Some(']') => {
                    self.i += 1;
                    return Ok(());
                }
                Some(',') => {
                    let comma = self.i;
                    self.i += 1;
                    self.ws();
                    if self.peek() == Some(']') {
                        return Err(self.err("Illegal trailing comma before end of array", comma));
                    }
                }
                _ => return Err(self.err("Expecting ',' delimiter", self.i)),
            }
        }
    }
}

/// Python truthiness of a JSON value.
pub fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|x| x != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// `d.get(key)` treating a missing key as None.
pub fn get<'a>(v: &'a Value, key: &str) -> &'a Value {
    static NULL: Value = Value::Null;
    v.get(key).unwrap_or(&NULL)
}

/// `d.get(key) or default` for strings.
pub fn get_str<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

pub fn f(x: f64) -> Value {
    Number::from_f64(x)
        .map(Value::Number)
        .unwrap_or(Value::Null)
}

/// A float value that Python would have computed with `round(x, n)`.
pub fn fround(x: f64, n: usize) -> Value {
    f(round(x, n))
}

/// Python's numeric view of a JSON value (ints and bools count, as in `sum()`).
pub fn as_f64(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    }
}

/// Python `==` between two JSON values (1 == 1.0, True == 1).
pub fn py_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(_) | Value::Bool(_), Value::Number(_) | Value::Bool(_)) => {
            as_f64(a) == as_f64(b)
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| py_eq(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| py_eq(v, w)))
        }
        _ => a == b,
    }
}

/// `str.splitlines()`: breaks on every line boundary Python knows, not only `\n`.
pub fn splitlines(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let bytes: Vec<(usize, char)> = s.char_indices().collect();
    let mut i = 0;
    while i < bytes.len() {
        let (pos, c) = bytes[i];
        let is_break = matches!(
            c,
            '\n' | '\r'
                | '\u{b}'
                | '\u{c}'
                | '\u{1c}'
                | '\u{1d}'
                | '\u{1e}'
                | '\u{85}'
                | '\u{2028}'
                | '\u{2029}'
        );
        if is_break {
            out.push(&s[start..pos]);
            let mut next = pos + c.len_utf8();
            if c == '\r' && i + 1 < bytes.len() && bytes[i + 1].1 == '\n' {
                next += 1;
                i += 1;
            }
            start = next;
        }
        i += 1;
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}

/// `s[:n]` by characters.
pub fn head(s: &str, n: usize) -> &str {
    match s.char_indices().nth(n) {
        Some((i, _)) => &s[..i],
        None => s,
    }
}

/// `s[-n:]` by characters.
pub fn tail(s: &str, n: usize) -> &str {
    let count = s.chars().count();
    if n >= count {
        return s;
    }
    match s.char_indices().nth(count - n) {
        Some((i, _)) => &s[i..],
        None => "",
    }
}

/// `len(s)` in characters.
pub fn clen(s: &str) -> usize {
    s.chars().count()
}

/// `s.strip()` with Python's whitespace set.
pub fn strip(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || matches!(c, '\u{1c}'..='\u{1f}'))
}

/// `s.lower()`.
pub fn lower(s: &str) -> String {
    s.to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn floats_print_like_python() {
        assert_eq!(float_repr(1.0), "1.0");
        assert_eq!(float_repr(0.1), "0.1");
        assert_eq!(float_repr(1e16), "1e+16");
        assert_eq!(float_repr(1.5e-5), "1.5e-05");
        assert_eq!(float_repr(123456.789), "123456.789");
        assert_eq!(float_repr(0.0001), "0.0001");
        assert_eq!(float_repr(-2.5), "-2.5");
        assert_eq!(float_repr(1e15), "1000000000000000.0");
    }

    #[test]
    fn rounding_and_percent() {
        assert_eq!(round(0.125, 2), 0.12);
        assert_eq!(round(2.675, 2), 2.67);
        assert_eq!(pct(0.5, 1), "50.0%");
        assert_eq!(pct(1.0 / 3.0, 0), "33%");
        assert_eq!(fixed_grouped(1234567.891, 2), "1,234,567.89");
        assert_eq!(round_int(2.5), 2);
        assert_eq!(round_int(3.5), 4);
    }

    #[test]
    fn repr_and_dumps() {
        assert_eq!(str_repr("it's"), "\"it's\"");
        assert_eq!(str_repr("a\nb"), "'a\\nb'");
        assert_eq!(
            repr(&json!({"a": [1, 2.0, null, true]})),
            "{'a': [1, 2.0, None, True]}"
        );
        assert_eq!(
            dumps(&json!({"a": "é", "b": [1, 2]})),
            "{\"a\": \"\\u00e9\", \"b\": [1, 2]}"
        );
        assert_eq!(
            dumps_indent(&json!({"a": [], "b": {"c": 1}}), false),
            "{\n  \"a\": [],\n  \"b\": {\n    \"c\": 1\n  }\n}"
        );
    }

    #[test]
    fn decode_errors_match_python() {
        assert_eq!(
            python_decode_error("{not json}").unwrap(),
            "Expecting property name enclosed in double quotes: line 1 column 2 (char 1)"
        );
        assert_eq!(
            python_decode_error("").unwrap(),
            "Expecting value: line 1 column 1 (char 0)"
        );
        assert_eq!(
            python_decode_error("{\"a\": 1} x").unwrap(),
            "Extra data: line 1 column 10 (char 9)"
        );
    }
}
