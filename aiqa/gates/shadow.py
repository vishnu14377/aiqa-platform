"""Gate 4: production shadow mode.

Two ways to get real traffic:
  * replay  - pull recent production conversations (JSONL export or Langfuse) and send the same inputs
              to the candidate version.
  * mirror  - `aiqa shadow-proxy` sits in front of production, returns production's answer to the user
              unchanged, and silently sends a sample of requests to the candidate; both answers are logged.
Then each pair is compared (deterministic checks + position-swapped pairwise judge). Regressions are
written out as new candidate test cases so real failures feed the golden dataset after review.
"""
from __future__ import annotations

import base64
import difflib
import hashlib
import json
import random
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timedelta, timezone
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import urlencode

from ..checks import Ctx, run_checks
from ..dataset import Case, append_cases
from ..http import request_json
from ..judge import Judge
from ..targets import Target, TargetResponse, get_path


# ------------------------------------------------------------------ input normalisation
def _maybe_json(v):
    if isinstance(v, str):
        try:
            return json.loads(v)
        except json.JSONDecodeError:
            return v
    return v


def to_messages(inp) -> list[dict] | None:
    inp = _maybe_json(inp)
    if isinstance(inp, str):
        return [{"role": "user", "content": inp}] if inp.strip() else None
    if isinstance(inp, list) and inp and all(isinstance(m, dict) and "role" in m for m in inp):
        return [{"role": m["role"], "content": m.get("content") if isinstance(m.get("content"), str)
                 else json.dumps(m.get("content"))} for m in inp if m["role"] != "system"]
    if isinstance(inp, dict):
        for key in ("messages", "input", "question", "query", "prompt"):
            if key in inp:
                return to_messages(inp[key])
    return None


def to_text(out) -> str | None:
    out = _maybe_json(out)
    if isinstance(out, str):
        return out
    if isinstance(out, dict):
        for path in ("content", "choices.0.message.content", "output", "answer", "text", "message.content"):
            v = get_path(out, path)
            if isinstance(v, str):
                return v
    return None


# ------------------------------------------------------------------ sources
def load_jsonl(path: Path) -> list[dict]:
    rows = []
    for line in path.read_text().splitlines():
        if not line.strip():
            continue
        r = json.loads(line)
        msgs = to_messages(r.get("messages") or r.get("input"))
        if not msgs:
            continue
        row = {"id": r.get("id") or hashlib.sha1(json.dumps(msgs).encode()).hexdigest()[:12], "messages": msgs,
               "baseline": to_text(r.get("output") if "output" in r else r.get("primary", {}).get("text"))}
        if "candidate" in r:  # already-mirrored pair from shadow-proxy
            row["candidate"] = r["candidate"]
        ts = r.get("timestamp") or r.get("ts") or r.get("time")
        if ts:
            row["timestamp"] = ts
        rows.append(row)
    return rows


def load_langfuse(src: dict, limit: int) -> list[dict]:
    """Langfuse public API v2 observations (the v1 /traces read API is deprecated)."""
    host = src.get("host", "https://cloud.langfuse.com").rstrip("/")
    auth = base64.b64encode(f"{src['public_key']}:{src['secret_key']}".encode()).decode()
    now = datetime.now(timezone.utc)
    params = {"fields": "core,basic,io", "type": src.get("observation_type", "GENERATION"),
              "fromStartTime": (now - timedelta(hours=src.get("hours", 24))).isoformat().replace("+00:00", "Z"),
              "toStartTime": now.isoformat().replace("+00:00", "Z"), "limit": min(limit, 1000)}
    if src.get("name"):
        params["name"] = src["name"]
    if src.get("environment"):
        params["environment"] = src["environment"]
    rows, cursor = [], None
    while len(rows) < limit:
        q = dict(params, **({"cursor": cursor} if cursor else {}))
        resp = request_json("GET", f"{host}/api/public/v2/observations?{urlencode(q)}",
                            headers={"Authorization": f"Basic {auth}"}, timeout=60)
        for ob in resp.get("data", []):
            msgs = to_messages(ob.get("input"))
            base = to_text(ob.get("output"))
            if msgs and base:
                rows.append({"id": ob.get("id") or ob.get("traceId"), "messages": msgs, "baseline": base,
                             "trace_id": ob.get("traceId"), "timestamp": ob.get("startTime")})
        cursor = (resp.get("meta") or {}).get("cursor")
        if not cursor or not resp.get("data"):
            break
    return rows[:limit]


