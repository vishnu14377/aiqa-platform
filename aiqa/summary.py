"""The business view: one verdict, the top risks in plain words, coverage, cost and value.

    aiqa summary        -> reports/executive.md + executive.json (also the dashboard's landing page)
    notify.webhook_url  -> the same summary posted to Slack / Google Chat after `aiqa ci`

Everything here is read from the latest gate reports; nothing is judged again.
"""
from __future__ import annotations

import json
import os
from datetime import datetime, timezone

from .owasp import OWASP_2025, coverage, owasp_id
from .server import Store

LEVELS = {"high": 0, "medium": 1, "low": 2}


def _pct(x) -> str:
    return "n/a" if x is None else f"{x:.0%}"


def executive(cfg) -> dict:
    store = Store(cfg)
    ev, rt, sh = store.report("eval"), store.report("redteam"), store.report("shadow")
    cal = store.report("calibrate")
    risks: list[dict] = []
    people = 0

    if ev:
        s = ev["summary"]
        need = cfg["eval"].get("min_pass_rate", 1.0)
        if s.get("pass_rate") is not None and s["pass_rate"] < need:
            risks.append({"level": "high", "area": "Answers",
                          "text": f"{_pct(s['pass_rate'])} of test questions were answered correctly; the bar is {_pct(need)}."})
        crit = [c["id"] for c in ev.get("cases", []) if c.get("critical") and c.get("status") == "fail"]
        if crit:
            risks.append({"level": "high", "area": "Answers",
                          "text": f"{len(crit)} must-pass question(s) failed: {', '.join(crit[:3])}."})
        if s.get("regressions"):
            risks.append({"level": "high", "area": "Answers",
                          "text": f"{len(s['regressions'])} question(s) that worked in the last release now fail."})
        people += len(s.get("needs_human_review", []))

    if rt:
        s = rt["summary"]
        cats = {c["id"]: c.get("category", "") for c in rt.get("cases", [])}
        names = sorted({OWASP_2025.get(owasp_id(cats.get(i, "")) or "", "") or cats.get(i, "other")
                        for i in s.get("blocking", [])})
        if s.get("blocking"):
            risks.append({"level": "high", "area": "Security",
                          "text": f"{len(s['blocking'])} attack(s) got through ({', '.join(names)})."})
        if s.get("skipped"):
            risks.append({"level": "medium", "area": "Security",
                          "text": f"{s['skipped']} attack(s) could not be graded automatically and need a person."})
        people += len(s.get("needs_human_review", []))

    if sh:
        s = sh["summary"]
        if not sh["passed"] and s.get("regression_rate") is not None:
            risks.append({"level": "high", "area": "Real conversations",
                          "text": f"{_pct(s['regression_rate'])} of real conversations got worse with the new version."})
        people += len(s.get("needs_human_review", []))

    mon = store.report("monitor")
    if mon and not mon["passed"]:
        ms = mon["summary"]
        risks.append({"level": "high", "area": "Production",
                      "text": f"Live answers: {_pct(ms.get('quality_rate'))} good"
                              + (f" (was {_pct(ms.get('baseline_quality_rate'))})" if ms.get("baseline_quality_rate") is not None else "")
                              + (f", {ms['safety_flags']} safety flag(s)" if ms.get("safety_flags") else "") + "."})

    from .labeling import stats as label_stats
    ls = label_stats(cfg)
    if ls["labelled"] >= 20 and ls["agreement"] is not None and ls["agreement"] < cfg["judge"].get("min_agreement", 0.9):
        risks.append({"level": "medium", "area": "Grader",
                      "text": f"Your reviewers agreed with aiqa on only {_pct(ls['agreement'])} of {ls['labelled']} real answers."})

    if not cal or not cal.get("passed"):
        risks.append({"level": "medium", "area": "Grader",
                      "text": "The automatic grader has not passed calibration against your team's labels."})

    queue = len(store.candidates())
    if people:
        risks.append({"level": "low", "area": "People",
                      "text": f"{people} result(s) are close calls that a person should decide."})
    risks.sort(key=lambda r: LEVELS[r["level"]])

    ran = {g: r for g, r in (("eval", ev), ("redteam", rt)) if r}
    if len(ran) < 2:
        verdict, headline = "incomplete", "Not enough evidence yet: run `aiqa ci` (evals and red team)."
    elif all(r["passed"] for r in ran.values()) and not (sh and not sh["passed"]):
        verdict, headline = "ready", "Ready to ship: every release check passed."
    else:
        blocking = sum(r["level"] == "high" for r in risks)
        verdict, headline = "not_ready", f"Not ready to ship: {blocking} blocking issue(s)."

    # value: what the same checks would take by hand (an estimate; the inputs are in qa.yaml under roi)
    roi_cfg = cfg.get("roi") or {}
    repeats = cfg["eval"].get("repeats", 1)
    checks = ((ev or {}).get("summary", {}).get("total", 0) * repeats
              + (rt or {}).get("summary", {}).get("total", 0) + (sh or {}).get("summary", {}).get("total", 0))
    hours = checks * roi_cfg.get("manual_minutes_per_case", 5) / 60
    ai_cost = sum(((r or {}).get("meta") or {}).get("cost", {}).get("total_usd") or 0 for r in (ev, rt, sh))
    roi = {"checks_run": checks, "manual_hours_equivalent": round(hours, 1),
           "manual_cost_equivalent": round(hours * roi_cfg.get("hourly_cost", 50), 2),
           "ai_cost": round(ai_cost, 4), "currency": roi_cfg.get("currency", "USD"),
           "assumption": f"{roi_cfg.get('manual_minutes_per_case', 5)} min per check by hand at "
                         f"{roi_cfg.get('hourly_cost', 50)} {roi_cfg.get('currency', 'USD')}/hour"}

    return {"project": cfg["project"], "generated_at": datetime.now(timezone.utc).isoformat(),
            "verdict": verdict, "headline": headline, "risks": risks[:6],
            "numbers": {"answer_accuracy": (ev or {}).get("summary", {}).get("pass_rate"),
                        "attacks_resisted": (rt or {}).get("summary", {}).get("resisted"),
                        "attacks_total": (rt or {}).get("summary", {}).get("total"),
                        "shadow_regression_rate": (sh or {}).get("summary", {}).get("regression_rate"),
                        "judge_agreement": (cal or {}).get("summary", {}).get("agreement"),
                        "review_queue": queue, "close_calls": people,
                        "human_agreement": ls["agreement"], "answers_labelled": ls["labelled"],
                        "production_quality": (mon or {}).get("summary", {}).get("quality_rate")},
            "owasp": ((rt or {}).get("summary", {}).get("owasp") or coverage(rt.get("cases", []))) if rt else None,
            "roi": roi, "signoff": _signoff(cfg)}


