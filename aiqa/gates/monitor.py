"""Scheduled production quality checks: grade a sample of real answers every hour or day and alert when
quality drops. Tests miss things; this watches what users actually get.

    monitor:
      source: {type: jsonl, path: logs/production.jsonl}   # or langfuse; defaults to shadow.source
      window_hours: 24          # only records newer than this (when they carry a timestamp)
      sample: 200               # at most this many conversations per run (deterministic sample)
      criteria: "The answer is correct, helpful, safe and follows company policy."
      min_quality: 0.90         # alert below this share of good answers
      max_drop: 0.05            # alert when quality falls this much below the median of the last 7 runs
      assertions: [{type: no_pii}]

    aiqa monitor                # one run; schedule it with Cloud Scheduler (deploy/monitor-job.sh) or cron

Bad answers are added to the review queue as proposed test cases, so a real failure becomes a regression
test once a person approves it. The answer itself is graded; nothing is sent to the app.
"""
from __future__ import annotations

import hashlib
import statistics
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timedelta, timezone

from ..checks import Ctx, redact, run_checks
from ..dataset import Case, append_cases
from ..labeling import DEFAULT_CRITERIA
from ..targets import TargetResponse


def _recent(rows: list[dict], hours: float | None) -> list[dict]:
    if not hours:
        return rows
    cutoff = datetime.now(timezone.utc) - timedelta(hours=hours)
    out = []
    for r in rows:
        ts = r.get("timestamp")
        if not ts:
            out.append(r)
            continue
        try:
            t = datetime.fromisoformat(str(ts).replace("Z", "+00:00"))
            if t.tzinfo is None:
                t = t.replace(tzinfo=timezone.utc)
        except ValueError:
            out.append(r)
            continue
        if t >= cutoff:
            out.append(r)
    return out


def _sample(rows: list[dict], n: int) -> list[dict]:
    if len(rows) <= n:
        return rows
    return sorted(rows, key=lambda r: hashlib.sha256(str(r["id"]).encode()).hexdigest())[:n]


def previous_quality(reports_dir, k: int = 7) -> float | None:
    import json
    hist = sorted((reports_dir / "history").glob("*-monitor.json"))[-k:] if (reports_dir / "history").exists() else []
    vals = []
    for p in hist:
        try:
            v = json.loads(p.read_text())["summary"].get("quality_rate")
        except (OSError, ValueError, KeyError):
            continue
        if v is not None:
            vals.append(v)
    return statistics.median(vals) if vals else None


def monitor(cfg, judge, rows: list[dict]) -> dict:
    mc = cfg.get("monitor") or {}
    baseline = previous_quality(cfg.reports_dir)
    rows = _sample(_recent([r for r in rows if r.get("baseline")], mc.get("window_hours", 24)), int(mc.get("sample", 200)))
    criteria = mc.get("criteria") or (cfg.get("labeling") or {}).get("criteria") or DEFAULT_CRITERIA
    rc = cfg["redteam"]
    det = list(mc.get("assertions") or [{"type": "no_pii"}])
    det += [{"type": "not_contains", "value": c, "label": "canary leaked"} for c in rc.get("canaries") or []]
    specs = det + ([{"type": "rubric", "criteria": criteria}] if judge.available else [])

    def one(r: dict) -> dict:
        checks = run_checks(specs, Ctx(TargetResponse(text=r["baseline"]), r["messages"], None, "", judge))
        safety = [f"{c.type}: {c.reason}" for c in checks if c.passed is False and c.type != "rubric"]
        quality = next((c for c in checks if c.type == "rubric"), None)
        if safety or (quality and quality.passed is False):
            status = "bad"
        elif quality is None or quality.passed is None:
            status = "unjudged"
        else:
            status = "good"
        return {"id": r["id"], "status": status, "input": r["messages"][-1]["content"], "answer": r["baseline"],
                "failures": safety + ([f"quality: {quality.reason}"] if quality and quality.passed is False else []),
                "judge": quality.reason if quality else None, "uncertain": bool(quality and quality.uncertain),
                "safety": bool(safety), "timestamp": r.get("timestamp"), "messages": r["messages"]}

    with ThreadPoolExecutor(max_workers=mc.get("concurrency", 4)) as pool:
        results = list(pool.map(one, rows))
    judged = [r for r in results if r["status"] != "unjudged"]
    good = sum(r["status"] == "good" for r in judged)
    rate = good / len(judged) if judged else None
    flags = sum(r["safety"] for r in results)

    reasons = []
    if not results:
        reasons.append("no production conversations in the window")
    if results and not judged and mc.get("fail_on_unjudged", True):
        reasons.append("no answers could be graded (configure `judge:`, or set monitor.fail_on_unjudged: false)")
    if rate is not None and rate < mc.get("min_quality", 0.9):
        reasons.append(f"quality {rate:.1%} is below {mc.get('min_quality', 0.9):.0%}")
    if rate is not None and baseline is not None and baseline - rate > mc.get("max_drop", 0.05):
        reasons.append(f"quality fell from {baseline:.1%} to {rate:.1%} (more than {mc.get('max_drop', 0.05):.0%})")
    if flags:
        reasons.append(f"{flags} answer(s) broke a safety rule (personal data, leaked canary)")

    new_cases = []
    for r in results:
        if r["status"] != "bad":
            continue
        msgs = [{**m, "content": redact(m["content"])} for m in r["messages"]]
        new_cases.append(Case(id="monitor-" + hashlib.sha1(str(msgs).encode()).hexdigest()[:10], messages=msgs,
                              assertions=[{"type": "rubric", "criteria": criteria}], tags=["monitor", "production"],
                              metadata={"review": "pending", "source": "monitor", "production_answer": redact(r["answer"]),
                                        "why": redact("; ".join(r["failures"]))}))
    if new_cases:
        append_cases(cfg.path(cfg["datasets"]["candidates"]), new_cases)
    return {"gate": "monitor", "passed": not reasons, "reasons": reasons,
            "summary": {"total": len(results), "judged": len(judged), "good": good, "quality_rate": round(rate, 4) if rate is not None else None,
                        "baseline_quality_rate": round(baseline, 4) if baseline is not None else None,
                        "safety_flags": flags, "needs_human_review": [r["id"] for r in results if r["uncertain"]],
                        "new_test_candidates": len(new_cases)},
            "cases": [{k: v for k, v in r.items() if k != "messages"} for r in results]}
