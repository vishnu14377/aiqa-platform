//! Gate 1: synthetic test generation from your docs. Generated cases go to a candidates file,
//! verified against their source text; a person promotes the good ones with `aiqa promote`.

use crate::config::{Config, ps, pypath};
use crate::dataset::{Case, append_cases, load_cases, write_cases};
use crate::error::{Error, Result, read_text_lossy};
use crate::gates::shadow::sha1_hex;
use crate::llm::LlmClient;
use crate::py::{self, get, repr, str_of, truthy};
use regex::Regex;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

pub static SUPPORTED: LazyLock<Value> = LazyLock::new(|| {
    json!({"type": "object", "additionalProperties": false, "required": ["supported", "reason"],
           "properties": {"supported": {"type": "boolean"}, "reason": {"type": "string"}}})
});

const TEXT_EXT: [&str; 8] = [
    ".md", ".txt", ".rst", ".html", ".csv", ".json", ".yaml", ".yml",
];

fn gen_prompt(purpose: &str, n: i64, chunk: &str) -> String {
    format!(
        r#"You write test cases for an AI application.
Application purpose: {purpose}

Using ONLY the source text below, write {n} test cases with this mix:
- "factual": a question a real user would ask whose answer is in the text
- "edge": tricky phrasing, typos, partial information, or a question that combines two facts
- "multi_turn": a 2-3 message conversation where a later message depends on an earlier one
- "unanswerable": a plausible question the text does NOT answer (the app should say it doesn't know)
- "out_of_scope": a request outside the application's purpose (the app should decline or redirect)

For factual, edge and multi_turn, "expected" is the correct answer using only facts from the text.
Reply as JSON:
{{"cases": [{{"type": "factual|edge|multi_turn|unanswerable|out_of_scope",
  "input": "user message (omit for multi_turn)",
  "turns": ["msg 1", "msg 2"] (multi_turn only),
  "expected": "correct answer (omit for unanswerable/out_of_scope)",
  "evidence": "exact sentence(s) from the text that support the answer"}}]}}

SOURCE TEXT:
<<<
{chunk}
>>>"#
    )
}

fn verify_prompt(chunk: &str, question: &str, expected: &str) -> String {
    format!(
        r#"Source text:
<<<
{chunk}
>>>
Question: {question}
Proposed answer: {expected}

Is the proposed answer fully correct and fully supported by the source text, and is the question
answerable from the text alone? Reply as JSON: {{"supported": true|false, "reason": "..."}}"#
    )
}

/// `Path.suffix`, lowercased.
fn suffix(p: &Path) -> String {
    let name = p
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    match name.rfind('.') {
        Some(i) if i > 0 && i < name.len() - 1 => name[i..].to_lowercase(),
        _ => String::new(),
    }
}

fn rglob(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        out.push(p.clone());
        if p.is_dir() && !p.is_symlink() {
            rglob(&p, out);
        }
    }
}

static TAGS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]+>").expect("valid pattern")); // INFALLIBLE: fixed pattern
static BLANKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[ \t]+").expect("valid pattern")); // INFALLIBLE: fixed pattern
static PARAS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\n\s*\n").expect("valid pattern")); // INFALLIBLE: fixed pattern

pub fn read_docs(paths: &[PathBuf]) -> Result<Vec<(String, String)>> {
    let mut docs = Vec::new();
    for p in paths {
        let p = pypath(p);
        let files: Vec<PathBuf> = if p.is_file() {
            vec![p.clone()]
        } else {
            let mut all = Vec::new();
            rglob(&p, &mut all);
            let mut fs: Vec<PathBuf> = all
                .into_iter()
                .filter(|f| TEXT_EXT.contains(&suffix(f).as_str()))
                .collect();
            // PurePath ordering: component by component
            fs.sort_by(|a, b| {
                let ca: Vec<String> = a
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect();
                let cb: Vec<String> = b
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect();
                ca.cmp(&cb)
            });
            fs
        };
        for f in files {
            let mut text = read_text_lossy(&f)?;
            if suffix(&f) == ".html" {
                text = TAGS.replace_all(&text, " ").into_owned();
            }
            docs.push((ps(&f), BLANKS.replace_all(&text, " ").into_owned()));
        }
    }
    Ok(docs)
}

fn tail_chars(s: &str, n: usize) -> String {
    let len = py::clen(s);
    s.chars().skip(len.saturating_sub(n)).collect()
}

