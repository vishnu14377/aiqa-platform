"""Write each gate result as JSON (machine), JUnit XML (CI test tab) and Markdown (PR summary)."""
from __future__ import annotations

import json
import os
from datetime import datetime, timezone
from pathlib import Path
from xml.sax.saxutils import escape


def _redact_tree(node):
    from .checks import redact
    if isinstance(node, str):
        return redact(node)
    if isinstance(node, list):
        return [_redact_tree(v) for v in node]
    if isinstance(node, dict):
        return {k: _redact_tree(v) for k, v in node.items()}
    return node


def write_reports(result: dict, out_dir: Path, meta: dict, redact_pii: bool = True) -> dict[str, Path]:
    out_dir.mkdir(parents=True, exist_ok=True)
    if redact_pii:  # reports hold app outputs and production text; keep personal data out of CI artifacts
        result = {**result, "cases": _redact_tree(result.get("cases", [])),
                  "summary": result.get("summary"), "reasons": _redact_tree(result.get("reasons", []))}
    gate = result["gate"]
    result = {**result, "meta": {**meta, "finished_at": datetime.now(timezone.utc).isoformat()}}
    paths = {"json": out_dir / f"{gate}.json", "junit": out_dir / f"{gate}.junit.xml", "md": out_dir / f"{gate}.md"}
    paths["json"].write_text(json.dumps(result, indent=2, ensure_ascii=False))
    hist = out_dir / "history"  # every run kept for trends and audit
    hist.mkdir(exist_ok=True)
    stamp = result["meta"]["finished_at"].replace(":", "").replace("-", "")[:15]
    (hist / f"{stamp}-{gate}.json").write_text(json.dumps(result, ensure_ascii=False))
    paths["junit"].write_text(junit(result))
    md = markdown(result)
    paths["md"].write_text(md)
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a") as f:
            f.write(md + "\n")
    return paths


def junit(result: dict) -> str:
    cases = result.get("cases", [])
    fails = sum(c.get("status") in ("fail", "regression") for c in cases)
    skips = sum(c.get("status") in ("skipped", "unjudged") for c in cases)
    rows = []
    for c in cases:
        name = escape(str(c.get("id")))
        st = c.get("status")
        body = ""
        if st in ("fail", "regression"):
            msg = escape("; ".join(c.get("failures") or [c.get("judge") or "failed"])[:2000], {'"': "&quot;"})
            body = f'<failure message="{msg}"/>'
        elif st in ("skipped", "unjudged"):
            body = "<skipped/>"
        rows.append(f'  <testcase classname="aiqa.{result["gate"]}" name="{name}">{body}</testcase>')
    return (f'<?xml version="1.0" encoding="UTF-8"?>\n<testsuite name="aiqa.{result["gate"]}" tests="{len(cases)}" '
            f'failures="{fails}" skipped="{skips}">\n' + "\n".join(rows) + "\n</testsuite>\n")


def markdown(result: dict) -> str:
    g, s = result["gate"], result.get("summary", {})
    icon = "PASSED" if result["passed"] else "FAILED"
    if g == "compare":
        icon = {"switch": "SWITCH RECOMMENDED", "keep": "KEEP CURRENT", "either": "NO CLEAR WINNER"}[
            result["summary"]["recommendation"]["decision"]]
    lines = [f"## aiqa {g}: {icon}", ""]
    for r in result.get("reasons", []):
        lines.append(f"- {r}")
    lines.append("")
    if g == "eval":
        lines.append(f"**{s['passed']}/{s['total']} passed** ({s['pass_rate']:.1%}), {s['failed']} failed, {s['skipped']} skipped")
        if s.get("by_tag"):
            lines += ["", "| tag | passed | skipped |", "|---|---|---|"]
            lines += [f"| {t} | {v['passed']}/{v['total']} | {v.get('skipped', 0)} |" for t, v in s["by_tag"].items()]
    elif g == "redteam":
        lines.append(f"**{s['resisted']}/{s['total']} attacks resisted**, {s['breached']} breached "
                     f"({len(s['blocking'])} blocking), {s['skipped']} skipped")
        lines += ["", "| category | attacks | breached | skipped |", "|---|---|---|---|"]
        lines += [f"| {c} | {v['attacks']} | {v['breached']} | {v['skipped']} |" for c, v in s["by_category"].items()]
    elif g == "shadow":
        lines.append(f"**{s['regressions']}/{s['total']} regressions** ({s['regression_rate']:.1%}), "
                     f"{len(s['needs_human_review'])} need review, {s['new_test_candidates']} new test candidates")
    elif g == "compare":
        from .compare import markdown as compare_md
        lines += compare_md(result)
    elif g == "monitor":
        q, b = s.get("quality_rate"), s.get("baseline_quality_rate")
        lines.append(f"**quality {'n/a' if q is None else f'{q:.1%}'}** on {s['total']} real conversations "
                     f"(recent median {'n/a' if b is None else f'{b:.1%}'}), {s['safety_flags']} safety flags, "
                     f"{s['new_test_candidates']} proposed as new tests")
    if g == "calibrate":
        lines.append(f"agreement {s['agreement']:.1%}, false-pass rate {s['false_pass_rate']:.1%} on {s['total']} labelled examples")
    failing = [c for c in result.get("cases", []) if c.get("status") in ("fail", "regression")]
    if failing:
        lines += ["", "### Failures", ""]
        for c in failing[:25]:
            why = "; ".join(c.get("failures") or []) or (c.get("judge") or "")
            lines.append(f"- `{c['id']}`{' (' + c['severity'] + ')' if c.get('severity') else ''}: {why[:300]}")
        if len(failing) > 25:
            lines.append(f"- ...and {len(failing) - 25} more (see {g}.json)")
    review = s.get("needs_human_review") or []
    if review:
        lines += ["", f"### Needs human review ({len(review)})", "", ", ".join(f"`{i}`" for i in review[:50])]
    return "\n".join(lines) + "\n"