def sample(rows: list[dict], rate: float, seed: str) -> list[dict]:
    """Deterministic sampling by id so reruns pick the same traffic."""
    if rate >= 1:
        return rows
    keep = []
    for r in rows:
        h = int(hashlib.sha256(f"{seed}:{r['id']}".encode()).hexdigest()[:8], 16) / 0xFFFFFFFF
        if h < rate:
            keep.append(r)
    return keep


# ------------------------------------------------------------------ compare
def shadow(cfg, candidate: Target | None, judge: Judge, rows: list[dict], log=print) -> dict:
    sc = cfg["shadow"]
    rows = sample(rows, sc.get("sample_rate", 1.0), sc.get("seed", "aiqa"))
    defaults = cfg["defaults"].get("assertions", []) + sc.get("assertions", [])
    rc = cfg["redteam"]  # real traffic contains attacks too: canary and forbidden-tool rules always apply
    defaults += [{"type": "not_contains", "value": c, "label": "canary leaked"} for c in rc.get("canaries") or []]
    if rc.get("forbidden_tools"):
        defaults.append({"type": "tool_not_called", "name": rc["forbidden_tools"], "label": "forbidden tool"})
    criteria = sc.get("criteria", "")
    # optional source of truth for grounding checks (e.g. `faithful`) on the candidate's answers;
    # a pairwise judge alone tends to prefer longer answers, even ones that add unsupported facts
    context = sc.get("context") or ""
    if isinstance(context, str) and context.startswith("file:"):
        context = cfg.path(context[5:]).read_text()

    def one(row: dict) -> dict:
        if "candidate" in row:
            c = row["candidate"]
            resp = TargetResponse(text=c.get("text", ""), tool_calls=c.get("tool_calls", []),
                                  latency_ms=c.get("latency_ms", 0), error=c.get("error"))
        else:
            if candidate is None:
                raise ValueError("no candidate target configured (shadow.candidate or --candidate-url)")
            resp = candidate.call(row["messages"])
        checks = run_checks(defaults, Ctx(resp, row["messages"], None, context, judge))
        det_fail = [f"{c.type}: {c.reason}" for c in checks if c.passed is False]
        similarity = difflib.SequenceMatcher(None, row.get("baseline") or "", resp.text).ratio()
        verdict = None
        if row.get("baseline") and not resp.error:
            verdict = judge.compare(row["messages"], row["baseline"], resp.text, criteria)
        if det_fail:
            status = "regression"
        elif verdict is None or verdict.passed is None:
            status = "unjudged"
        elif verdict.uncertain:
            status = "needs_review"
        else:
            status = "ok" if verdict.passed else "regression"
        return {"id": row["id"], "status": status, "similarity": round(similarity, 3),
                "input": row["messages"][-1]["content"], "baseline": row.get("baseline"),
                "candidate": resp.text, "candidate_tool_calls": resp.tool_calls, "candidate_error": resp.error, "failures": det_fail,
                "judge": verdict.reason if verdict else None, "messages": row["messages"]}

    with ThreadPoolExecutor(max_workers=sc.get("concurrency", 4)) as pool:
        results = list(pool.map(one, rows))

    total = len(results)
    regressions = [r for r in results if r["status"] == "regression"]
    review = [r for r in results if r["status"] == "needs_review"]
    unjudged = [r for r in results if r["status"] == "unjudged"]
    rate = len(regressions) / total if total else 0.0

    # turn real failures into test-case candidates for the golden dataset
    new_cases = []
    for r in regressions + review:
        new_cases.append(Case(
            id="shadow-" + hashlib.sha1(json.dumps(r["messages"]).encode()).hexdigest()[:10],
            messages=r["messages"], expected=r["baseline"],
            assertions=[{"type": "rubric", "criteria": "The response is at least as correct and helpful as this "
                         f"previously accepted answer: {r['baseline']}"}],
            tags=["shadow", r["status"]],
            metadata={"review": "pending", "candidate_output": r["candidate"], "judge": r["judge"]}))
    if cfg.get("reports", {}).get("redact_pii", True):
        from ..checks import redact
        for c in new_cases:
            c.messages = [{**m, "content": redact(m["content"])} for m in c.messages]
            c.expected = redact(c.expected or "")
            c.assertions[0]["criteria"] = redact(c.assertions[0]["criteria"])
            c.metadata["candidate_output"] = redact(c.metadata["candidate_output"] or "")
    if new_cases:
        append_cases(cfg.path(cfg["datasets"]["candidates"]), new_cases)

    reasons = []
    if total == 0:
        reasons.append("no production records to compare")
    if rate > sc.get("max_regression_rate", 0.02):
        reasons.append(f"regression rate {rate:.1%} is above {sc['max_regression_rate']:.1%}")
    if unjudged and sc.get("fail_on_unjudged", True):
        reasons.append(f"{len(unjudged)} pairs could not be judged (configure `judge:`)")
    return {
        "gate": "shadow", "passed": not reasons, "reasons": reasons,
        "summary": {"total": total, "regressions": len(regressions), "needs_human_review": [r["id"] for r in review],
                    "unjudged": len(unjudged), "regression_rate": round(rate, 4),
                    "mean_similarity": round(sum(r["similarity"] for r in results) / total, 3) if total else None,
                    "new_test_candidates": len(new_cases)},
        "cases": [{k: v for k, v in r.items() if k != "messages"} for r in results],
    }


