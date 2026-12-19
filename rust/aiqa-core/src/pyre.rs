//! Python `re` patterns on fancy-regex: the syntax differences translated (`(?P=name)`, `\Z`,
//! `$` before a final newline), and Python's own messages for the compile errors people make.

use fancy_regex::{Regex, RegexBuilder};

pub struct Flags {
    pub ignore_case: bool,
    pub dotall: bool,
}

/// `re.error` text for the common mistakes, found the way Python's parser finds them (left to right).
fn python_error(p: &str) -> Option<String> {
    let c: Vec<char> = p.chars().collect();
    let mut stack: Vec<usize> = Vec::new();
    let mut i = 0;
    let mut prev_repeatable = false;
    let mut prev_was_repeat = false;
    while i < c.len() {
        let ch = c[i];
        match ch {
            '\\' => {
                if i + 1 >= c.len() {
                    return Some(format!("bad escape (end of pattern) at position {i}"));
                }
                let e = c[i + 1];
                if e.is_ascii_alphabetic()
                    && !"AbBdDsSwWZafnrtvxuUN0123456789gk".contains(e)
                    && !"pP".contains(e)
                {
                    return Some(format!("bad escape \\{e} at position {i}"));
                }
                if "pP".contains(e) {
                    return Some(format!("bad escape \\{e} at position {i}"));
                }
                i += 2;
                prev_repeatable = true;
                prev_was_repeat = false;
                continue;
            }
            '[' => {
                let start = i;
                i += 1;
                if i < c.len() && c[i] == '^' {
                    i += 1;
                }
                if i < c.len() && c[i] == ']' {
                    i += 1;
                }
                while i < c.len() && c[i] != ']' {
                    if c[i] == '\\' {
                        i += 1;
                    }
                    i += 1;
                }
                if i >= c.len() {
                    return Some(format!("unterminated character set at position {start}"));
                }
                prev_repeatable = true;
                prev_was_repeat = false;
            }
            '(' => {
                stack.push(i);
                if c.get(i + 1) == Some(&'?') {
                    i += 1;
                }
                prev_repeatable = false;
                prev_was_repeat = false;
            }
            ')' => {
                if stack.pop().is_none() {
                    return Some(format!("unbalanced parenthesis at position {i}"));
                }
                prev_repeatable = true;
                prev_was_repeat = false;
            }
            '*' | '+' | '?' | '{' => {
                let is_brace_repeat = ch != '{'
                    || c[i..].iter().position(|&x| x == '}').is_some_and(|end| {
                        let inner: String = c[i + 1..i + end].iter().collect();
                        !inner.is_empty() && inner.chars().all(|x| x.is_ascii_digit() || x == ',')
                    });
                if is_brace_repeat {
                    if prev_was_repeat && ch != '?' {
                        return Some(format!("multiple repeat at position {i}"));
                    }
                    if !prev_repeatable && !prev_was_repeat {
                        return Some(format!("nothing to repeat at position {i}"));
                    }
                    if ch == '{' {
                        i += c[i..].iter().position(|&x| x == '}').unwrap_or(0);
                    }
                    prev_was_repeat = ch != '?' || !prev_was_repeat;
                    prev_repeatable = false;
                } else {
                    prev_repeatable = true;
                    prev_was_repeat = false;
                }
            }
            '|' => {
                prev_repeatable = false;
                prev_was_repeat = false;
            }
            '^' | '$' => {
                prev_repeatable = true;
                prev_was_repeat = false;
            }
            _ => {
                prev_repeatable = true;
                prev_was_repeat = false;
            }
        }
        i += 1;
    }
    if let Some(open) = stack.first() {
        return Some(format!(
            "missing ), unterminated subpattern at position {open}"
        ));
    }
    None
}

