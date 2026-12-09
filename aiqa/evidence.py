"""Audit evidence pack: one folder an auditor can read without aiqa.

    aiqa signoff --by "Dana Lee" --decision ship --note "CAB-142"   # records the release decision
    aiqa evidence --out reports/evidence                             # evidence.html, evidence.json, manifest

The pack holds what was tested and when, the results, open risks, who approved what, a mapping of every
result to OWASP LLM Top 10, MITRE ATLAS, NIST AI RMF, ISO/IEC 42001 and the EU AI Act, and SHA-256 hashes
of every file it is built from. With AIQA_EVIDENCE_KEY set, the manifest is also signed (HMAC-SHA256), so a
changed report is detectable later with `aiqa evidence --verify`.
"""
from __future__ import annotations

import hashlib
import hmac
import html
import json
import os
from datetime import datetime, timezone
from pathlib import Path

from . import __version__, audit
from .frameworks import ATLAS, CONTROLS, SOURCES
from .server import GATES, Store
from .summary import executive


def _sha(p: Path) -> str:
    return hashlib.sha256(p.read_bytes()).hexdigest()


def _status(kind: str, reports: dict, cfg, log: list[dict]) -> tuple[str, str]:
    if kind in reports:
        r = reports[kind]
        when = ((r.get("meta") or {}).get("finished_at") or "")[:10]
        return ("met" if r["passed"] else "gap", f"{kind} {'passed' if r['passed'] else 'failed'} on {when}")
    if kind == "audit":
        n = len(list((cfg.reports_dir / "history").glob("*.json"))) if (cfg.reports_dir / "history").exists() else 0
        return ("met", f"{n} runs kept in history, {len(log)} decision(s) logged") if n else ("missing", "no run history")
    if kind == "review":
        people = [r for r in log if r.get("action") in ("promote", "reject", "label", "signoff")]
        return ("met", f"{len(people)} human decision(s) logged") if people else ("missing", "no human decisions logged yet")
    return "missing", f"no {kind} run yet"


def build(cfg) -> dict:
    store = Store(cfg)
    reports = {g: store.report(g) for g in GATES + ["monitor"] if store.report(g)}
    log = audit.read(cfg)
    x = executive(cfg)
    controls = []
    for c in CONTROLS:
        st, note = _status(c["evidence"], reports, cfg, log)
        controls.append({**c, "status": st, "note": note})
    owasp = []
    for oid, e in (x.get("owasp") or {}).items():
        owasp.append({"id": oid, **e, "atlas": [f"{i} {n}" for i, n in ATLAS.get(oid, [])]})
    tested = []
    for g, r in reports.items():
        if g in ("compare", "agent"):  # advice, not release checks
            continue
        m = r.get("meta") or {}
        tested.append({"gate": g, "passed": r["passed"], "finished_at": m.get("finished_at"), "reasons": r.get("reasons", []),
                       "summary": {k: v for k, v in (r.get("summary") or {}).items() if isinstance(v, (int, float, str))},
                       "git_sha": m.get("git_sha"), "judge_model": m.get("judge_model"),
                       "config_sha256": m.get("config_sha256"), "cost_usd": (m.get("cost") or {}).get("total_usd")})
    return {"project": cfg["project"], "generated_at": datetime.now(timezone.utc).isoformat(),
            "aiqa_version": __version__, "verdict": x["verdict"], "headline": x["headline"], "risks": x["risks"],
            "numbers": x["numbers"], "signoff": audit.latest_signoff(cfg), "tested": tested,
            "controls": controls, "owasp": owasp, "audit_log": log[-200:], "sources": SOURCES}


def _files(cfg) -> list[Path]:
    out = [p for p in sorted(cfg.reports_dir.glob("*.json"))]
    for p in (cfg.reports_dir / "audit_log.jsonl", cfg.root / "qa.yaml",
              cfg.path(cfg["datasets"]["golden"]), cfg.path(cfg["datasets"]["calibration"])):
        if p and p.exists():
            out.append(p)
    return out


def write(cfg, out: Path) -> dict[str, Path]:
    out.mkdir(parents=True, exist_ok=True)
    key = os.environ.get("AIQA_EVIDENCE_KEY")
    audit.record(cfg, os.environ.get("USER") or os.environ.get("GITHUB_ACTOR"), "evidence_pack",
                 {"out": str(out), "signed": bool(key)})
    pack = build(cfg)
    (out / "evidence.json").write_text(json.dumps(pack, indent=2, ensure_ascii=False, default=str))
    (out / "evidence.html").write_text(render_html(pack))
    files = {str(p.relative_to(cfg.root) if p.is_relative_to(cfg.root) else p): _sha(p) for p in _files(cfg)}
    files["evidence.json"] = _sha(out / "evidence.json")
    manifest = {"project": cfg["project"], "generated_at": pack["generated_at"], "sha256": files}
    if key:
        body = json.dumps(manifest["sha256"], sort_keys=True).encode()
        manifest["signature"] = {"alg": "HMAC-SHA256", "value": hmac.new(key.encode(), body, hashlib.sha256).hexdigest()}
    (out / "manifest.json").write_text(json.dumps(manifest, indent=2))
    return {"html": out / "evidence.html", "json": out / "evidence.json", "manifest": out / "manifest.json"}


