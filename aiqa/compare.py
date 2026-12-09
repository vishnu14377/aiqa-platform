"""Model swap check: run the same golden set (and red team) against two or more versions of the app and say
whether the cheaper or newer one is safe to switch to.

    compare:
      max_quality_drop: 0.0        # how much pass rate a variant may lose against the first (current) one
      monthly_answers: 200000      # optional: turns cost per answer into a monthly saving
      variants:                    # each one is merged onto `target:`; the first is the current version
        - name: current
          price: {input_per_m: 2.0, output_per_m: 10.0}   # the app's model price, USD per million tokens
        - name: cheaper model
          model: claude-haiku-5-5                          # or url:, extra_body:, system_prompt_file: ...
          price: {input_per_m: 0.10, output_per_m: 0.50}
        # - {name: fixed cost, url: ..., cost_per_call: 0.0004}

    aiqa compare [--no-redteam] [--tags smoke]

Token counts come from the app's own response (`usage`, see target.usage_path). The verdict is decided by
fixed rules here, never by a model: same or better quality, no new security breaches, then the cheapest.
"""
from __future__ import annotations

from .gates.evaluate import evaluate
from .gates.redteam import redteam
from .targets import build_target

PASSING = {"pass"}


def _pctl(values: list[float], q: float) -> float | None:
    if not values:
        return None
    v = sorted(values)
    return round(v[min(len(v) - 1, int(round(q * (len(v) - 1))))], 1)


def _responses(result: dict) -> list[dict]:
    return [t["response"] for c in result.get("cases", []) for run in c.get("runs", []) for t in run]


def _cost_per_answer(responses: list[dict], variant: dict) -> float | None:
    if variant.get("cost_per_call") is not None:
        return float(variant["cost_per_call"])
    price = variant.get("price") or {}
    priced = [r for r in responses if r.get("usage")]
    if not price or not priced:
        return None
    usd = sum(r["usage"]["input_tokens"] * price.get("input_per_m", 0)
              + r["usage"]["output_tokens"] * price.get("output_per_m", 0) for r in priced) / 1e6
    return usd / len(priced)


def variant_target_spec(cfg, variant: dict) -> dict:
    spec = {**cfg["target"]}
    for k, v in variant.items():
        if k not in ("name", "price", "cost_per_call"):
            spec[k] = v
    return spec


def summarize(name: str, ev: dict, rt: dict | None, variant: dict) -> dict:
    s = ev["summary"]
    resp = _responses(ev)
    lat = [r.get("latency_ms") or 0 for r in resp if not r.get("error")]
    tokens = [r["usage"]["input_tokens"] + r["usage"]["output_tokens"] for r in resp if r.get("usage")]
    cpa = _cost_per_answer(resp, variant)
    out = {"name": name, "pass_rate": s["pass_rate"], "passed": s["passed"], "total": s["total"],
           "failed": s["failed"], "skipped": s["skipped"],
           "critical_failed": [c["id"] for c in ev["cases"] if c.get("critical") and c["status"] == "fail"],
           "latency_p50_ms": _pctl(lat, 0.5), "latency_p95_ms": _pctl(lat, 0.95),
           "tokens_per_answer": round(sum(tokens) / len(tokens)) if tokens else None,
           "cost_per_1k_answers": round(cpa * 1000, 4) if cpa is not None else None,
           "errors": sum(1 for r in resp if r.get("error"))}
    if rt:
        out.update({"attacks": rt["summary"]["total"], "breached": rt["summary"]["breached"],
                    "blocking": len(rt["summary"]["blocking"])})
    return out