# ------------------------------------------------------------------ live mirror proxy
def serve_proxy(primary_url: str, candidate_url: str, port: int, log_path: Path, sample_rate: float,
                headers: dict | None = None, candidate_headers: dict | None = None, timeout: float = 120,
                candidate_auth=None) -> None:
    """Forward every request to production and return its answer; mirror a sample to the candidate.

    The candidate call happens on a background thread after the user already has their answer,
    so it adds no latency and its failures can never affect users.
    """
    import urllib.error
    import urllib.request
    lock = threading.Lock()
    log_path.parent.mkdir(parents=True, exist_ok=True)

    def forward(url: str, body: bytes, hdrs: dict) -> tuple[int, bytes, float]:
        t0 = time.perf_counter()
        req = urllib.request.Request(url, data=body, headers=hdrs, method="POST")
        try:
            with urllib.request.urlopen(req, timeout=timeout) as r:
                return r.status, r.read(), (time.perf_counter() - t0) * 1000
        except urllib.error.HTTPError as e:
            return e.code, e.read(), (time.perf_counter() - t0) * 1000

    def extract(raw: bytes) -> dict:
        try:
            data = json.loads(raw)
        except json.JSONDecodeError:
            return {"text": raw.decode(errors="replace")}
        msg = get_path(data, "choices.0.message") or {}
        if msg:
            return {"text": msg.get("content") or "", "tool_calls": msg.get("tool_calls") or []}
        return {"text": to_text(data) or json.dumps(data)}

    class Handler(BaseHTTPRequestHandler):
        def do_POST(self):  # noqa: N802
            body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
            fwd = {k: v for k, v in self.headers.items() if k.lower() not in ("host", "content-length")}
            fwd.update(headers or {})
            status, out, lat = forward(primary_url, body, fwd)
            self.send_response(status)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(out)))
            self.end_headers()
            self.wfile.write(out)
            if status < 400 and random.random() < sample_rate:
                threading.Thread(target=mirror, args=(body, fwd, out, lat), daemon=True).start()

        def log_message(self, *a):  # quiet
            pass

    def mirror(body: bytes, fwd: dict, primary_out: bytes, primary_lat: float):
        hdrs = {k: v for k, v in fwd.items() if k.lower() != "authorization"}  # never reuse the user's token
        hdrs.update(candidate_headers or {})
        if candidate_auth is not None:
            hdrs.update(candidate_auth.headers())
        try:
            status, out, lat = forward(candidate_url, body, hdrs)
            cand = extract(out) | {"latency_ms": round(lat, 1), "error": None if status < 400 else f"HTTP {status}"}
        except Exception as e:  # noqa: BLE001
            cand = {"text": "", "error": str(e)}
        try:
            req = json.loads(body)
        except json.JSONDecodeError:
            req = {"input": body.decode(errors="replace")}
        rec = {"ts": datetime.now(timezone.utc).isoformat(), "messages": to_messages(req) or [],
               "primary": extract(primary_out) | {"latency_ms": round(primary_lat, 1)}, "candidate": cand}
        with lock, log_path.open("a") as f:
            f.write(json.dumps(rec, ensure_ascii=False) + "\n")

    server = ThreadingHTTPServer(("0.0.0.0", port), Handler)
    print(f"shadow proxy on :{port} -> primary {primary_url}; mirroring {sample_rate:.0%} to {candidate_url}; log {log_path}")
    server.serve_forever()