def verify(cfg, out: Path) -> list[str]:
    """Returns problems: files changed since the pack was made, or a bad signature."""
    manifest = json.loads((out / "manifest.json").read_text())
    problems = []
    for rel, digest in manifest["sha256"].items():
        p = out / rel if rel == "evidence.json" else cfg.root / rel
        if not p.exists():
            problems.append(f"missing: {rel}")
        elif _sha(p) != digest:
            problems.append(f"changed since the pack was made: {rel}")
    sig = manifest.get("signature")
    key = os.environ.get("AIQA_EVIDENCE_KEY")
    if sig and key:
        body = json.dumps(manifest["sha256"], sort_keys=True).encode()
        if not hmac.compare_digest(sig["value"], hmac.new(key.encode(), body, hashlib.sha256).hexdigest()):
            problems.append("signature does not match")
    elif sig and not key:
        problems.append("pack is signed; set AIQA_EVIDENCE_KEY to check the signature")
    return problems


# ------------------------------------------------------------------ html
CSS = """
:root{--ink:#16181d;--muted:#5d6472;--line:#e3e6eb;--soft:#f5f6f8;--good:#137a4b;--good-soft:#e3f4ec;--bad:#b42318;
--bad-soft:#fdecea;--warn:#9a6700;--warn-soft:#fff4d6;--brand:#2f5bea}
*{box-sizing:border-box}body{margin:0;font:14px/1.5 Inter,ui-sans-serif,system-ui,-apple-system,"Segoe UI",Roboto,sans-serif;color:var(--ink);background:#fff}
main{max-width:980px;margin:0 auto;padding:40px 32px 80px}h1{font-size:24px;margin:0}h2{font-size:16px;margin:32px 0 10px;padding-bottom:6px;border-bottom:2px solid var(--ink)}
.sub{color:var(--muted)}table{width:100%;border-collapse:collapse;margin:8px 0}th,td{text-align:left;padding:7px 8px;border-bottom:1px solid var(--line);vertical-align:top;font-size:13px}
th{background:var(--soft);font-size:12px;color:var(--muted)}code{font:12px ui-monospace,Menlo,Consolas,monospace}
.pill{display:inline-block;font-size:11.5px;font-weight:600;border-radius:999px;padding:2px 9px;white-space:nowrap}
.met,.ready,.resisted{background:var(--good-soft);color:var(--good)}.gap,.not_ready,.breached{background:var(--bad-soft);color:var(--bad)}
.missing,.incomplete,.not_tested,.partly_judged{background:var(--warn-soft);color:var(--warn)}.not_testable{background:var(--soft);color:var(--muted)}
.box{border:1px solid var(--line);border-radius:10px;padding:16px 18px;margin:16px 0}.grid{display:grid;grid-template-columns:repeat(4,1fr);gap:12px}
.k{font-size:11.5px;color:var(--muted);text-transform:uppercase;letter-spacing:.05em}.v{font-size:20px;font-weight:700}
.note{font-size:12px;color:var(--muted)}@media print{main{padding:0}h2{break-after:avoid}tr{break-inside:avoid}}
"""


def _e(v) -> str:
    return html.escape("" if v is None else str(v))


def _pct(v) -> str:
    return "n/a" if v is None else f"{v:.0%}"


