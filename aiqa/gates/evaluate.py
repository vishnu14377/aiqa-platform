"""Gate 2: run the golden dataset on every change and decide pass/fail."""
from __future__ import annotations

import json
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from ..dataset import load_cases
from ..judge import Judge
from ..runner import CaseResult, run_case
from ..targets import Target


def evaluate(cfg, target: Target, judge: Judge, dataset: Path | None = None,
             tags: list[str] | None = None, baseline: Path | None = None) -> dict:
    ec = cfg["eval"]
    path = dataset or cfg.path(cfg["datasets"]["golden"])
    cases = load_cases(path)
    if tags:
        cases = [c for c in cases if set(c.tags) & set(tags)]
    defaults = cfg["defaults"].get("assertions", [])

    with ThreadPoolExecutor(max_workers=ec.get("concurrency", 4)) as pool:
        results: list[CaseResult] = list(pool.map(
            lambda c: run_case(c, target, judge, defaults, ec.get("repeats", 1), ec.get("repeat_policy", "all")),
            cases))

    total = len(results)
    passed = sum(r.status == "pass" for r in results)
    failed = [r for r in results if r.status == "fail"]
    skipped = [r for r in results if r.status == "skipped"]
    judged = total - len(skipped)
    pass_rate = passed / judged if judged else 0.0

    by_tag: dict[str, list[int]] = defaultdict(lambda: [0, 0, 0])
    for r in results:
        for t in r.case.tags or ["untagged"]:
            by_tag[t][1] += 1
            by_tag[t][0] += r.status == "pass"
            by_tag[t][2] += r.status == "skipped"

    reasons = []
    if total == 0 or judged == 0:
        reasons.append("no cases could be evaluated")
    if pass_rate < ec.get("min_pass_rate", 1.0):
        reasons.append(f"pass rate {pass_rate:.1%} is below required {ec['min_pass_rate']:.1%}")
    crit = [r.case.id for r in failed if r.case.critical]
    if crit:
        reasons.append(f"critical cases failed: {crit}")
    if skipped and ec.get("fail_on_skipped", True):
        reasons.append(f"{len(skipped)} cases could not be judged (no judge configured, judge error, or judge declined; or set eval.fail_on_skipped: false)")
    problem = judge.trust_problem() if judge.available else None
    if problem:
        reasons.append(problem)

    regressions = []
    if baseline and baseline.exists():
        prev = {c["id"]: c["status"] for c in json.loads(baseline.read_text()).get("cases", [])}
        regressions = [r.case.id for r in results if prev.get(r.case.id) == "pass" and r.status != "pass"]
        if regressions:
            reasons.append(f"{len(regressions)} cases regressed vs baseline: {regressions[:10]}")

    return {
        "gate": "eval",
        "passed": not reasons,
        "reasons": reasons,
        "summary": {
            "dataset": str(path), "total": total, "passed": passed, "failed": len(failed),
            "skipped": len(skipped), "pass_rate": round(pass_rate, 4),
            "flaky": [r.case.id for r in results if r.flaky],
            "needs_human_review": [r.case.id for r in results if r.uncertain],
            "regressions": regressions,
            "by_tag": {t: {"passed": p, "total": n, "skipped": k} for t, (p, n, k) in sorted(by_tag.items())},
        },
        "cases": [r.to_dict() for r in results],
    }
