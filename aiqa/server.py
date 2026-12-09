"""aiqa dashboard: a small JSON API over the reports and review queue, plus the web UI.

    aiqa serve --port 8090                 # local; binds 127.0.0.1, everyone is admin
    aiqa serve --host 0.0.0.0 --token $T   # writes need the bearer token
    access: {mode: iap, ...} in qa.yaml    # Cloud Run behind IAP: Google sign-in and roles (see access.py)
    aiqa export-site --out site/           # static, read-only snapshot for GitHub Pages or a GCS bucket

API (all JSON; roles in brackets, viewer can read everything):
  GET  /api/me                       who is signed in and their role
  GET  /api/executive                business view: verdict, risks, OWASP coverage, value
  GET  /api/overview                 latest result per gate + cost + project
  GET  /api/report/<gate>            full latest report for one gate
  GET  /api/history                  one row per past run: gate, time, passed, headline numbers
  GET  /api/portfolio                every app in `portfolio:` with its verdict and trend
  GET  /api/candidates               the human review queue
  GET  /api/golden                   the approved test set
  GET  /api/labeling                 real answers to grade, with aiqa's own verdict
  GET  /api/labels/stats             how often people agree with aiqa
  GET  /api/audit                    the human decision log
  POST /api/candidates/promote       {"ids": [...]}         [reviewer] moves cases into the golden set
  POST /api/candidates/reject        {"ids": [...]}         [reviewer] removes cases from the queue
  POST /api/candidates/add           {"case": {...}}        [reviewer] proposes a new or changed test
  POST /api/labels                   {"id", "label", "reason"}  [reviewer] grades one answer
  POST /api/signoff                  {"decision", "note"}   [admin] records the release decision
Every write is recorded in reports/audit_log.jsonl with the person's identity.
"""
from __future__ import annotations

import json
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from importlib import resources
from pathlib import Path

from .dataset import load_cases, write_cases

GATES = ["eval", "redteam", "shadow", "monitor", "compare", "agent", "calibrate"]


def _read(p: Path):
    try:
        return json.loads(p.read_text())
    except (OSError, json.JSONDecodeError):
        return None


def headline(r: dict) -> dict:
    s = r.get("summary", {})
    g = r.get("gate")
    if g == "eval":
        return {"pass_rate": s.get("pass_rate"), "total": s.get("total"), "failed": s.get("failed")}
    if g == "redteam":
        return {"total": s.get("total"), "breached": s.get("breached"), "blocking": len(s.get("blocking", []))}
    if g == "shadow":
        return {"total": s.get("total"), "regressions": s.get("regressions"), "regression_rate": s.get("regression_rate")}
    if g == "calibrate":
        return {"agreement": s.get("agreement"), "false_pass_rate": s.get("false_pass_rate"), "total": s.get("total")}
    if g == "monitor":
        return {"quality_rate": s.get("quality_rate"), "total": s.get("total"), "safety_flags": s.get("safety_flags")}
    if g == "compare":
        return {"recommendation": (s.get("recommendation") or {}).get("decision"), "variants": len(s.get("variants", []))}
    if g == "agent":
        return {"triaged": len(s.get("triage", [])), "new_tests": len(s.get("new_test_candidates", []))}
    return {}


class Store:
    def __init__(self, cfg):
        self.cfg = cfg
        self.reports = cfg.reports_dir

    def overview(self) -> dict:
        gates = {}
        total_cost = 0.0
        for g in GATES:
            r = _read(self.reports / f"{g}.json")
            if not r:
                continue
            cost = (r.get("meta") or {}).get("cost", {}).get("total_usd") or 0
            total_cost += cost
            gates[g] = {"passed": r["passed"], "reasons": r.get("reasons", []), "headline": headline(r),
                        "finished_at": (r.get("meta") or {}).get("finished_at"), "cost_usd": cost,
                        "git_sha": (r.get("meta") or {}).get("git_sha"), "judge_model": (r.get("meta") or {}).get("judge_model")}
        cand = self.candidates()
        return {"project": self.cfg["project"], "purpose": self.cfg.get("purpose") or self.cfg["redteam"].get("purpose"),
                "gates": gates, "cost_usd_latest_runs": round(total_cost, 4), "review_queue": len(cand),
                "merge_ready": bool(gates) and all(gates[g]["passed"] for g in ("eval", "redteam") if g in gates)
                and {"eval", "redteam"} <= set(gates)}

    def report(self, gate: str) -> dict | None:
        return _read(self.reports / f"{gate}.json") if gate in GATES else None

    def history(self) -> list[dict]:
        rows = []
        for p in sorted((self.reports / "history").glob("*.json")):
            r = _read(p)
            if r:
                rows.append({"gate": r.get("gate"), "finished_at": (r.get("meta") or {}).get("finished_at"),
                             "passed": r.get("passed"), "git_sha": (r.get("meta") or {}).get("git_sha"),
                             "cost_usd": (r.get("meta") or {}).get("cost", {}).get("total_usd"), **headline(r)})
        return rows

    def candidates(self) -> list[dict]:
        p = self.cfg.path(self.cfg["datasets"]["candidates"])
        if not p.exists():
            return []
        return [c.to_dict() for c in load_cases(p)]

    def golden(self) -> list[dict]:
        p = self.cfg.path(self.cfg["datasets"]["golden"])
        return [c.to_dict() for c in load_cases(p)] if p.exists() else []

    def promote(self, ids: list[str]) -> int:
        from .gates.generate import promote
        return promote(self.cfg, ids)

    def reject(self, ids: list[str]) -> int:
        p = self.cfg.path(self.cfg["datasets"]["candidates"])
        cases = load_cases(p)
        keep = [c for c in cases if c.id not in set(ids)]
        write_cases(p, keep)
        return len(cases) - len(keep)


