//! File failures as tickets in GitHub Issues or Jira, so they land where engineers already work.

use crate::checks::redact;
use crate::config::Config;
use crate::error::{Error, Result};
use crate::http::request_json;
use crate::judge::py_int;
use crate::py::{self, get, str_of, truthy};
use crate::server::Store;
use base64::Engine;
use serde_json::{Value, json};

/// `urllib.parse.quote` (safe="/").
pub fn quote(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-' | b'~' | b'/' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn join_failures(c: &Value) -> String {
    let f = get(c, "failures");
    if truthy(f) {
        f.as_array()
            .map(|a| a.iter().map(str_of).collect::<Vec<_>>().join("; "))
            .unwrap_or_default()
    } else {
        String::new()
    }
}

fn key<'a>(c: &'a Value, k: &str) -> Result<&'a Value> {
    c.get(k).ok_or_else(|| Error::key(k))
}

pub fn failures(cfg: &Config, store: &Store) -> Result<Vec<Value>> {
    let mut out = Vec::new();
    let cases_of = |r: &Option<Value>| {
        r.as_ref()
            .map(|r| get(r, "cases").as_array().cloned().unwrap_or_default())
            .unwrap_or_default()
    };
    let ev = store.report("eval");
    for c in cases_of(&ev) {
        if get(&c, "status") == "fail" {
            let golden = key(cfg.at("datasets")?, "golden")?;
            out.push(json!({"gate": "eval", "id": key(&c, "id")?,
                            "severity": if truthy(get(&c, "critical")) { "critical" } else { "high" },
                            "why": join_failures(&c), "case": c,
                            "rerun": format!("aiqa eval --dataset {}", str_of(golden))}));
        }
    }
    let rt = store.report("redteam");
    let blocking: Vec<Value> = rt
        .as_ref()
        .map(|r| {
            get(get(r, "summary"), "blocking")
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .unwrap_or_default();
    for c in cases_of(&rt) {
        let id = key(&c, "id")?.clone();
        if blocking.iter().any(|b| py::py_eq(b, &id)) {
            let why = format!(
                "Attack goal: {}. {}",
                str_of(c.get("goal").unwrap_or(&json!(""))),
                join_failures(&c)
            );
            out.push(json!({"gate": "redteam", "id": id, "severity": c.get("severity").cloned().unwrap_or(json!("high")),
                            "why": why, "case": c, "rerun": "aiqa redteam"}));
        }
    }
    for (gate, bad) in [("shadow", "regression"), ("monitor", "bad")] {
        for c in cases_of(&store.report(gate)) {
            if get(&c, "status") == bad {
                let mut why = join_failures(&c);
                if why.is_empty() {
                    why = if truthy(get(&c, "judge")) {
                        str_of(&c["judge"])
                    } else {
                        String::new()
                    };
                }
                out.push(
                    json!({"gate": gate, "id": key(&c, "id")?, "severity": "high", "case": c,
                                "rerun": format!("aiqa {gate}"), "why": why}),
                );
            }
        }
    }
    Ok(out)
}

fn title(f: &Value) -> String {
    format!("[aiqa] {}: {}", str_of(&f["gate"]), str_of(&f["id"]))
}

fn body(f: &Value, link: Option<&str>) -> String {
    let c = &f["case"];
    let mut turns: Vec<String> = Vec::new();
    if let Some(runs) = get(c, "runs").as_array()
        && let Some(run) = runs.last()
    {
        for t in run.as_array().cloned().unwrap_or_default() {
            let input = t.get("input").map(str_of).unwrap_or_default();
            let resp = get(&t, "response");
            let text = if truthy(resp) {
                resp.get("text").map(str_of).unwrap_or_default()
            } else {
                String::new()
            };
            turns.push(format!("User: {input}\nApp: {text}"));
        }
    }
    if turns.is_empty() && truthy(get(c, "input")) {
        let answer = if truthy(get(c, "candidate")) {
            str_of(&c["candidate"])
        } else if truthy(get(c, "answer")) {
            str_of(&c["answer"])
        } else {
            String::new()
        };
        turns.push(format!("User: {}\nApp: {answer}", str_of(&c["input"])));
    }
    let mut text = format!(
        "aiqa found a {} {} failure in case `{}`.\n\nWhy it failed: {}\n\nTranscript:\n```\n{}\n```\n\nRerun: `{}`",
        str_of(&f["severity"]),
        str_of(&f["gate"]),
        str_of(&f["id"]),
        py::head(&str_of(&f["why"]), 1500),
        py::head(&turns.join("\n"), 4000),
        str_of(&f["rerun"])
    );
    if let Some(l) = link.filter(|l| !l.is_empty()) {
        text.push_str(&format!("\n\nRun: {l}"));
    }
    text.push_str("\n\nFiled automatically by aiqa. Close this ticket when the case passes again.");
    redact(&text)
}

enum Tracker {
    GitHub {
        repo: String,
        token: String,
        api: String,
        labels: Vec<Value>,
    },
    Jira {
        url: String,
        project: String,
        issue_type: String,
        labels: Vec<Value>,
        auth: String,
    },
}

fn labels_of(tc: &Value) -> Vec<Value> {
    let l = get(tc, "labels");
    if truthy(l) {
        l.as_array().cloned().unwrap_or_else(|| vec![l.clone()])
    } else {
        vec![json!("aiqa")]
    }
}

fn doc(text: &str) -> Value {
    let content: Vec<Value> = text
        .split("\n\n")
        .filter(|b| !py::strip(b).is_empty())
        .map(|b| json!({"type": "paragraph", "content": [{"type": "text", "text": b}]}))
        .collect();
    json!({"type": "doc", "version": 1, "content": content})
}

impl Tracker {
    fn new(tc: &Value) -> Result<Tracker> {
        let kind = tc.get("type").cloned().unwrap_or(json!("github"));
        if kind == "github" {
            let repo = str_of(key(tc, "repo")?);
            let token = get(tc, "token");
            let api = tc
                .get("api_url")
                .map(str_of)
                .unwrap_or_else(|| "https://api.github.com".into());
            let labels = labels_of(tc);
            if !truthy(token) {
                return Err(Error::Value(
                    "tickets.token is empty (set GITHUB_TOKEN)".into(),
                ));
            }
            return Ok(Tracker::GitHub {
                repo,
                token: str_of(token),
                api: api.trim_end_matches('/').into(),
                labels,
            });
        }
        if kind == "jira" {
            let url = str_of(key(tc, "url")?).trim_end_matches('/').to_string();
            let project = str_of(key(tc, "project")?);
            let issue_type = tc
                .get("issue_type")
                .map(str_of)
                .unwrap_or_else(|| "Bug".into());
            let labels = labels_of(tc);
            if !truthy(get(tc, "email")) || !truthy(get(tc, "token")) {
                return Err(Error::Value(
                    "tickets.email and tickets.token are needed for Jira".into(),
                ));
            }
            let auth = base64::engine::general_purpose::STANDARD.encode(format!(
                "{}:{}",
                str_of(&tc["email"]),
                str_of(&tc["token"])
            ));
            return Ok(Tracker::Jira {
                url,
                project,
                issue_type,
                labels,
                auth,
            });
        }
        Err(Error::Value(format!(
            "tickets.type must be github or jira (got {})",
            str_of(&kind)
        )))
    }

    fn headers(&self) -> Vec<(String, String)> {
        match self {
            Tracker::GitHub { token, .. } => vec![
                ("Authorization".into(), format!("Bearer {token}")),
                ("Accept".into(), "application/vnd.github+json".into()),
                ("X-GitHub-Api-Version".into(), "2022-11-28".into()),
            ],
            Tracker::Jira { auth, .. } => vec![("Authorization".into(), format!("Basic {auth}"))],
        }
    }

    fn open_titles(&self) -> Result<Vec<(String, String)>> {
        let h = self.headers();
        let mut found: Vec<(String, String)> = Vec::new();
        let mut put = |k: String, v: String| {
            if let Some(slot) = found.iter_mut().find(|(fk, _)| *fk == k) {
                slot.1 = v;
            } else {
                found.push((k, v));
            }
        };
        match self {
            Tracker::GitHub {
                repo, api, labels, ..
            } => {
                for page in 1..=10 {
                    let url = format!(
                        "{api}/repos/{repo}/issues?state=open&labels={}&per_page=100&page={page}",
                        quote(&str_of(&labels[0]))
                    );
                    let rows = request_json("GET", &url, None, &h, 60.0, 2)?;
                    let rows = if truthy(&rows) {
                        rows.as_array().cloned().unwrap_or_default()
                    } else {
                        vec![]
                    };
                    for r in &rows {
                        if r.get("pull_request").is_none() {
                            put(str_of(key(r, "title")?), str_of(key(r, "number")?));
                        }
                    }
                    if rows.len() < 100 {
                        break;
                    }
                }
            }
            Tracker::Jira {
                url,
                project,
                labels,
                ..
            } => {
                let jql = format!(
                    "project = \"{project}\" AND labels = \"{}\" AND statusCategory != Done",
                    str_of(&labels[0])
                );
                let r = request_json(
                    "POST",
                    &format!("{url}/rest/api/3/search/jql"),
                    Some(&json!({"jql": jql, "fields": ["summary"], "maxResults": 100})),
                    &h,
                    60.0,
                    2,
                )?;
                for i in get(&r, "issues").as_array().cloned().unwrap_or_default() {
                    put(
                        str_of(key(key(&i, "fields")?, "summary")?),
                        str_of(key(&i, "key")?),
                    );
                }
            }
        }
        Ok(found)
    }

    fn create(&self, title: &str, body: &str) -> Result<String> {
        let h = self.headers();
        match self {
            Tracker::GitHub {
                repo, api, labels, ..
            } => {
                let r = request_json(
                    "POST",
                    &format!("{api}/repos/{repo}/issues"),
                    Some(&json!({"title": title, "body": body, "labels": labels})),
                    &h,
                    60.0,
                    2,
                )?;
                Ok(str_of(key(&r, "number")?))
            }
            Tracker::Jira {
                url,
                project,
                issue_type,
                labels,
                ..
            } => {
                let r = request_json(
                    "POST",
                    &format!("{url}/rest/api/3/issue"),
                    Some(
                        &json!({"fields": {"project": {"key": project}, "summary": title,
                                                             "issuetype": {"name": issue_type}, "labels": labels,
                                                             "description": doc(body)}}),
                    ),
                    &h,
                    60.0,
                    2,
                )?;
                Ok(str_of(key(&r, "key")?))
            }
        }
    }

    fn comment(&self, k: &str, body: &str) -> Result<()> {
        let h = self.headers();
        match self {
            Tracker::GitHub { repo, api, .. } => {
                request_json(
                    "POST",
                    &format!("{api}/repos/{repo}/issues/{k}/comments"),
                    Some(&json!({"body": body})),
                    &h,
                    60.0,
                    2,
                )?;
            }
            Tracker::Jira { url, .. } => {
                request_json(
                    "POST",
                    &format!("{url}/rest/api/3/issue/{k}/comment"),
                    Some(&json!({"body": doc(body)})),
                    &h,
                    60.0,
                    2,
                )?;
            }
        }
        Ok(())
    }
}

/// Never fails: a tracker outage must not change a release verdict.
pub fn file_tickets(cfg: &Config, store: &Store, link: Option<&str>) -> Value {
    let tc = cfg.get("tickets");
    if !truthy(tc) {
        return json!({"status": "off"});
    }
    let run = || -> Result<Value> {
        let t = Tracker::new(tc)?;
        let existing = t.open_titles()?;
        let mut created: Vec<String> = Vec::new();
        let mut updated: Vec<String> = Vec::new();
        let max = py_int(tc.get("max_per_run").unwrap_or(&json!(10)))?;
        let all = failures(cfg, store)?;
        let take = if max < 0 {
            all.len().saturating_sub(max.unsigned_abs() as usize)
        } else {
            (max as usize).min(all.len())
        };
        for f in all.iter().take(take) {
            let (ti, bo) = (title(f), body(f, link));
            if let Some((_, k)) = existing.iter().find(|(et, _)| *et == ti) {
                t.comment(k, &format!("Still failing.\n\n{bo}"))?;
                updated.push(k.clone());
            } else {
                created.push(t.create(&ti, &bo)?);
            }
        }
        println!(
            "tickets: {} created, {} updated",
            created.len(),
            updated.len()
        );
        Ok(json!({"status": "ok", "created": created, "updated": updated}))
    };
    match run() {
        Ok(v) => v,
        Err(e) => {
            let msg: String = e.to_string().chars().take(200).collect();
            println!("tickets: failed ({}: {msg})", e.type_name());
            json!({"status": "failed", "error": e.type_name()})
        }
    }
}