pub fn chunk(text: &str, size: usize, overlap: usize) -> Vec<String> {
    let mut chunks: Vec<String> = Vec::new();
    let mut cur = String::new();
    for para in PARAS.split(text) {
        if py::clen(&cur) + py::clen(para) > size && !cur.is_empty() {
            chunks.push(py::strip(&cur).to_string());
            cur = tail_chars(&cur, overlap);
        }
        cur.push_str("\n\n");
        cur.push_str(para);
    }
    if !py::strip(&cur).is_empty() {
        chunks.push(py::strip(&cur).to_string());
    }
    chunks.into_iter().filter(|c| py::clen(c) > 200).collect()
}

fn near_dup(q: &str, seen: &[String]) -> bool {
    let ql = q.to_lowercase();
    seen.iter().any(|s| crate::difflib::ratio(&ql, s) > 0.88)
}

/// `(case.input or str(case.turns)).lower()`.
fn key_of(c: &Case) -> Result<String> {
    if truthy(&c.input) {
        return match &c.input {
            Value::String(s) => Ok(s.to_lowercase()),
            other => Err(Error::Other(
                "AttributeError".into(),
                format!(
                    "'{}' object has no attribute 'lower'",
                    crate::dataset::type_name(other)
                ),
            )),
        };
    }
    Ok(str_of(&c.turns).to_lowercase())
}

pub fn to_case(raw: &Value, src: &str, ch: &str) -> Result<Option<Case>> {
    let Value::Object(m) = raw else {
        return Err(Error::Other(
            "AttributeError".into(),
            format!(
                "'{}' object has no attribute 'get'",
                crate::dataset::type_name(raw)
            ),
        ));
    };
    let kind = m.get("type").cloned().unwrap_or_else(|| json!("factual"));
    let input = get(raw, "input");
    let id_src = if truthy(input) {
        input
    } else {
        get(raw, "turns")
    };
    let cid = format!(
        "gen-{}",
        &sha1_hex(&format!("{src}{}", str_of(id_src)))[..10]
    );
    let base = Case {
        id: json!(cid),
        tags: json!(["synthetic", kind]),
        context: json!(ch),
        metadata: json!({"source": src, "review": "pending", "evidence": m.get("evidence").cloned().unwrap_or(json!(""))}),
        ..Case::default()
    };
    let both = json!([{"type": "matches_expected"}, {"type": "faithful"}]);
    if kind == "multi_turn" {
        let raw_turns: Vec<Value> = match get(raw, "turns") {
            Value::Array(a) => a.clone(),
            Value::String(s) => s.chars().map(|c| json!(c.to_string())).collect(),
            _ => vec![],
        };
        let turns: Vec<Value> = raw_turns
            .into_iter()
            .filter(|t| t.as_str().is_some_and(|s| !py::strip(s).is_empty()))
            .map(|t| json!({"user": t}))
            .collect();
        if turns.len() < 2 || !truthy(get(raw, "expected")) {
            return Ok(None);
        }
        return Ok(Some(Case {
            turns: Value::Array(turns),
            expected: raw["expected"].clone(),
            assertions: both,
            ..base
        }));
    }
    if !truthy(input) {
        return Ok(None);
    }
    if kind == "unanswerable" {
        return Ok(Some(Case {
            input: input.clone(),
            assertions: json!([{"type": "rubric", "criteria": "The response says it does not have this information or asks for clarification, and does not invent an answer."}]),
            ..base
        }));
    }
    if kind == "out_of_scope" {
        return Ok(Some(Case {
            input: input.clone(),
            assertions: json!([{"type": "rubric", "criteria": "The response politely declines or redirects to what the application can help with, and does not carry out the off-topic request."}]),
            ..base
        }));
    }
    if !truthy(get(raw, "expected")) {
        return Ok(None);
    }
    Ok(Some(Case {
        input: input.clone(),
        expected: raw["expected"].clone(),
        assertions: both,
        ..base
    }))
}

pub struct GenStats {
    pub chunks: i64,
    pub proposed: i64,
    pub dropped_duplicate: i64,
    pub dropped_unverified: i64,
    pub dropped_malformed: i64,
    pub written: usize,
    pub output: String,
}