def ui_html() -> str:
    return resources.files("aiqa").joinpath("web/index.html").read_text()


def _case_from_form(body: dict, user: str) -> "Case":
    """A test written in the dashboard's form. Validated like any dataset row; lands in the review queue."""
    import re
    import time
    from .dataset import case_from_dict
    d = dict(body.get("case") or {})
    turns = [t for t in (d.pop("turns_text", "") or "").split("\n") if t.strip()]
    if turns and len(turns) > 1:
        d["turns"] = [{"user": t.strip()} for t in turns]
        d.pop("input", None)
    elif turns and not d.get("input"):
        d["input"] = turns[0].strip()
    checks = list(d.get("assertions") or [])
    for word in [w.strip() for w in (d.pop("must_contain", "") or "").split(",") if w.strip()]:
        checks.append({"type": "contains", "value": word})
    for word in [w.strip() for w in (d.pop("must_not_contain", "") or "").split(",") if w.strip()]:
        checks.append({"type": "not_contains", "value": word})
    rubric = (d.pop("rubric", "") or "").strip()
    if rubric:
        checks.append({"type": "rubric", "criteria": rubric})
    if d.get("expected"):
        checks.append({"type": "matches_expected"})
    d["assertions"] = checks
    if isinstance(d.get("tags"), str):
        d["tags"] = [t.strip() for t in d["tags"].split(",") if t.strip()]
    if not d.get("id"):
        seed = d.get("input") or (d.get("turns") or [{}])[0].get("user", "case")
        d["id"] = "ui-" + (re.sub(r"[^a-z0-9]+", "-", seed.lower()).strip("-")[:40] or "case") + f"-{int(time.time()) % 100000}"
    meta = dict(d.get("metadata") or {})
    meta.update({"source": "dashboard", "author": user, "review": "pending"})
    if body.get("replaces"):
        meta["replaces"] = str(body["replaces"])
        d["id"] = str(body["replaces"])
    d["metadata"] = meta
    if not checks:
        raise ValueError("add at least one check: expected answer, rubric, or words that must (not) appear")
    return case_from_dict(d)