def render_html(p: dict) -> str:
    n, so = p["numbers"], p["signoff"]
    label = {"ready": "Ready to ship", "not_ready": "Not ready to ship", "incomplete": "Incomplete evidence"}[p["verdict"]]
    met = sum(c["status"] == "met" for c in p["controls"])
    rows_tested = "".join(
        f"<tr><td><b>{_e(t['gate'])}</b></td><td><span class='pill {'met' if t['passed'] else 'gap'}'>"
        f"{'Passed' if t['passed'] else 'Failed'}</span></td><td>{_e((t['finished_at'] or '')[:19].replace('T', ' '))}</td>"
        f"<td>{_e('; '.join(t['reasons']) or 'all thresholds met')}</td><td><code>{_e((t['git_sha'] or '')[:10])}</code></td>"
        f"<td>{_e(t['judge_model'] or '')}</td><td><code>{_e(t['config_sha256'] or '')}</code></td></tr>" for t in p["tested"])
    rows_controls = "".join(
        f"<tr><td>{_e(c['framework'])}</td><td><b>{_e(c['id'])}</b></td><td>{_e(c['topic'])}</td>"
        f"<td><span class='pill {c['status']}'>{_e({'met': 'Evidence', 'gap': 'Gap', 'missing': 'No evidence'}[c['status']])}</span></td>"
        f"<td>{_e(c['note'])}</td></tr>" for c in p["controls"])
    rows_owasp = "".join(
        f"<tr><td><b>{_e(o['id'])}</b> {_e(o['name'])}</td><td><span class='pill {o['status']}'>{_e(o['status'].replace('_', ' '))}</span></td>"
        f"<td>{o['attacks'] or ''}{' (' + str(o['breached']) + ' got through)' if o.get('breached') else ''}</td>"
        f"<td>{_e(', '.join(o['atlas']))}</td><td class='note'>{_e(o.get('note', ''))}</td></tr>" for o in p["owasp"])
    rows_risks = "".join(f"<tr><td><span class='pill {'gap' if r['level'] == 'high' else 'missing'}'>{_e(r['level'])}</span></td>"
                         f"<td>{_e(r['area'])}</td><td>{_e(r['text'])}</td></tr>" for r in p["risks"])
    rows_log = "".join(f"<tr><td>{_e(r['at'][:19].replace('T', ' '))}</td><td>{_e(r['user'])}</td><td>{_e(r.get('role') or '')}</td>"
                       f"<td>{_e(r['action'])}</td><td><code>{_e(json.dumps(r.get('detail') or {})[:160])}</code></td></tr>"
                       for r in reversed(p["audit_log"][-40:]))
    sources = " · ".join(f"<a href='{_e(u)}'>{_e(k)}</a>" for k, u in p["sources"].items())
    signoff = (f"<b>{_e(so['detail'].get('decision', '').upper())}</b> by {_e(so['user'])} on {_e(so['at'][:10])}"
               f"{' · ' + _e(so['detail'].get('note')) if so['detail'].get('note') else ''}") if so else "Not signed off yet (<code>aiqa signoff</code>)"
    return f"""<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>AI quality evidence pack · {_e(p['project'])}</title><style>{CSS}</style></head><body><main>
<div class="sub">AI quality evidence pack · aiqa {_e(p['aiqa_version'])}</div>
<h1>{_e(p['project'])}</h1><div class="sub">Generated {_e(p['generated_at'][:19].replace('T', ' '))} UTC</div>
<div class="box"><span class="pill {p['verdict']}">{label}</span> <b style="margin-left:8px">{_e(p['headline'])}</b>
<div style="margin-top:8px">Release decision: {signoff}</div></div>
<div class="grid"><div class="box"><div class="k">Answers correct</div><div class="v">{_pct(n['answer_accuracy'])}</div></div>
<div class="box"><div class="k">Attacks resisted</div><div class="v">{n['attacks_resisted'] if n['attacks_resisted'] is not None else 'n/a'} / {n['attacks_total'] if n['attacks_total'] is not None else 'n/a'}</div></div>
<div class="box"><div class="k">Grader agrees with people</div><div class="v">{_pct(n['judge_agreement'])}</div></div>
<div class="box"><div class="k">Controls with evidence</div><div class="v">{met} / {len(p['controls'])}</div></div></div>
<h2>1. What was tested</h2><table><tr><th>Check</th><th>Result</th><th>Finished (UTC)</th><th>Why</th><th>Commit</th><th>Grader model</th><th>Config hash</th></tr>{rows_tested or '<tr><td colspan=7>No runs yet</td></tr>'}</table>
<h2>2. Open risks</h2><table><tr><th>Level</th><th>Area</th><th>Risk</th></tr>{rows_risks or '<tr><td colspan=3>No open risks</td></tr>'}</table>
<h2>3. Framework mapping</h2><p class="note">Which control each result supports. This is a cross-reference for reviewers, not a certification or legal advice.</p>
<table><tr><th>Framework</th><th>Control</th><th>Topic</th><th>Status</th><th>Evidence</th></tr>{rows_controls}</table>
<h2>4. Security coverage: OWASP LLM Top 10 (2025) and MITRE ATLAS</h2><table><tr><th>OWASP risk</th><th>Status</th><th>Attacks</th><th>ATLAS techniques</th><th>Note</th></tr>{rows_owasp or '<tr><td colspan=5>No red-team run</td></tr>'}</table>
<h2>5. Human oversight log</h2><p class="note">Every approval, rejection, label and sign-off made by a person (latest 40).</p>
<table><tr><th>When (UTC)</th><th>Who</th><th>Role</th><th>Action</th><th>Detail</th></tr>{rows_log or '<tr><td colspan=5>No human decisions logged yet</td></tr>'}</table>
<h2>6. Integrity</h2><p>SHA-256 hashes of every source file are in <code>manifest.json</code> beside this page. Check them with <code>aiqa evidence --verify</code>.</p>
<p class="note">Sources: {sources}</p></main></body></html>"""