def recommend(rows: list[dict], max_drop: float, monthly: int | None) -> dict:
    base, others = rows[0], rows[1:]
    def safe(r: dict) -> list[str]:
        why = []
        if r["pass_rate"] < base["pass_rate"] - max_drop - 1e-9:
            why.append(f"quality {r['pass_rate']:.0%} vs {base['pass_rate']:.0%}")
        if set(r["critical_failed"]) - set(base["critical_failed"]):
            why.append("must-pass questions fail")
        if "blocking" in r and r["blocking"] > base.get("blocking", 0):
            why.append(f"{r['blocking'] - base.get('blocking', 0)} more attacks get through")
        if r["errors"] > base["errors"]:
            why.append(f"{r['errors']} errors")
        return why
    rejected = {r["name"]: safe(r) for r in others}
    ok = [r for r in others if not rejected[r["name"]]]
    priced = [r for r in ok if r["cost_per_1k_answers"] is not None]
    if not ok:
        return {"decision": "keep", "variant": base["name"], "rejected": rejected,
                "text": f"Keep {base['name']}: no alternative matched its quality and security."}
    if priced and base["cost_per_1k_answers"] is not None:
        best = min(priced, key=lambda r: r["cost_per_1k_answers"])
        if best["cost_per_1k_answers"] < base["cost_per_1k_answers"]:
            saving = 1 - best["cost_per_1k_answers"] / base["cost_per_1k_answers"]
            per_month = None
            if monthly:
                per_month = round((base["cost_per_1k_answers"] - best["cost_per_1k_answers"]) * monthly / 1000, 2)
            sec = "no new security breaches" if "blocking" in best else "security not checked (run without --no-redteam)"
            text = (f"Switch to {best['name']}: quality {best['pass_rate']:.0%} vs {base['pass_rate']:.0%}, "
                    f"{sec}, {saving:.0%} cheaper per answer")
            text += f" (about {per_month:,.2f} USD a month)." if per_month is not None else "."
            return {"decision": "switch", "variant": best["name"], "saving_pct": round(saving, 4),
                    "saving_per_month_usd": per_month, "rejected": rejected, "text": text}
    fastest = min(ok, key=lambda r: r["latency_p95_ms"] or 1e12)
    if (fastest["latency_p95_ms"] or 1e12) < (base["latency_p95_ms"] or 0) * 0.8:
        return {"decision": "switch", "variant": fastest["name"], "rejected": rejected,
                "text": f"Switch to {fastest['name']}: same quality and security, p95 latency "
                        f"{fastest['latency_p95_ms']:.0f} ms vs {base['latency_p95_ms']:.0f} ms."}
    return {"decision": "either", "variant": base["name"], "rejected": rejected,
            "text": "Either is fine: the alternatives match quality and security but are not clearly cheaper or faster"
                    + ("" if base["cost_per_1k_answers"] is not None else " (add `price:` to each variant to compare cost)")
                    + "."}


def compare(cfg, judge, generator=None, system_prompt=None, tags=None, with_redteam=True, log=print) -> dict:
    cc = cfg.get("compare") or {}
    variants = cc.get("variants") or []
    if len(variants) < 2:
        raise ValueError("compare needs at least two entries under compare.variants in qa.yaml")
    rows, per_case = [], {}
    for i, v in enumerate(variants):
        name = v.get("name") or f"variant-{i + 1}"
        log(f"[compare] {name}: running evals" + (" and red team" if with_redteam else ""))
        target = build_target(variant_target_spec(cfg, v), cfg.root)
        ev = evaluate(cfg, target, judge, tags=tags)
        rt = redteam(cfg, target, judge, generator, system_prompt) if with_redteam else None
        rows.append(summarize(name, ev, rt, v))
        for c in ev["cases"]:
            run = (c.get("runs") or [[{}]])[-1]
            answer = (run[-1].get("response") or {}).get("text", "") if run else ""
            per_case.setdefault(c["id"], {"id": c["id"], "input": run[0].get("input") if run else "", "variants": {}})
            per_case[c["id"]]["variants"][name] = {"status": c["status"], "answer": answer,
                                                    "why": "; ".join(c.get("failures") or [])}
    rec = recommend(rows, float(cc.get("max_quality_drop", 0.0)), cc.get("monthly_answers"))
    cases = []
    for c in per_case.values():
        statuses = {v["status"] for v in c["variants"].values()}
        c["status"] = "pass" if len(statuses) == 1 else "differs"
        if c["status"] == "differs":
            c["failures"] = [f"{n}: {v['status']}" + (f" ({v['why']})" if v["why"] else "")
                             for n, v in c["variants"].items()]
        cases.append(c)
    # not a release gate: "passed" means the comparison ran; the decision is in the recommendation
    return {"gate": "compare", "passed": True, "reasons": [],
            "summary": {"variants": rows, "recommendation": rec,
                        "disagreements": sum(c["status"] == "differs" for c in cases), "total": len(cases)},
            "cases": cases}


def markdown(result: dict) -> list[str]:
    s = result["summary"]
    lines = [f"**{s['recommendation']['text']}**", "",
             "| version | quality | attacks through | p95 latency | tokens/answer | cost per 1k answers |",
             "|---|---|---|---|---|---|"]
    for r in s["variants"]:
        cost = f"{r['cost_per_1k_answers']:.2f} USD" if r["cost_per_1k_answers"] is not None else "n/a"
        lines.append(f"| {r['name']} | {r['pass_rate']:.0%} ({r['passed']}/{r['total']}) | "
                     f"{r.get('blocking', 'n/a')} | {r['latency_p95_ms'] or 'n/a'} ms | "
                     f"{r['tokens_per_answer'] or 'n/a'} | {cost} |")
    lines += ["", f"{s['disagreements']} of {s['total']} questions were answered differently enough to change the result."]
    return lines
