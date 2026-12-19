//! The subset of Python 3.13 `argparse` that `aiqa/cli.py` uses, with the same parsing algorithm
//! (option abbreviations, `--opt=value`, `-cVALUE`, the `A`/`O` pattern matching, errors in the
//! order argparse raises them) and the same messages. Help and usage texts are generated from the
//! original into `cli_spec.rs`.

use crate::cli_spec::{PARSERS, TOP_HELP, TOP_USAGE};
use crate::py::{float_repr, str_repr};
use serde_json::{Map, Value, json};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Store,
    StoreTrue,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ty {
    Str,
    Int,
    Float,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Nargs {
    One,
    Zero,
    Opt,
    Plus,
}

#[derive(Clone, Copy, Debug)]
pub enum Default {
    None,
    True,
    Int(i64),
    Str(&'static str),
    /// `int(os.environ.get("PORT", "8090"))`, evaluated when the parser is built.
    PortEnv,
}

#[derive(Debug)]
pub struct Arg {
    pub opts: &'static [&'static str],
    pub dest: &'static str,
    pub metavar: &'static str,
    pub kind: Kind,
    pub ty: Ty,
    pub nargs: Nargs,
    pub required: bool,
    pub default: Default,
    pub choices: &'static [&'static str],
}

#[derive(Debug)]
pub struct Parser {
    pub name: &'static str,
    pub usage: &'static str,
    pub help: &'static str,
    pub args: &'static [Arg],
}

/// What parsing ends with when it does not produce a namespace: text for stdout and stderr, and
/// the exit code.
#[derive(Debug)]
pub struct Exit {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

/// The parsed namespace: `cmd` plus every `dest`.
pub struct Namespace {
    pub cmd: String,
    pub values: Map<String, Value>,
}

impl Namespace {
    pub fn get(&self, k: &str) -> &Value {
        self.values.get(k).unwrap_or(&Value::Null)
    }
    pub fn str(&self, k: &str) -> Option<String> {
        self.get(k).as_str().map(str::to_string)
    }
    pub fn flag(&self, k: &str) -> bool {
        self.get(k).as_bool().unwrap_or(false)
    }
    pub fn int(&self, k: &str) -> Option<i64> {
        self.get(k).as_i64()
    }
}

/// The actions of one parser, including the implicit `-h/--help` (and `--version` at the top).
#[derive(Clone, Copy)]
enum Act {
    Help,
    Version,
    Arg(&'static Arg),
    /// The top-level `cmd` subparsers action.
    Cmd,
}

struct P {
    prog: String,
    usage: &'static str,
    help: &'static str,
    acts: Vec<(Vec<&'static str>, Act)>,
    positionals: Vec<Act>,
}

const TOP_CONFIG: Arg = Arg {
    opts: &["-c", "--config"],
    dest: "config",
    metavar: "CONFIG",
    kind: Kind::Store,
    ty: Ty::Str,
    nargs: Nargs::One,
    required: false,
    default: Default::Str("qa.yaml"),
    choices: &[],
};

fn top() -> P {
    P {
        prog: "aiqa".into(),
        usage: TOP_USAGE,
        help: TOP_HELP,
        acts: vec![
            (vec!["-h", "--help"], Act::Help),
            (vec!["--version"], Act::Version),
            (TOP_CONFIG.opts.to_vec(), Act::Arg(&TOP_CONFIG)),
        ],
        positionals: vec![Act::Cmd],
    }
}

fn sub(p: &'static Parser) -> P {
    let mut acts = vec![(vec!["-h", "--help"], Act::Help)];
    let mut positionals = vec![];
    for a in p.args {
        if a.opts.is_empty() {
            positionals.push(Act::Arg(a));
        } else {
            acts.push((a.opts.to_vec(), Act::Arg(a)));
        }
    }
    P {
        prog: format!("aiqa {}", p.name),
        usage: p.usage,
        help: p.help,
        acts,
        positionals,
    }
}

fn act_id(a: &Act) -> String {
    match a {
        Act::Help => "help".into(),
        Act::Version => "version".into(),
        Act::Cmd => "cmd".into(),
        Act::Arg(a) => a.dest.into(),
    }
}

/// `_get_action_name`.
fn act_name(a: &Act) -> String {
    match a {
        Act::Help => "-h/--help".into(),
        Act::Version => "--version".into(),
        Act::Cmd => "cmd".into(),
        Act::Arg(a) if a.opts.is_empty() => a.dest.into(),
        Act::Arg(a) => a.opts.join("/"),
    }
}

fn nargs_of(a: &Act) -> Nargs {
    match a {
        Act::Help | Act::Version => Nargs::Zero,
        Act::Cmd => Nargs::Plus, // not used: PARSER is matched separately
        Act::Arg(a) => a.nargs,
    }
}

type Tuple = (Option<Act>, String, Option<String>, Option<String>); // action, option string, sep, explicit arg

struct ArgErr(Option<Act>, String);

fn is_negative_number(s: &str) -> bool {
    // '^-\d+$|^-\d*\.\d+$'
    let Some(rest) = s.strip_prefix('-') else {
        return false;
    };
    let digits = |t: &str| !t.is_empty() && t.chars().all(|c| c.is_ascii_digit());
    if digits(rest) {
        return true;
    }
    match rest.split_once('.') {
        Some((a, b)) => (a.is_empty() || a.chars().all(|c| c.is_ascii_digit())) && digits(b),
        None => false,
    }
}

impl P {
    fn lookup(&self, s: &str) -> Option<Act> {
        self.acts
            .iter()
            .find(|(o, _)| o.contains(&s))
            .map(|(_, a)| *a)
    }