/// Rewrites Python-only syntax into what fancy-regex reads with the same meaning.
fn translate(p: &str) -> String {
    let c: Vec<char> = p.chars().collect();
    let mut out = String::with_capacity(p.len() + 8);
    let mut i = 0;
    let mut in_class = false;
    while i < c.len() {
        let ch = c[i];
        if ch == '\\' && i + 1 < c.len() {
            let e = c[i + 1];
            if !in_class && e == 'Z' {
                out.push_str("\\z");
            } else {
                out.push(ch);
                out.push(e);
            }
            i += 2;
            continue;
        }
        if in_class {
            if ch == ']' {
                in_class = false;
            } else if ch == '[' {
                out.push('\\');
            }
            out.push(ch);
            i += 1;
            continue;
        }
        match ch {
            '[' => {
                in_class = true;
                out.push(ch);
                if c.get(i + 1) == Some(&'^') {
                    out.push('^');
                    i += 1;
                }
                if c.get(i + 1) == Some(&']') {
                    out.push_str("\\]");
                    i += 1;
                }
            }
            '$' => out.push_str("(?=\\n?\\z)"),
            '(' if c.get(i + 1) == Some(&'?')
                && c.get(i + 2) == Some(&'P')
                && c.get(i + 3) == Some(&'=') =>
            {
                let end = c[i..]
                    .iter()
                    .position(|&x| x == ')')
                    .map(|e| i + e)
                    .unwrap_or(c.len());
                let name: String = c[i + 4..end].iter().collect();
                out.push_str(&format!("\\k<{name}>"));
                i = end;
            }
            '{' => {
                // a `{` that is not a repeat is a literal in Python
                let rest: String = c[i..].iter().collect();
                let is_repeat = rest.find('}').is_some_and(|end| {
                    let inner = &rest[1..end];
                    !inner.is_empty()
                        && inner.chars().all(|x| x.is_ascii_digit() || x == ',')
                        && !inner.starts_with(',')
                });
                if is_repeat {
                    out.push('{')
                } else {
                    out.push_str("\\{")
                }
            }
            '}' => {
                let before: String = c[..i].iter().collect();
                let open = before.rfind('{');
                let is_close = open.is_some_and(|o| {
                    let inner = &before[o + 1..];
                    !inner.is_empty()
                        && inner.chars().all(|x| x.is_ascii_digit() || x == ',')
                        && !inner.starts_with(',')
                });
                if is_close {
                    out.push('}')
                } else {
                    out.push_str("\\}")
                }
            }
            _ => out.push(ch),
        }
        i += 1;
    }
    out
}

/// `re.compile(pattern, flags)`: Err carries Python's `re.error` text.
pub fn compile(pattern: &str, flags: Flags) -> Result<Regex, String> {
    if let Some(e) = python_error(pattern) {
        return Err(e);
    }
    let mut prefix = String::new();
    if flags.ignore_case {
        prefix.push_str("(?i)");
    }
    if flags.dotall {
        prefix.push_str("(?s)");
    }
    let src = format!("{prefix}{}", translate(pattern));
    RegexBuilder::new(&src)
        .backtrack_limit(10_000_000)
        .build()
        .map_err(|e| e.to_string())
}

/// `re.search(pattern, text, flags)` returning the matched text.
pub fn search(re: &Regex, text: &str) -> Option<String> {
    re.find(text).ok().flatten().map(|m| m.as_str().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_errors() {
        assert_eq!(
            python_error("(unclosed").unwrap(),
            "missing ), unterminated subpattern at position 0"
        );
        assert_eq!(
            python_error("a)").unwrap(),
            "unbalanced parenthesis at position 1"
        );
        assert_eq!(
            python_error("*a").unwrap(),
            "nothing to repeat at position 0"
        );
        assert_eq!(
            python_error("[a").unwrap(),
            "unterminated character set at position 0"
        );
        assert!(python_error(r"h.llo\d+(?:x|y)?$").is_none());
    }

    #[test]
    fn dollar_matches_before_final_newline() {
        let re = compile(
            "abc$",
            Flags {
                ignore_case: false,
                dotall: false,
            },
        )
        .unwrap();
        assert!(re.is_match("abc\n").unwrap());
        assert!(!re.is_match("abc\nx").unwrap());
    }
}