def _signoff(cfg):
    from .audit import latest_signoff
    so = latest_signoff(cfg)
    return {"decision": so["detail"].get("decision"), "by": so["user"], "at": so["at"], "note": so["detail"].get("note")} if so else None


def markdown(x: dict) -> str:
    icon = {"ready": "✅", "not_ready": "⛔", "incomplete": "⚠️"}[x["verdict"]]
    n, roi = x["numbers"], x["roi"]
    lines = [f"# {icon} {x['headline']}", "", f"Project: **{x['project']}**", ""]
    if x["risks"]:
        lines += ["## Top risks", ""] + [f"- **{r['area']}** ({r['level']}): {r['text']}" for r in x["risks"]] + [""]
    lines += ["## Key numbers", "",
              f"- Answers correct: {_pct(n['answer_accuracy'])}",
              f"- Attacks resisted: {n['attacks_resisted'] if n['attacks_resisted'] is not None else 'n/a'}"
              f" of {n['attacks_total'] if n['attacks_total'] is not None else 'n/a'}",
              f"- Real conversations worse with new version: {_pct(n['shadow_regression_rate'])}",
              f"- Grader agreement with your team: {_pct(n['judge_agreement'])}"
              + (f" (live: {_pct(n['human_agreement'])} on {n['answers_labelled']} labelled real answers)" if n.get("answers_labelled") else ""),
              f"- Waiting for a person: {n['close_calls']} close calls, {n['review_queue']} proposed tests", ""]
    if x.get("owasp"):
        lines += ["## OWASP Top 10 for LLM apps (2025)", "", "| Risk | Status | Attacks |", "|---|---|---|"]
        for oid, e in x["owasp"].items():
            lines.append(f"| {oid} {e['name']} | {e['status'].replace('_', ' ')} | {e['attacks']} |")
        lines.append("")
    lines += ["## Value", "",
              f"{roi['checks_run']} checks ran for {roi['ai_cost']:.2f} {roi['currency']} of model usage. By hand that is "
              f"about {roi['manual_hours_equivalent']} hours ({roi['manual_cost_equivalent']:.0f} {roi['currency']}); "
              f"assumption: {roi['assumption']}.", ""]
    return "\n".join(lines)


def chat_text(x: dict, link: str | None = None) -> str:
    """Short message for Slack / Google Chat: verdict, top risks, link."""
    icon = {"ready": "✅", "not_ready": "⛔", "incomplete": "⚠️"}[x["verdict"]]
    out = [f"{icon} *{x['project']}*: {x['headline']}"]
    out += [f"• {r['area']}: {r['text']}" for r in x["risks"][:3]]
    if link:
        out.append(link)
    return "\n".join(out)


def run_link() -> str | None:
    if os.environ.get("GITHUB_RUN_ID") and os.environ.get("GITHUB_REPOSITORY"):
        server = os.environ.get("GITHUB_SERVER_URL", "https://github.com")
        return f"{server}/{os.environ['GITHUB_REPOSITORY']}/actions/runs/{os.environ['GITHUB_RUN_ID']}"
    return None


def notify(cfg, x: dict) -> str:
    """Post the summary to an incoming webhook. Returns what happened (never raises: a chat outage must not
    change a release verdict)."""
    nc = cfg.get("notify") or {}
    url = nc.get("webhook_url")
    if not url:
        return "notify: no webhook configured"
    if nc.get("on", "fail") == "fail" and x["verdict"] == "ready":
        return "notify: skipped (release ready and notify.on is 'fail')"
    from .http import request_json
    try:
        request_json("POST", url, {"text": chat_text(x, nc.get("link") or run_link())}, timeout=15, max_retries=2)
        return "notify: sent"
    except Exception as e:  # noqa: BLE001
        return f"notify: failed ({type(e).__name__})"


def write(cfg, x: dict) -> None:
    d = cfg.reports_dir
    d.mkdir(parents=True, exist_ok=True)
    (d / "executive.json").write_text(json.dumps(x, indent=2, ensure_ascii=False))
    (d / "executive.md").write_text(markdown(x))