    fn all_opts(&self) -> Vec<(&'static str, Act)> {
        let mut v = vec![];
        for (opts, a) in &self.acts {
            for o in opts {
                v.push((*o, *a));
            }
        }
        v
    }

    /// `_parse_optional`: None = positional.
    fn parse_optional(&self, s: &str) -> Option<Vec<Tuple>> {
        if s.is_empty() || !s.starts_with('-') {
            return None;
        }
        if let Some(a) = self.lookup(s) {
            return Some(vec![(Some(a), s.into(), None, None)]);
        }
        if s.chars().count() == 1 {
            return None;
        }
        if let Some((o, e)) = s.split_once('=')
            && let Some(a) = self.lookup(o)
        {
            return Some(vec![(Some(a), o.into(), Some("=".into()), Some(e.into()))]);
        }
        let t = self.option_tuples(s);
        if !t.is_empty() {
            return Some(t);
        }
        if is_negative_number(s) {
            return None;
        }
        if s.contains(' ') {
            return None;
        }
        Some(vec![(None, s.into(), None, None)])
    }

    fn option_tuples(&self, s: &str) -> Vec<Tuple> {
        let mut out = vec![];
        let second = s.chars().nth(1);
        let (prefix, sep, explicit) = match s.split_once('=') {
            Some((p, e)) => (p.to_string(), Some("=".to_string()), Some(e.to_string())),
            None => (s.to_string(), None, None),
        };
        if second == Some('-') {
            for (o, a) in self.all_opts() {
                if o.starts_with(&prefix) {
                    out.push((Some(a), o.to_string(), sep.clone(), explicit.clone()));
                }
            }
        } else {
            let short: String = s.chars().take(2).collect();
            let short_explicit: String = s.chars().skip(2).collect();
            for (o, a) in self.all_opts() {
                if o == short {
                    out.push((
                        Some(a),
                        o.to_string(),
                        Some(String::new()),
                        Some(short_explicit.clone()),
                    ));
                } else if o.starts_with(&prefix) {
                    out.push((Some(a), o.to_string(), sep.clone(), explicit.clone()));
                }
            }
        }
        out
    }
}

/// `type(value)` for the option's type, with argparse's error text.
fn convert(a: &Act, v: &str) -> Result<Value, ArgErr> {
    let Act::Arg(arg) = a else {
        return Ok(json!(v));
    };
    let bad = |t: &str| {
        Err(ArgErr(
            Some(*a),
            format!("invalid {t} value: {}", str_repr(v)),
        ))
    };
    match arg.ty {
        Ty::Str => Ok(json!(v)),
        Ty::Int => match py_int(v) {
            Some(n) => Ok(json!(n)),
            None => bad("int"),
        },
        Ty::Float => match py_float(v) {
            Some(f) => Ok(serde_json::Number::from_f64(f)
                .map(Value::Number)
                .unwrap_or_else(|| json!(float_repr(f)))),
            None => bad("float"),
        },
    }
}

/// Python's whitespace for `int()`/`float()` stripping.
fn strip_py(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace())
}

/// Underscores are allowed only between digits.
fn no_underscores(s: &str) -> Option<String> {
    let cs: Vec<char> = s.chars().collect();
    for (i, c) in cs.iter().enumerate() {
        if *c == '_' {
            let ok = i > 0
                && i + 1 < cs.len()
                && cs[i - 1].is_ascii_digit()
                && cs[i + 1].is_ascii_digit();
            if !ok {
                return None;
            }
        }
    }
    Some(s.replace('_', ""))
}

fn unicode_digits(s: &str) -> Option<String> {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_digit() || c == '_' {
            out.push(c);
        } else if let Some(d) = c.to_digit(10) {
            out.push(char::from_digit(d, 10).unwrap_or('0'));
        } else if c.is_numeric() {
            return None;
        } else {
            out.push(c);
        }
    }
    Some(out)
}

pub fn py_int(v: &str) -> Option<i64> {
    let s = unicode_digits(strip_py(v))?;
    let (sign, body) = match s.strip_prefix('-') {
        Some(b) => (-1, b.to_string()),
        None => (1, s.strip_prefix('+').unwrap_or(&s).to_string()),
    };
    if body.is_empty() || body.starts_with('_') {
        return None;
    }
    let body = no_underscores(&body)?;
    if !body.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    body.parse::<i64>().ok().map(|n| sign * n)
}

pub fn py_float(v: &str) -> Option<f64> {
    let s = unicode_digits(strip_py(v))?;
    let lower = s.to_ascii_lowercase();
    let unsigned = lower.trim_start_matches(['+', '-']);
    if lower.len() - unsigned.len() > 1 {
        return None;
    }
    let neg = lower.starts_with('-');
    let special = match unsigned {
        "inf" | "infinity" => Some(f64::INFINITY),
        "nan" => Some(f64::NAN),
        _ => None,
    };
    if let Some(x) = special {
        return Some(if neg { -x } else { x });
    }
    let body = no_underscores(unsigned)?;
    let valid = {
        let (mant, exp) = match body.split_once('e') {
            Some((m, e)) => (m, Some(e)),
            None => (body.as_str(), None),
        };
        let mant_ok = {
            let (a, b) = mant.split_once('.').unwrap_or((mant, ""));
            let has_dot = mant.contains('.');
            a.chars().all(|c| c.is_ascii_digit())
                && b.chars().all(|c| c.is_ascii_digit())
                && (!a.is_empty() || (has_dot && !b.is_empty()))
        };
        let exp_ok = exp.is_none_or(|e| {
            let e = e.strip_prefix(['+', '-']).unwrap_or(e);
            !e.is_empty() && e.chars().all(|c| c.is_ascii_digit())
        });
        mant_ok && exp_ok
    };
    if !valid {
        return None;
    }
    body.parse::<f64>().ok().map(|x| if neg { -x } else { x })
}

fn check_choice(a: &Act, v: &str) -> Result<(), ArgErr> {
    let choices: Vec<&str> = match a {
        Act::Arg(arg) => arg.choices.to_vec(),
        Act::Cmd => PARSERS.iter().map(|p| p.name).collect(),
        _ => vec![],
    };
    if choices.is_empty() || choices.contains(&v) {
        return Ok(());
    }
    let list: Vec<String> = choices.iter().map(|c| str_repr(c)).collect();
    Err(ArgErr(
        Some(*a),
        format!(
            "invalid choice: {} (choose from {})",
            str_repr(v),
            list.join(", ")
        ),
    ))
}

/// Length of the match of an optional's nargs pattern at the start of `pat` (None = no match).
fn match_optional(n: Nargs, pat: &[u8]) -> Option<usize> {
    let a = pat.iter().take_while(|c| **c == b'A').count();
    match n {
        Nargs::Zero => Some(0),
        Nargs::One => (a >= 1).then_some(1),
        Nargs::Opt => Some(a.min(1)),
        Nargs::Plus => (a >= 1).then_some(a),
    }
}

/// `_match_arguments_partial` for parsers with at most one positional: the count it consumes, or
/// None when it does not match here.
fn match_positional(a: &Act, pat: &[u8]) -> Option<usize> {
    let dashes = |from: usize| pat[from..].iter().take_while(|c| **c == b'-').count();
    let lead = dashes(0);
    match a {
        Act::Cmd => {
            if pat.get(lead) == Some(&b'A') {
                Some(pat.len())
            } else {
                None
            }
        }
        _ => {
            let n = nargs_of(a);
            let has_a = pat.get(lead) == Some(&b'A');
            match n {
                Nargs::One => has_a.then(|| lead + 1 + dashes(lead + 1)),
                Nargs::Opt => Some(if has_a {
                    lead + 1 + dashes(lead + 1)
                } else {
                    lead
                }),
                Nargs::Plus => {
                    if !has_a {
                        return None;
                    }
                    let rest = pat[lead + 1..]
                        .iter()
                        .take_while(|c| **c == b'A' || **c == b'-')
                        .count();
                    Some(lead + 1 + rest)
                }
                Nargs::Zero => Some(lead),
            }
        }
    }
}

enum Flow {
    Exit(Exit),
    Error(ArgErr),
}

impl From<ArgErr> for Flow {
    fn from(e: ArgErr) -> Flow {
        Flow::Error(e)
    }
}

struct State<'a> {
    p: &'a P,
    ns: Map<String, Value>,
    seen: Vec<String>,
    extras: Vec<String>,
    sub: Option<(String, Vec<String>)>,
}

