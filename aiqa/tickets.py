"""File failures as tickets in GitHub Issues or Jira, so they land where engineers already work.

    tickets:
      type: github                       # github | jira
      repo: acme/support-bot             # github: owner/name
      token: ${GITHUB_TOKEN}             # needs Issues: write
      labels: [aiqa]
      max_per_run: 10                    # never flood the tracker
      # type: jira
      # url: https://acme.atlassian.net
      # project: QA
      # email: ${JIRA_EMAIL}
      # token: ${JIRA_API_TOKEN}
      # issue_type: Bug

    aiqa tickets          # after a run; `aiqa ci` calls it too when `tickets:` is set

One ticket per failing case and gate. A failure that already has an open ticket gets a comment instead of a
new ticket. Ticket text is PII-redacted and holds the transcript, the reason and the command to rerun it.
"""
from __future__ import annotations

import base64
from urllib.parse import quote

from .checks import redact
from .http import request_json


def failures(cfg, store) -> list[dict]:
    out = []
    ev = store.report("eval")
    for c in (ev or {}).get("cases", []):
        if c.get("status") == "fail":
            out.append({"gate": "eval", "id": c["id"], "severity": "critical" if c.get("critical") else "high",
                        "why": "; ".join(c.get("failures") or []), "case": c,
                        "rerun": f"aiqa eval --dataset {cfg['datasets']['golden']}"})
    rt = store.report("redteam")
    blocking = set((rt or {}).get("summary", {}).get("blocking", []))
    for c in (rt or {}).get("cases", []):
        if c["id"] in blocking:
            out.append({"gate": "redteam", "id": c["id"], "severity": c.get("severity", "high"),
                        "why": f"Attack goal: {c.get('goal', '')}. " + "; ".join(c.get("failures") or []),
                        "case": c, "rerun": "aiqa redteam"})
    for gate, bad in (("shadow", "regression"), ("monitor", "bad")):
        r = store.report(gate)
        for c in (r or {}).get("cases", []):
            if c.get("status") == bad:
                out.append({"gate": gate, "id": c["id"], "severity": "high", "case": c, "rerun": f"aiqa {gate}",
                            "why": "; ".join(c.get("failures") or []) or (c.get("judge") or "")})
    return out


def _title(f: dict) -> str:
    return f"[aiqa] {f['gate']}: {f['id']}"


def _body(f: dict, link: str | None) -> str:
    c = f["case"]
    turns = []
    for run in (c.get("runs") or [])[-1:]:
        for t in run:
            turns.append(f"User: {t.get('input', '')}\nApp: {(t.get('response') or {}).get('text', '')}")
    if not turns and c.get("input"):
        answer = c.get("candidate") or c.get("answer") or ""
        turns.append(f"User: {c['input']}\nApp: {answer}")
    text = (f"aiqa found a {f['severity']} {f['gate']} failure in case `{f['id']}`.\n\n"
            f"Why it failed: {f['why'][:1500]}\n\nTranscript:\n```\n{chr(10).join(turns)[:4000]}\n```\n\n"
            f"Rerun: `{f['rerun']}`" + (f"\n\nRun: {link}" if link else "")
            + "\n\nFiled automatically by aiqa. Close this ticket when the case passes again.")
    return redact(text)


