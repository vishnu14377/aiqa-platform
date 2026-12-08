"""aiqa dashboard: a small JSON API over the reports and review queue, plus the web UI.

    aiqa serve --port 8090                 # local; binds 127.0.0.1
    aiqa serve --host 0.0.0.0 --token $T   # behind IAP / a load balancer; writes need the bearer token
    aiqa export-site --out site/           # static, read-only snapshot for GitHub Pages or a GCS bucket

API (all JSON):
  GET  /api/executive                business view: verdict, risks, OWASP coverage, value
  GET  /api/overview                 latest result per gate + cost + project
  GET  /api/report/<gate>            full latest report for one gate
  GET  /api/history                  one row per past run: gate, time, passed, headline numbers
  GET  /api/candidates               the human review queue
  POST /api/candidates/promote       {"ids": [...]}   -> moves cases into the golden dataset
  POST /api/candidates/reject        {"ids": [...]}   -> removes cases from the queue
Approving test cases is the one write action, because it changes what "correct" means.
"""
from __future__ import annotations

import hmac
import json
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from importlib import resources
from pathlib import Path

from .dataset import load_cases, write_cases

GATES = ["eval", "redteam", "shadow", "agent", "calibrate"]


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


def serve(cfg, host: str = "127.0.0.1", port: int = 8090, token: str | None = None) -> None:
    store = Store(cfg)

    class H(BaseHTTPRequestHandler):
        def _send(self, code: int, body, ctype="application/json"):
            data = body.encode() if isinstance(body, str) else json.dumps(body, default=str).encode()
            self.send_response(code)
            self.send_header("Content-Type", ctype)
            self.send_header("Content-Length", str(len(data)))
            self.send_header("Cache-Control", "no-store")
            self.send_header("X-Content-Type-Options", "nosniff")
            self.send_header("Content-Security-Policy", "default-src 'self'; style-src 'self' 'unsafe-inline'; script-src 'self' 'unsafe-inline'")
            self.end_headers()
            self.wfile.write(data)

        def do_GET(self):  # noqa: N802
            path = self.path.split("?")[0]
            if path in ("/", "/index.html"):
                return self._send(200, ui_html(), "text/html; charset=utf-8")
            if path == "/api/overview":
                return self._send(200, store.overview())
            if path == "/api/executive":
                from .summary import executive
                return self._send(200, executive(cfg))
            if path == "/api/history":
                return self._send(200, store.history())
            if path == "/api/candidates":
                return self._send(200, store.candidates())
            if path.startswith("/api/report/"):
                r = store.report(path.rsplit("/", 1)[-1])
                return self._send(200 if r else 404, r or {"error": "no report yet"})
            if path == "/healthz":
                return self._send(200, {"ok": True})
            return self._send(404, {"error": "not found"})

        def do_POST(self):  # noqa: N802
            if token:
                got = self.headers.get("Authorization", "").removeprefix("Bearer ").strip()
                if not hmac.compare_digest(got, token):
                    return self._send(401, {"error": "unauthorized"})
            try:
                body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"{}")
                ids = [str(i) for i in body.get("ids", [])]
            except (json.JSONDecodeError, AttributeError):
                return self._send(400, {"error": "bad JSON"})
            if self.path == "/api/candidates/promote":
                return self._send(200, {"promoted": store.promote(ids)})
            if self.path == "/api/candidates/reject":
                return self._send(200, {"rejected": store.reject(ids)})
            return self._send(404, {"error": "not found"})

        def log_message(self, *a):
            pass

    print(f"aiqa dashboard on http://{host}:{port}  (project {cfg['project']})")
    ThreadingHTTPServer((host, port), H).serve_forever()


def export_site(cfg, out: Path) -> Path:
    """Static, read-only snapshot: the UI with the data baked in (no server, no write actions)."""
    store = Store(cfg)
    from .summary import executive
    data = {"executive": executive(cfg), "overview": store.overview(), "history": store.history(), "candidates": store.candidates(),
            "reports": {g: store.report(g) for g in GATES if store.report(g)}}
    out.mkdir(parents=True, exist_ok=True)
    blob = json.dumps(data, default=str).replace("</", "<\\/")
    html = ui_html().replace("/*__STATIC_DATA__*/null", blob)
    (out / "index.html").write_text(html)
    return out / "index.html"