fn default_value(d: &Default) -> Value {
    match d {
        Default::None => Value::Null,
        Default::True => json!(true),
        Default::Int(n) => json!(n),
        Default::Str(s) => json!(s),
        Default::PortEnv => Value::Null,
    }
}

impl State<'_> {
    fn take(&mut self, a: &Act, args: Vec<String>) -> Result<(), Flow> {
        self.seen.push(act_id(a));
        match a {
            Act::Help => {
                return Err(Flow::Exit(Exit {
                    code: 0,
                    stdout: self.p.help.to_string(),
                    stderr: String::new(),
                }));
            }
            Act::Version => {
                return Err(Flow::Exit(Exit {
                    code: 0,
                    stdout: format!("{}\n", crate::VERSION),
                    stderr: String::new(),
                }));
            }
            Act::Cmd => {
                let name = args[0].clone();
                check_choice(a, &name)?;
                self.ns.insert("cmd".into(), json!(name));
                self.sub = Some((name, args[1..].to_vec()));
            }
            Act::Arg(arg) => {
                let v = match arg.kind {
                    Kind::StoreTrue => json!(true),
                    Kind::Store => match arg.nargs {
                        Nargs::Plus => {
                            let mut vs = vec![];
                            for s in &args {
                                let v = convert(a, s)?;
                                check_choice(a, s)?;
                                vs.push(v);
                            }
                            Value::Array(vs)
                        }
                        Nargs::Opt if args.is_empty() => {
                            let d = default_value(&arg.default);
                            if let Value::String(s) = &d {
                                let v = convert(a, s)?;
                                check_choice(a, s)?;
                                v
                            } else {
                                d
                            }
                        }
                        _ => {
                            let v = convert(a, &args[0])?;
                            check_choice(a, &args[0])?;
                            v
                        }
                    },
                };
                self.ns.insert(arg.dest.into(), v);
            }
        }
        Ok(())
    }
}