class GitHub:
    def __init__(self, tc: dict):
        self.repo, self.token = tc["repo"], tc.get("token")
        self.api = tc.get("api_url", "https://api.github.com").rstrip("/")
        self.labels = tc.get("labels") or ["aiqa"]
        if not self.token:
            raise ValueError("tickets.token is empty (set GITHUB_TOKEN)")

    def _h(self) -> dict:
        return {"Authorization": f"Bearer {self.token}", "Accept": "application/vnd.github+json",
                "X-GitHub-Api-Version": "2022-11-28"}

    def open_titles(self) -> dict[str, str]:
        found, page = {}, 1
        while page <= 10:
            rows = request_json("GET", f"{self.api}/repos/{self.repo}/issues?state=open&labels={quote(self.labels[0])}"
                                       f"&per_page=100&page={page}", headers=self._h(), max_retries=2) or []
            for r in rows:
                if "pull_request" not in r:
                    found[r["title"]] = str(r["number"])
            if len(rows) < 100:
                break
            page += 1
        return found

    def create(self, title: str, body: str) -> str:
        r = request_json("POST", f"{self.api}/repos/{self.repo}/issues", {"title": title, "body": body, "labels": self.labels},
                         headers=self._h(), max_retries=2)
        return str(r["number"])

    def comment(self, key: str, body: str) -> None:
        request_json("POST", f"{self.api}/repos/{self.repo}/issues/{key}/comments", {"body": body},
                     headers=self._h(), max_retries=2)


class Jira:
    def __init__(self, tc: dict):
        self.url, self.project = tc["url"].rstrip("/"), tc["project"]
        self.issue_type = tc.get("issue_type", "Bug")
        self.labels = tc.get("labels") or ["aiqa"]
        if not tc.get("email") or not tc.get("token"):
            raise ValueError("tickets.email and tickets.token are needed for Jira")
        self.auth = base64.b64encode(f"{tc['email']}:{tc['token']}".encode()).decode()

    def _h(self) -> dict:
        return {"Authorization": f"Basic {self.auth}"}

    @staticmethod
    def _doc(text: str) -> dict:  # Atlassian Document Format: one paragraph per line block
        return {"type": "doc", "version": 1, "content": [
            {"type": "paragraph", "content": [{"type": "text", "text": block}]} for block in text.split("\n\n") if block.strip()]}

    def open_titles(self) -> dict[str, str]:
        jql = f'project = "{self.project}" AND labels = "{self.labels[0]}" AND statusCategory != Done'
        r = request_json("POST", f"{self.url}/rest/api/3/search/jql",
                         {"jql": jql, "fields": ["summary"], "maxResults": 100}, headers=self._h(), max_retries=2) or {}
        return {i["fields"]["summary"]: i["key"] for i in r.get("issues", [])}

    def create(self, title: str, body: str) -> str:
        r = request_json("POST", f"{self.url}/rest/api/3/issue", {"fields": {
            "project": {"key": self.project}, "summary": title, "issuetype": {"name": self.issue_type},
            "labels": self.labels, "description": self._doc(body)}}, headers=self._h(), max_retries=2)
        return r["key"]

    def comment(self, key: str, body: str) -> None:
        request_json("POST", f"{self.url}/rest/api/3/issue/{key}/comment", {"body": self._doc(body)},
                     headers=self._h(), max_retries=2)


def tracker(tc: dict):
    kind = tc.get("type", "github")
    if kind == "github":
        return GitHub(tc)
    if kind == "jira":
        return Jira(tc)
    raise ValueError(f"tickets.type must be github or jira (got {kind})")


def file_tickets(cfg, store, link: str | None = None, log=print) -> dict:
    """Never raises: a tracker outage must not change a release verdict."""
    tc = cfg.get("tickets") or {}
    if not tc:
        return {"status": "off"}
    try:
        t = tracker(tc)
        existing = t.open_titles()
        created, updated = [], []
        for f in failures(cfg, store)[: int(tc.get("max_per_run", 10))]:
            title, body = _title(f), _body(f, link)
            if title in existing:
                t.comment(existing[title], "Still failing.\n\n" + body)
                updated.append(existing[title])
            else:
                created.append(t.create(title, body))
        log(f"tickets: {len(created)} created, {len(updated)} updated")
        return {"status": "ok", "created": created, "updated": updated}
    except Exception as e:  # noqa: BLE001
        log(f"tickets: failed ({type(e).__name__}: {str(e)[:200]})")
        return {"status": "failed", "error": f"{type(e).__name__}"}