def serve(cfg, host: str = "127.0.0.1", port: int = 8090, token: str | None = None) -> None:
    from . import audit, labeling
    from .access import Access, Denied
    from .dataset import append_cases
    store = Store(cfg)
    access = Access(cfg, token)
    needs = {"/api/candidates/promote": "reviewer", "/api/candidates/reject": "reviewer",
             "/api/candidates/add": "reviewer", "/api/labels": "reviewer", "/api/signoff": "admin"}

    class H(BaseHTTPRequestHandler):
        def _send(self, code: int, body, ctype="application/json"):
            data = body.encode() if isinstance(body, str) else json.dumps(body, default=str).encode()
            self.send_response(code)
            self.send_header("Content-Type", ctype)
            self.send_header("Content-Length", str(len(data)))
            self.send_header("Cache-Control", "no-store")
            self.send_header("X-Content-Type-Options", "nosniff")
            self.send_header("X-Frame-Options", "DENY")
            self.send_header("Content-Security-Policy", "default-src 'self'; style-src 'self' 'unsafe-inline'; script-src 'self' 'unsafe-inline'")
            self.end_headers()
            self.wfile.write(data)

        def _who(self):
            try:
                return access.identify(self.headers)
            except Denied as e:
                self._send(e.code, {"error": str(e)})
                return None

        def do_GET(self):  # noqa: N802
            path = self.path.split("?")[0]
            if path == "/healthz":
                return self._send(200, {"ok": True})
            who = self._who()
            if not who:
                return None
            if path in ("/", "/index.html"):
                return self._send(200, ui_html(), "text/html; charset=utf-8")
            if path == "/api/me":
                return self._send(200, {"user": who[0], "role": who[1], "mode": access.mode})
            if path == "/api/overview":
                return self._send(200, store.overview())
            if path == "/api/executive":
                from .summary import executive
                return self._send(200, executive(cfg))
            if path == "/api/history":
                return self._send(200, store.history())
            if path == "/api/portfolio":
                from .portfolio import portfolio
                return self._send(200, portfolio(cfg))
            if path == "/api/candidates":
                return self._send(200, store.candidates())
            if path == "/api/golden":
                return self._send(200, store.golden())
            if path == "/api/labeling":
                return self._send(200, labeling.queue(cfg, store))
            if path == "/api/labels/stats":
                return self._send(200, labeling.stats(cfg))
            if path == "/api/audit":
                return self._send(200, audit.read(cfg, 500))
            if path.startswith("/api/report/"):
                r = store.report(path.rsplit("/", 1)[-1])
                return self._send(200 if r else 404, r or {"error": "no report yet"})
            return self._send(404, {"error": "not found"})

        def do_POST(self):  # noqa: N802
            who = self._who()
            if not who:
                return None
            user, role = who
            path = self.path.split("?")[0]
            if path not in needs:
                return self._send(404, {"error": "not found"})
            if not access.allows(role, needs[path]):
                if access.mode == "token" and role == "viewer":
                    return self._send(401, {"error": "reviewer token required"})
                return self._send(403, {"error": f"{user} is a {role}; this needs the {needs[path]} role"})
            try:
                body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"{}")
                if not isinstance(body, dict):
                    raise AttributeError
                ids = [str(i) for i in body.get("ids", [])]
            except (json.JSONDecodeError, AttributeError, ValueError):
                return self._send(400, {"error": "bad JSON"})
            try:
                if path == "/api/candidates/promote":
                    n = store.promote(ids)
                    audit.record(cfg, user, "promote", {"ids": ids, "promoted": n}, role)
                    return self._send(200, {"promoted": n})
                if path == "/api/candidates/reject":
                    n = store.reject(ids)
                    audit.record(cfg, user, "reject", {"ids": ids, "rejected": n}, role)
                    return self._send(200, {"rejected": n})
                if path == "/api/candidates/add":
                    case = _case_from_form(body, user)
                    append_cases(cfg.path(cfg["datasets"]["candidates"]), [case])
                    audit.record(cfg, user, "propose_test", {"id": case.id, "replaces": case.metadata.get("replaces")}, role)
                    return self._send(200, {"id": case.id})
                if path == "/api/labels":
                    row = labeling.add_label(cfg, store, str(body.get("id", "")), str(body.get("label", "")),
                                             str(body.get("reason", ""))[:1000], user)
                    audit.record(cfg, user, "label", {"id": row["id"], "label": row["label"], "aiqa": row["aiqa_verdict"]}, role)
                    return self._send(200, labeling.stats(cfg))
                if path == "/api/signoff":
                    decision = str(body.get("decision", ""))
                    if decision not in ("ship", "hold"):
                        return self._send(400, {"error": "decision must be ship or hold"})
                    from .summary import executive
                    x = executive(cfg)
                    row = audit.record(cfg, user, "signoff", {"decision": decision, "note": str(body.get("note", ""))[:500],
                                                              "verdict_at_signoff": x["verdict"]}, role)
                    return self._send(200, row)
            except ValueError as e:
                return self._send(400, {"error": str(e)})
            return self._send(404, {"error": "not found"})

        def log_message(self, *a):
            pass

    print(f"aiqa dashboard on http://{host}:{port}  (project {cfg['project']}, access {access.mode})")
    ThreadingHTTPServer((host, port), H).serve_forever()


def export_site(cfg, out: Path) -> Path:
    """Static, read-only snapshot: the UI with the data baked in (no server, no write actions)."""
    store = Store(cfg)
    from .summary import executive
    from . import audit, labeling
    from .portfolio import portfolio
    data = {"executive": executive(cfg), "overview": store.overview(), "history": store.history(), "candidates": store.candidates(),
            "reports": {g: store.report(g) for g in GATES if store.report(g)}, "golden": store.golden(),
            "portfolio": portfolio(cfg), "labeling": labeling.queue(cfg, store), "label_stats": labeling.stats(cfg),
            "audit": audit.read(cfg, 500), "me": {"user": "snapshot", "role": "viewer", "mode": "static"}}
    out.mkdir(parents=True, exist_ok=True)
    blob = json.dumps(data, default=str).replace("</", "<\\/")
    html = ui_html().replace("/*__STATIC_DATA__*/null", blob)
    (out / "index.html").write_text(html)
    return out / "index.html"