/// The namespace, the leftover arguments and the sub-command with its arguments.
type Known = (
    Map<String, Value>,
    Vec<String>,
    Option<(String, Vec<String>)>,
);

fn parse_known(p: &P, args: &[String], ns: Map<String, Value>) -> Result<Known, Flow> {
    // pattern
    let mut pattern: Vec<u8> = vec![];
    let mut opt_idx: std::collections::BTreeMap<usize, Vec<Tuple>> =
        std::collections::BTreeMap::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--" {
            pattern.push(b'-');
            pattern.extend(std::iter::repeat_n(b'A', args.len() - i - 1));
            break;
        }
        match p.parse_optional(&args[i]) {
            None => pattern.push(b'A'),
            Some(t) => {
                opt_idx.insert(i, t);
                pattern.push(b'O');
            }
        }
        i += 1;
    }
    let mut st = State {
        p,
        ns,
        seen: vec![],
        extras: vec![],
        sub: None,
    };
    let mut positionals = p.positionals.clone();

    let consume_positionals =
        |st: &mut State, positionals: &mut Vec<Act>, start: usize| -> Result<usize, Flow> {
            let mut start = start;
            if let Some(a) = positionals.first().copied()
                && let Some(n) = match_positional(&a, &pattern[start..])
            {
                let mut taken: Vec<String> = args[start..start + n].to_vec();
                if matches!(a, Act::Cmd) {
                    if pattern[start] == b'-' {
                        taken.remove(0);
                    }
                } else if pattern[start..start + n].contains(&b'-')
                    && let Some(k) = taken.iter().position(|s| s == "--")
                {
                    taken.remove(k);
                }
                start += n;
                st.take(&a, taken)?;
                positionals.remove(0);
            }
            Ok(start)
        };

    let consume_optional = |st: &mut State, start: usize| -> Result<usize, Flow> {
        let tuples = &opt_idx[&start];
        if tuples.len() > 1 {
            let names: Vec<String> = tuples.iter().map(|t| t.1.clone()).collect();
            return Err(ArgErr(
                None,
                format!(
                    "ambiguous option: {} could match {}",
                    args[start],
                    names.join(", ")
                ),
            )
            .into());
        }
        let (mut action, mut option_string, mut sep, mut explicit) = tuples[0].clone();
        let mut todo: Vec<(Act, Vec<String>)> = vec![];
        let stop;
        loop {
            let Some(a) = action else {
                st.extras.push(args[start].clone());
                return Ok(start + 1);
            };
            if let Some(ex) = explicit.clone() {
                let n = nargs_of(&a);
                let arg_count = match_optional(n, b"A");
                let second = option_string.chars().nth(1);
                if arg_count == Some(0) && second != Some('-') && !ex.is_empty() {
                    if sep.as_deref().is_some_and(|s| !s.is_empty()) || ex.starts_with('-') {
                        return Err(ArgErr(
                            Some(a),
                            format!("ignored explicit argument {}", str_repr(&ex)),
                        )
                        .into());
                    }
                    todo.push((a, vec![]));
                    let first: String = ex.chars().take(1).collect();
                    let os = format!("-{first}");
                    if let Some(na) = p.lookup(&os) {
                        action = Some(na);
                        option_string = os;
                        let rest: String = ex.chars().skip(1).collect();
                        if rest.is_empty() {
                            sep = None;
                            explicit = None;
                        } else if let Some(r) = rest.strip_prefix('=') {
                            sep = Some("=".into());
                            explicit = Some(r.into());
                        } else {
                            sep = Some(String::new());
                            explicit = Some(rest);
                        }
                    } else {
                        st.extras.push(format!("-{ex}"));
                        stop = start + 1;
                        break;
                    }
                } else if arg_count == Some(1) {
                    stop = start + 1;
                    todo.push((a, vec![ex]));
                    break;
                } else {
                    return Err(ArgErr(
                        Some(a),
                        format!("ignored explicit argument {}", str_repr(&ex)),
                    )
                    .into());
                }
            } else {
                let s = start + 1;
                let n = nargs_of(&a);
                let Some(count) = match_optional(n, &pattern[s..]) else {
                    let msg = match n {
                        Nargs::One => "expected one argument",
                        Nargs::Opt => "expected at most one argument",
                        _ => "expected at least one argument",
                    };
                    return Err(ArgErr(Some(a), msg.into()).into());
                };
                stop = s + count;
                todo.push((a, args[s..stop].to_vec()));
                break;
            }
        }
        for (a, vs) in todo {
            st.take(&a, vs)?;
        }
        Ok(stop)
    };

    let mut start = 0usize;
    let max_opt = opt_idx.keys().max().map(|m| *m as isize).unwrap_or(-1);
    while (start as isize) <= max_opt {
        let mut next = start;
        while (next as isize) <= max_opt && !opt_idx.contains_key(&next) {
            next += 1;
        }
        if start != next {
            let end = consume_positionals(&mut st, &mut positionals, start)?;
            if end > start {
                start = end;
                continue;
            }
            start = end;
        }
        if !opt_idx.contains_key(&start) {
            st.extras.extend(args[start..next].iter().cloned());
            start = next;
        }
        start = consume_optional(&mut st, start)?;
    }
    let stop = consume_positionals(&mut st, &mut positionals, start)?;
    st.extras
        .extend(args[stop.min(args.len())..].iter().cloned());

    let mut required = vec![];
    let mut all: Vec<Act> = p.acts.iter().map(|(_, a)| *a).collect();
    all.extend(p.positionals.iter().copied());
    // argparse checks in the order actions were added: options and positionals interleaved as
    // declared. Positionals in aiqa's sub-parsers are declared first (init dir, quickstart url).
    let mut ordered: Vec<Act> = vec![];
    ordered.push(Act::Help);
    if p.prog == "aiqa" {
        ordered.extend([Act::Version, Act::Arg(&TOP_CONFIG), Act::Cmd]);
    } else if let Some(sp) = PARSERS
        .iter()
        .find(|x| format!("aiqa {}", x.name) == p.prog)
    {
        ordered.extend(sp.args.iter().map(Act::Arg));
    }
    for a in &ordered {
        if st.seen.contains(&act_id(a)) {
            continue;
        }
        let req = match a {
            Act::Cmd => true,
            Act::Arg(arg) => arg.required || (arg.opts.is_empty() && arg.nargs == Nargs::One),
            _ => false,
        };
        if req {
            required.push(act_name(a));
        }
    }
    if !required.is_empty() {
        return Err(ArgErr(
            None,
            format!(
                "the following arguments are required: {}",
                required.join(", ")
            ),
        )
        .into());
    }
    Ok((st.ns, st.extras, st.sub))
}