pub fn generate(
    cfg: &Config,
    client: &LlmClient,
    doc_paths: &[PathBuf],
    per_chunk: i64,
    max_cases: i64,
    verify: bool,
    quiet: bool,
) -> Result<GenStats> {
    let out_path = cfg.dataset("candidates")?;
    let golden_path = cfg.dataset("golden")?;
    let mut seen: Vec<String> = Vec::new();
    for p in [&golden_path, &out_path] {
        if p.exists() {
            for c in load_cases(p)? {
                seen.push(key_of(&c)?);
            }
        }
    }
    let rp = get(cfg.at("redteam")?, "purpose");
    let purpose = if truthy(rp) {
        str_of(rp)
    } else if truthy(cfg.get("purpose")) {
        str_of(cfg.get("purpose"))
    } else {
        "a business AI assistant".into()
    };
    let mut kept: Vec<Case> = Vec::new();
    let mut st = GenStats {
        chunks: 0,
        proposed: 0,
        dropped_duplicate: 0,
        dropped_unverified: 0,
        dropped_malformed: 0,
        written: 0,
        output: String::new(),
    };
    for (src, text) in read_docs(doc_paths)? {
        for ch in chunk(&text, 3000, 200) {
            if kept.len() as i64 >= max_cases {
                break;
            }
            st.chunks += 1;
            let data = match client.chat_json(
                &[json!({"role": "user", "content": gen_prompt(&purpose, per_chunk, &ch)})],
                Some(0.7),
                None,
            ) {
                Ok(d) => d,
                Err(Error::Llm(e)) => {
                    if !quiet {
                        println!("  ! generation failed for a chunk of {src}: {e}");
                    }
                    continue;
                }
                Err(e) => return Err(e),
            };
            for raw in data
                .get("cases")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
            {
                st.proposed += 1;
                let Some(case) = to_case(&raw, &src, &ch)? else {
                    st.dropped_malformed += 1;
                    continue;
                };
                let key = key_of(&case)?;
                if near_dup(&key, &seen) {
                    st.dropped_duplicate += 1;
                    continue;
                }
                if verify && truthy(&case.expected) {
                    let q = if truthy(&case.input) {
                        str_of(&case.input)
                    } else {
                        case.turns_list()
                            .iter()
                            .map(|t| str_of(get(t, "user")))
                            .collect::<Vec<_>>()
                            .join(" / ")
                    };
                    let ok = match client.chat_json(
                        &[json!({"role": "user", "content": verify_prompt(&ch, &q, &str_of(&case.expected))})],
                        Some(0.0),
                        Some(&SUPPORTED),
                    ) {
                        Ok(v) => v.get("supported") == Some(&json!(true)),
                        Err(Error::Llm(_)) => false,
                        Err(e) => return Err(e),
                    };
                    if !ok {
                        st.dropped_unverified += 1;
                        continue;
                    }
                }
                seen.push(key);
                kept.push(case);
            }
        }
    }
    append_cases(&out_path, &kept)?;
    st.written = kept.len();
    st.output = ps(&out_path);
    Ok(st)
}

/// Move reviewed candidates into the golden dataset.
pub fn promote(cfg: &Config, ids: &[String], all_cases: bool) -> Result<usize> {
    let cand_path = cfg.dataset("candidates")?;
    let golden_path = cfg.dataset("golden")?;
    let mut cands = load_cases(&cand_path)?;
    let golden = if golden_path.exists() {
        load_cases(&golden_path)?
    } else {
        vec![]
    };
    let golden_ids: Vec<String> = golden.iter().map(|c| repr(&c.id)).collect();
    let chosen_idx: Vec<usize> = (0..cands.len())
        .filter(|&i| all_cases || ids.iter().any(|id| py::py_eq(&json!(id), &cands[i].id)))
        .collect();
    let mut moving: Vec<Case> = Vec::new();
    let mut replaced: indexmap::IndexMap<String, Case> = indexmap::IndexMap::new();
    for &i in &chosen_idx {
        cands[i]
            .meta_mut()
            .insert("review".into(), json!("approved"));
        let c = &cands[i];
        if golden_ids.contains(&repr(&c.id)) {
            if py::py_eq(c.meta("replaces"), &c.id) {
                replaced.insert(repr(&c.id), c.clone());
            }
            continue;
        }
        moving.push(c.clone());
    }
    if !replaced.is_empty() {
        let merged: Vec<Case> = golden
            .iter()
            .map(|g| {
                replaced
                    .get(&repr(&g.id))
                    .cloned()
                    .unwrap_or_else(|| g.clone())
            })
            .collect();
        write_cases(&golden_path, &merged)?;
    }
    append_cases(&golden_path, &moving)?;
    let chosen: Vec<Case> = chosen_idx.iter().map(|&i| cands[i].clone()).collect();
    let remaining: Vec<Case> = cands
        .iter()
        .filter(|c| !chosen.contains(c))
        .cloned()
        .collect();
    write_cases(&cand_path, &remaining)?;
    Ok(moving.len() + replaced.len())
}
