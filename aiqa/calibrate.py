"""Measure how often the LLM judge agrees with your people, before you let it gate releases.

Calibration file (JSONL), one human-labelled example per line:
  {"input": "...", "output": "the app's answer", "check": {"type": "rubric", "criteria": "..."},
   "context": "...optional...", "expected": "...optional...", "label": "pass" | "fail"}
"""
from __future__ import annotations

import json
from datetime import datetime, timezone
from pathlib import Path

from .checks import Ctx, run_checks
from .judge import Judge
from .targets import TargetResponse


def calibrate(judge: Judge, path: Path, out_dir: Path) -> dict:
    if not judge.available:
        raise SystemExit("calibration needs a judge: configure `judge:` in qa.yaml")
    rows = [json.loads(line) for line in path.read_text().splitlines() if line.strip()]
    # calibration itself must not be blocked by the calibration requirement
    saved, judge.require_calibration = judge.require_calibration, False
    agree, false_pass, false_fail, uncertain, cases = 0, 0, 0, 0, []
    try:
        for i, r in enumerate(rows):
            msgs = r.get("messages") or [{"role": "user", "content": r["input"]}]
            if str(r.get("context", "")).startswith("file:"):
                r["context"] = (path.parent / r["context"][5:]).read_text()
            ctx = Ctx(TargetResponse(text=r["output"]), msgs, r.get("expected"), r.get("context", ""), judge)
            res = run_checks([r["check"]], ctx)[0]
            human = r["label"] == "pass"
            got = bool(res.passed)
            agree += got == human
            false_pass += got and not human
            false_fail += human and not got
            uncertain += res.uncertain
            cases.append({"id": r.get("id", f"cal-{i + 1}"), "status": "pass" if got == human else "fail",
                          "human": r["label"], "judge": "pass" if got else "fail", "reason": res.reason,
                          "failures": [] if got == human else [f"judge said {'pass' if got else 'fail'}, human said {r['label']}: {res.reason}"]})
    finally:
        judge.require_calibration = saved
    n = len(rows) or 1
    neg = sum(r["label"] == "fail" for r in rows) or 1
    summary = {"total": len(rows), "agreement": agree / n, "false_pass_rate": false_pass / neg,
               "false_fail": false_fail, "uncertain": uncertain}
    record = {"fingerprint": judge.fingerprint, "model": judge.client.model, "at": datetime.now(timezone.utc).isoformat(),
              **summary}
    (out_dir / "judge_calibration.json").write_text(json.dumps(record, indent=2))
    judge.calibration = record
    ok = summary["agreement"] >= judge.min_agreement and summary["false_pass_rate"] <= judge.max_false_pass_rate
    reasons = [] if ok else [f"judge agreement {summary['agreement']:.0%} / false-pass {summary['false_pass_rate']:.0%} "
                             f"misses targets ({judge.min_agreement:.0%} / {judge.max_false_pass_rate:.0%})"]
    if len(rows) < 30:
        reasons.append(f"only {len(rows)} labelled examples; use at least 30, ideally 100+, with real failures included")
        ok = False
    return {"gate": "calibrate", "passed": ok, "reasons": reasons, "summary": summary, "cases": cases}