fn defaults_of(p: &P) -> Map<String, Value> {
    let mut m = Map::new();
    let mut acts: Vec<Act> = p.acts.iter().map(|(_, a)| *a).collect();
    acts.extend(p.positionals.iter().copied());
    for a in acts {
        if let Act::Arg(arg) = a {
            let v = match arg.default {
                Default::PortEnv => {
                    let raw = std::env::var("PORT").unwrap_or_else(|_| "8090".into());
                    // int("...") at parser build time; a bad PORT crashes the original with ValueError
                    match py_int(&raw) {
                        Some(n) => json!(n),
                        None => json!(raw),
                    }
                }
                Default::None if arg.kind == Kind::StoreTrue => json!(false),
                d => default_value(&d),
            };
            m.insert(arg.dest.into(), v);
        }
    }
    m
}

fn error_exit(p: &P, msg: &str) -> Exit {
    Exit {
        code: 2,
        stdout: String::new(),
        stderr: format!("{}{}: error: {}\n", p.usage, p.prog, msg),
    }
}

fn format_err(e: &ArgErr) -> String {
    match &e.0 {
        Some(a) => format!("argument {}: {}", act_name(a), e.1),
        None => e.1.clone(),
    }
}

/// `p.parse_args(argv)`.
pub fn parse(argv: &[String]) -> Result<Namespace, Exit> {
    let t = top();
    let mut ns = defaults_of(&t);
    ns.insert("cmd".into(), Value::Null);
    let (mut ns, mut extras, subcmd) = match parse_known(&t, argv, ns) {
        Ok(x) => x,
        Err(Flow::Exit(e)) => return Err(e),
        Err(Flow::Error(e)) => return Err(error_exit(&t, &format_err(&e))),
    };
    let cmd = match subcmd {
        Some((name, rest)) => {
            let Some(sp) = PARSERS.iter().find(|p| p.name == name) else {
                return Err(error_exit(&t, "unknown parser"));
            };
            let sp = sub(sp);
            let sns = defaults_of(&sp);
            match parse_known(&sp, &rest, sns) {
                Ok((sns, sx, _)) => {
                    for (k, v) in sns {
                        ns.insert(k, v);
                    }
                    // the top parser's leftovers come first, then the sub-parser's
                    extras.extend(sx);
                }
                Err(Flow::Exit(e)) => return Err(e),
                Err(Flow::Error(e)) => return Err(error_exit(&sp, &format_err(&e))),
            }
            name
        }
        None => String::new(),
    };
    if !extras.is_empty() {
        return Err(error_exit(
            &t,
            &format!("unrecognized arguments: {}", extras.join(" ")),
        ));
    }
    Ok(Namespace { cmd, values: ns })
}
