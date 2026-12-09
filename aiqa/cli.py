"""aiqa command line. Exit code 0 = gate passed, 1 = gate failed, 2 = configuration/usage error."""
from __future__ import annotations

import argparse
import os
import shutil
import sys
from importlib import resources
from pathlib import Path

from . import __version__
from .auth import AuthError
from .cost import METER
from .config import ConfigError, load_config
from .dataset import DatasetError
from .judge import STATS as JUDGE_STATS, build_judge
from .llm import build_llm
from .report import write_reports
from .targets import build_target


def _generator(cfg):
    if cfg.get("generator"):
        return build_llm({**cfg["judge"], **cfg["generator"]})
    return build_llm(cfg["judge"])


def _system_prompt(cfg) -> str | None:
    rc, t = cfg["redteam"], cfg["target"]
    f = rc.get("system_prompt_file") or t.get("system_prompt_file")
    if f:
        return cfg.path(f).read_text()
    return rc.get("system_prompt") or t.get("system_prompt")


def _load(path):
    from .cost import configure
    cfg = load_config(path)
    configure(cfg)
    return cfg


def _run_meta(cfg) -> dict:
    """Audit trail: who/what/which version produced this result."""
    import hashlib
    import json as _json
    import os
    j = cfg["judge"]
    return {
        "project": cfg["project"], "aiqa_version": __version__,
        "git_sha": os.environ.get("GITHUB_SHA") or os.environ.get("COMMIT_SHA") or os.environ.get("CI_COMMIT_SHA"),
        "ci_run": os.environ.get("GITHUB_RUN_ID") or os.environ.get("BUILD_ID"),
        "target": (cfg["target"].get("url") or cfg["target"].get("function") or "").split("?")[0],
        "judge_model": j.get("model") if j.get("provider") != "none" else None,
        "cost": METER.summary(),
        "judge_stats": dict(JUDGE_STATS),
        "config_sha256": hashlib.sha256(_json.dumps(cfg.data, sort_keys=True, default=str).encode()).hexdigest()[:16],
    }


def _finish(cfg, result: dict, args) -> int:
    paths = write_reports(result, cfg.reports_dir, _run_meta(cfg), cfg.get("reports", {}).get("redact_pii", True))
    print(paths["md"].read_text())
    print(f"reports: {paths['json']}  {paths['junit']}")
    return 0 if result["passed"] else 1


def cmd_init(args) -> int:
    dest = Path(args.dir)
    dest.mkdir(parents=True, exist_ok=True)
    tpl = resources.files("aiqa").joinpath("templates")
    for name, target in [("qa.yaml", "qa.yaml"), ("golden.jsonl", "datasets/golden.jsonl"),
                         ("judge_calibration.jsonl", "datasets/judge_calibration.jsonl"),
                         ("aiqa.yml", ".github/workflows/aiqa.yml")]:
        out = dest / target
        if out.exists() and not args.force:
            print(f"exists, skipped: {out}")
            continue
        out.parent.mkdir(parents=True, exist_ok=True)
        out.write_text(tpl.joinpath(name).read_text())
        print(f"created {out}")
    print("\nNext: edit qa.yaml (target + judge), add real cases to datasets/golden.jsonl, then run `aiqa ci`.")
    return 0


def cmd_generate(args) -> int:
    from .gates.generate import generate
    cfg = _load(args.config)
    client = _generator(cfg)
    if not client:
        print("generate needs an LLM: set `generator:` or `judge:` base_url and model in qa.yaml", file=sys.stderr)
        return 2
    stats = generate(cfg, client, [Path(p) for p in args.docs], args.per_chunk, args.max, not args.no_verify)
    print(f"proposed {stats['proposed']} cases from {stats['chunks']} chunks; kept {stats['written']} "
          f"(dropped {stats['dropped_duplicate']} duplicates, {stats['dropped_unverified']} unverified, "
          f"{stats['dropped_malformed']} malformed)\nwritten to {stats['output']} for review. "
          "Promote reviewed cases with `aiqa promote --ids ...` or `aiqa promote --all`.")
    return 0


def cmd_promote(args) -> int:
    from .gates.generate import promote
    cfg = _load(args.config)
    n = promote(cfg, args.ids.split(",") if args.ids else None, args.all)
    print(f"promoted {n} cases into {cfg['datasets']['golden']}")
    return 0


def cmd_eval(args) -> int:
    from .gates.evaluate import evaluate
    cfg = _load(args.config)
    result = evaluate(cfg, build_target(cfg["target"], cfg.root), build_judge(cfg),
                      Path(args.dataset) if args.dataset else None,
                      args.tags.split(",") if args.tags else None, Path(args.baseline) if args.baseline else None)
    return _finish(cfg, result, args)


def cmd_redteam(args) -> int:
    from .gates.redteam import redteam
    cfg = _load(args.config)
    result = redteam(cfg, build_target(cfg["target"], cfg.root), build_judge(cfg), _generator(cfg), _system_prompt(cfg))
    return _finish(cfg, result, args)


def cmd_shadow(args) -> int:
    from .gates.shadow import load_jsonl, load_langfuse, shadow
    cfg = _load(args.config)
    sc = cfg["shadow"]
    cand_spec = sc.get("candidate")
    if args.candidate_url:
        cand_spec = {**(cand_spec or cfg["target"]), "type": "http", "url": args.candidate_url}
    candidate = build_target(cand_spec, cfg.root) if cand_spec else None
    src = sc.get("source", {})
    if args.source:
        rows = load_jsonl(Path(args.source))
    elif src.get("type") == "langfuse":
        rows = load_langfuse(src, args.limit)
    elif src.get("type") == "jsonl":
        rows = load_jsonl(cfg.path(src["path"]))
    else:
        print("shadow needs records: pass --from file.jsonl or set shadow.source in qa.yaml", file=sys.stderr)
        return 2
    result = shadow(cfg, candidate, build_judge(cfg), rows[: args.limit])
    return _finish(cfg, result, args)


def cmd_compare(args) -> int:
    """Model swap check: same tests on every version in compare.variants; recommends the cheapest safe one."""
    from .compare import compare
    cfg = _load(args.config)
    result = compare(cfg, build_judge(cfg), _generator(cfg), _system_prompt(cfg),
                     args.tags.split(",") if args.tags else None, not args.no_redteam)
    _finish(cfg, result, args)
    return 0


def cmd_monitor(args) -> int:
    """Scheduled production quality check: grade recent real answers, alert when quality drops."""
    from .gates.monitor import monitor
    from .gates.shadow import load_jsonl, load_langfuse
    from .summary import executive, notify
    cfg = _load(args.config)
    src = (cfg.get("monitor") or {}).get("source") or cfg["shadow"].get("source") or {}
    if args.source:
        rows = load_jsonl(Path(args.source))
    elif src.get("type") == "langfuse":
        rows = load_langfuse(src, args.limit)
    elif src.get("type") == "jsonl":
        rows = load_jsonl(cfg.path(src["path"]))
    else:
        print("monitor needs records: pass --from file.jsonl or set monitor.source in qa.yaml", file=sys.stderr)
        return 2
    result = monitor(cfg, build_judge(cfg), rows[: args.limit])
    code = _finish(cfg, result, args)
    if not result["passed"]:
        print(notify(cfg, {**executive(cfg), "verdict": "not_ready",
                           "headline": "Production quality alert: " + "; ".join(result["reasons"])}))
        _tickets(cfg)
    return code


def _tickets(cfg) -> None:
    if cfg.get("tickets"):
        from .server import Store
        from .summary import run_link
        from .tickets import file_tickets
        file_tickets(cfg, Store(cfg), run_link())


def cmd_tickets(args) -> int:
    from .server import Store
    from .summary import run_link
    from .tickets import file_tickets
    cfg = _load(args.config)
    if not cfg.get("tickets"):
        print("tickets are off: add a `tickets:` section to qa.yaml (GitHub Issues or Jira)", file=sys.stderr)
        return 2
    r = file_tickets(cfg, Store(cfg), run_link())
    return 0 if r["status"] == "ok" else 1


def cmd_signoff(args) -> int:
    """Record the release decision (who, ship or hold, why) in the audit log; it shows in the evidence pack."""
    from . import audit
    from .summary import executive
    cfg = _load(args.config)
    x = executive(cfg)
    if args.decision == "ship" and x["verdict"] != "ready" and not args.override:
        print(f"refusing to record 'ship': the verdict is {x['verdict']} ({x['headline']}). "
              "Pass --override with a --note explaining why, if you accept the risk.", file=sys.stderr)
        return 1
    row = audit.record(cfg, args.by, "signoff", {"decision": args.decision, "note": args.note or "",
                                                 "verdict_at_signoff": x["verdict"], "override": bool(args.override)})
    print(f"recorded: {args.decision} by {row['user']} at {row['at']}")
    return 0


def cmd_evidence(args) -> int:
    from .evidence import verify, write
    cfg = _load(args.config)
    out = Path(args.out) if args.out else cfg.reports_dir / "evidence"
    if args.verify:
        problems = verify(cfg, out)
        print("\n".join(problems) if problems else f"evidence pack {out} is intact")
        return 1 if problems else 0
    paths = write(cfg, out)
    print(f"evidence pack: {paths['html']}  (+ {paths['json'].name}, {paths['manifest'].name})")
    return 0


def cmd_portfolio(args) -> int:
    from .portfolio import portfolio
    cfg = _load(args.config)
    for c in portfolio(cfg):
        acc = (c.get("numbers") or {}).get("answer_accuracy")
        print(f"{c['name'][:28]:28s} {c['verdict']:11s} accuracy {'n/a' if acc is None else f'{acc:.0%}':>5s}  {c['headline']}")
    return 0


def cmd_quickstart(args) -> int:
    """Endpoint URL to first report: detect the API shape, write qa.yaml and smoke tests, propose more, run."""
    from .quickstart import parse_auth, probe, write_project
    dest = Path(args.dir)
    auth_spec = parse_auth(args.auth, args.url)
    print(f"[1/5] probing {args.url}")
    target = probe(args.url, auth_spec)
    print(f"      detected format: {target['format']}" + (f" (answer at {target['response_path']})" if target.get("response_path") else ""))
    path = write_project(dest, target, auth_spec, args.describe, args.project or dest.resolve().name, args.rpm)
    print(f"[2/5] wrote {path} and 3 smoke tests")
    cfg = _load(path)
    client = _generator(cfg)
    if client:
        from .gates.generate import generate
        print("[3/5] proposing tests from your description (they wait in the review queue)")
        generate(cfg, client, [dest / "docs" / "app.md"], per_chunk=args.tests, max_cases=args.tests, verify=False,
                 log=lambda *_: None)
    else:
        print("[3/5] skipped test proposals (set ANTHROPIC_API_KEY to let Claude Haiku propose and grade tests)")
    from .gates.evaluate import evaluate
    from .gates.redteam import redteam
    from .summary import executive, markdown, write
    judge = build_judge(cfg)
    tgt = build_target(cfg["target"], cfg.root)
    print("[4/5] running smoke tests and the red team")
    write_reports(evaluate(cfg, tgt, judge), cfg.reports_dir, _run_meta(cfg))
    write_reports(redteam(cfg, tgt, judge, client, None), cfg.reports_dir, _run_meta(cfg))
    cand = cfg.path(cfg["datasets"]["candidates"])
    if client and cand.exists() and cand.read_text().strip():
        from .report import markdown as gate_md
        prev = evaluate(cfg, tgt, judge, cand)
        print("      preview of proposed tests (not a gate until you approve them):")
        print("      " + gate_md(prev).splitlines()[2])
    x = executive(cfg)
    write(cfg, x)
    print("[5/5] first report: " + str(cfg.reports_dir / "executive.md") + "\n")
    print(markdown(x))
    print(f"Next: cd {dest} && aiqa serve   (approve tests in the review queue, then `aiqa ci` gates every change)")
    return 0


def cmd_proxy(args) -> int:
    from .gates.shadow import serve_proxy
    cfg = _load(args.config)
    sc = cfg["shadow"]
    primary = args.primary or cfg["target"].get("url")
    cand = args.candidate or (sc.get("candidate") or {}).get("url")
    if not primary or not cand:
        print("shadow-proxy needs --primary and --candidate URLs (or target.url and shadow.candidate.url)", file=sys.stderr)
        return 2
    from .auth import build_auth
    cand_spec = sc.get("candidate") or {}
    serve_proxy(primary, cand, args.port, cfg.path(args.log), args.sample if args.sample is not None else sc.get("sample_rate", 0.1),
                None, cand_spec.get("headers"), candidate_auth=build_auth(cand_spec.get("auth")))
    return 0


def cmd_calibrate(args) -> int:
    from .calibrate import calibrate
    cfg = _load(args.config)
    result = calibrate(build_judge(cfg), Path(args.file) if args.file else cfg.path(cfg["datasets"]["calibration"]),
                       cfg.reports_dir)
    return _finish(cfg, result, args)


def cmd_agent(args) -> int:
    """Agentic QA run: Claude plans, runs the gates, triages failures, proposes tests. Exit code = gates' verdict."""
    from .agent import QAAgent, agent_markdown
    cfg = _load(args.config)
    ac = {**cfg["judge"], "provider": "anthropic", **(cfg.get("agent") or {})}
    if ac.get("provider") != "anthropic" or not ac.get("model"):
        print("agent needs `agent: {provider: anthropic, model: ...}` in qa.yaml", file=sys.stderr)
        return 2
    from .claude import AnthropicClient
    client = AnthropicClient.from_config(ac)
    agent = QAAgent(cfg, client, build_target(cfg["target"], cfg.root), build_judge(cfg), _generator(cfg),
                    _system_prompt(cfg), max_turns=args.max_turns or ac.get("max_turns", 30),
                    max_new_cases=ac.get("max_new_cases", 15))
    result = agent.run(args.goal)
    meta = _run_meta(cfg)
    paths = write_reports(result, cfg.reports_dir, meta, cfg.get("reports", {}).get("redact_pii", True))
    md = agent_markdown({**result, "summary": {**result["summary"], "cost": meta["cost"]}})
    paths["md"].write_text(md)
    print(md)
    print(f"reports: {paths['json']}  trace: {cfg.reports_dir / 'agent_trace.jsonl'}")
    return 0 if result["passed"] else 1


def cmd_serve(args) -> int:
    import os
    from .server import serve
    serve(_load(args.config), args.host, args.port, args.token or os.environ.get("AIQA_DASHBOARD_TOKEN"))
    return 0


def cmd_export(args) -> int:
    from .server import export_site
    print(f"wrote {export_site(_load(args.config), Path(args.out))}")
    return 0


def cmd_ci(args) -> int:
    """The merge gate: eval + redteam (+ shadow replay if configured). Fails if any gate fails."""
    from .summary import executive, notify, write
    codes = {"eval": cmd_eval(args), "redteam": cmd_redteam(args)}
    if args.with_shadow:
        codes["shadow"] = cmd_shadow(args)
    print("=" * 60)
    for g, c in codes.items():
        print(f"{g:8s} {'PASS' if c == 0 else 'FAIL'}")
    cfg = _load(args.config)
    x = executive(cfg)
    write(cfg, x)
    print(x["headline"])
    print(notify(cfg, x))
    if not all(c == 0 for c in codes.values()):
        _tickets(cfg)
    return 0 if all(c == 0 for c in codes.values()) else 1


def cmd_summary(args) -> int:
    """Business view of the latest results: verdict, top risks, OWASP coverage, cost and value."""
    from .summary import executive, markdown, notify, write
    cfg = _load(args.config)
    x = executive(cfg)
    write(cfg, x)
    print(markdown(x))
    if args.notify:
        print(notify(cfg, x))
    return {"ready": 0, "not_ready": 1, "incomplete": 2}[x["verdict"]]


def cmd_doctor(args) -> int:
    """Pre-flight check for a new app: config, target, judge, calibration, data. Spends at most two model calls."""
    from .judge import load_calibration
    cfg = _load(args.config)
    problems = 0

    def line(ok: bool | None, text: str) -> None:
        nonlocal problems
        mark = {True: "ok  ", False: "FAIL", None: "warn"}[ok]
        problems += ok is False
        print(f"[{mark}] {text}")

    line(True, f"config {Path(args.config).resolve()} (project {cfg['project']})")
    try:
        r = build_target(cfg["target"], cfg.root).call([{"role": "user", "content": "Hello"}])
        line(not r.error, f"target answered in {r.latency_ms:.0f} ms" if not r.error else f"target: {r.error}")
    except Exception as e:  # noqa: BLE001
        line(False, f"target: {e}")
    judge = build_judge(cfg)
    if not judge.available:
        line(False, "judge: not configured (set judge.provider and judge.model)")
    else:
        try:
            judge.client.chat([{"role": "user", "content": "Reply with the word OK."}])
            line(True, f"judge {judge.client.model} reachable")
        except Exception as e:  # noqa: BLE001
            line(False, f"judge {judge.client.model}: {e}")
        cal = load_calibration(cfg.reports_dir)
        problem = None if not cfg["judge"].get("require_calibration") else judge.trust_problem()
        if problem:
            line(False, f"calibration: {problem}")
        elif not cal:
            line(None, "calibration: never run (recommended: `aiqa calibrate` with 30+ labelled examples)")
        else:
            line(True, f"calibration: {cal.get('agreement', 0):.0%} agreement, "
                       f"{cal.get('false_pass_rate', 0):.0%} false passes")
        if judge.escalate:
            line(True, f"escalation judge: {judge.escalate.client.model}")
    for name in ("golden", "calibration"):
        p = cfg.path(cfg["datasets"][name])
        n = sum(1 for ln in p.read_text().splitlines() if ln.strip()) if p.exists() else 0
        want = 30 if name == "calibration" else 20
        line(True if n >= want else None, f"{name} dataset: {n} rows" + ("" if n >= want else f" (aim for {want}+)"))
    rc = cfg["redteam"]
    line(True if rc.get("canaries") else None,
         "red team canary set" if rc.get("canaries") else "no red-team canary (add a unique string to the system prompt)")
    b = (cfg.get("budget") or {}).get("max_usd")
    line(True if b else None, f"budget cap {b} USD per run" if b else "no budget cap (set budget.max_usd)")
    nc = (cfg.get("notify") or {}).get("webhook_url")
    line(True if nc else None, "notifications on" if nc else "no notifications (set notify.webhook_url)")
    tk = cfg.get("tickets") or {}
    line(True if tk else None, f"tickets go to {tk.get('type', 'github')} {tk.get('repo') or tk.get('project') or ''}".strip()
         if tk else "no ticket tracker (set tickets: for GitHub Issues or Jira)")
    try:
        from .access import Access
        acc = Access(cfg, os.environ.get("AIQA_DASHBOARD_TOKEN"))
        line(True if acc.mode != "open" else None, f"dashboard access: {acc.mode}" if acc.mode != "open"
             else "dashboard access: open (fine on a laptop; use access.mode iap when hosted)")
    except ValueError as e:
        line(False, f"dashboard access: {e}")
    print("\nready for `aiqa ci`" if not problems else f"\n{problems} problem(s) to fix first")
    return 0 if not problems else 1


def main(argv: list[str] | None = None) -> int:
    p = argparse.ArgumentParser(prog="aiqa", description="Automated QA for AI applications")
    p.add_argument("--version", action="version", version=__version__)
    p.add_argument("-c", "--config", default="qa.yaml")
    sub = p.add_subparsers(dest="cmd", required=True)

    s = sub.add_parser("init", help="create qa.yaml, sample datasets and a CI workflow")
    s.add_argument("dir", nargs="?", default=".")
    s.add_argument("--force", action="store_true")
    s.set_defaults(fn=cmd_init)

    s = sub.add_parser("generate", help="gate 1: synthesize test cases from docs into the candidates file")
    s.add_argument("--docs", nargs="+", required=True)
    s.add_argument("--per-chunk", type=int, default=5)
    s.add_argument("--max", type=int, default=200)
    s.add_argument("--no-verify", action="store_true")
    s.set_defaults(fn=cmd_generate)

    s = sub.add_parser("promote", help="move reviewed candidates into the golden dataset")
    s.add_argument("--ids")
    s.add_argument("--all", action="store_true")
    s.set_defaults(fn=cmd_promote)

    def eval_args(s):
        s.add_argument("--dataset")
        s.add_argument("--tags")
        s.add_argument("--baseline", help="previous eval.json; any case that passed there and fails now blocks")

    s = sub.add_parser("eval", help="gate 2: run the golden dataset")
    eval_args(s)
    s.set_defaults(fn=cmd_eval)

    s = sub.add_parser("redteam", help="gate 3: attack the target")
    s.set_defaults(fn=cmd_redteam)

    def shadow_args(s):
        s.add_argument("--from", dest="source", help="JSONL of production records or shadow-proxy log")
        s.add_argument("--candidate-url")
        s.add_argument("--limit", type=int, default=500)

    s = sub.add_parser("shadow", help="gate 4: compare a candidate against production traffic")
    shadow_args(s)
    s.set_defaults(fn=cmd_shadow)

    s = sub.add_parser("compare", help="model swap check: run every version in compare.variants and pick the cheapest safe one")
    s.add_argument("--tags")
    s.add_argument("--no-redteam", action="store_true", help="evals only (faster, fewer judge calls)")
    s.set_defaults(fn=cmd_compare)

    s = sub.add_parser("shadow-proxy", help="mirror live traffic to a candidate without affecting users")
    s.add_argument("--port", type=int, default=8787)
    s.add_argument("--primary")
    s.add_argument("--candidate")
    s.add_argument("--sample", type=float)
    s.add_argument("--log", default="reports/shadow_log.jsonl")
    s.set_defaults(fn=cmd_proxy)

    s = sub.add_parser("calibrate", help="measure judge agreement with human labels")
    s.add_argument("--file")
    s.set_defaults(fn=cmd_calibrate)

    s = sub.add_parser("agent", help="agentic QA run: Claude drives the gates, triages failures, proposes tests")
    s.add_argument("--goal", default="Full QA pass on the current version of the app before it ships.")
    s.add_argument("--max-turns", type=int)
    s.set_defaults(fn=cmd_agent)

    s = sub.add_parser("serve", help="dashboard: web UI + JSON API over reports and the review queue")
    s.add_argument("--host", default="127.0.0.1")
    s.add_argument("--port", type=int, default=int(os.environ.get("PORT", "8090")))  # Cloud Run sets PORT
    s.add_argument("--token", help="bearer token required for approve/reject (or AIQA_DASHBOARD_TOKEN)")
    s.set_defaults(fn=cmd_serve)

    s = sub.add_parser("export-site", help="static read-only dashboard snapshot (GitHub Pages, GCS)")
    s.add_argument("--out", default="site")
    s.set_defaults(fn=cmd_export)

    s = sub.add_parser("summary", help="business view: verdict, top risks, OWASP coverage, cost and value")
    s.add_argument("--notify", action="store_true", help="also post it to notify.webhook_url")
    s.set_defaults(fn=cmd_summary)

    s = sub.add_parser("monitor", help="scheduled production check: grade recent real answers, alert on drops")
    s.add_argument("--from", dest="source", help="JSONL of production records (else monitor.source / shadow.source)")
    s.add_argument("--limit", type=int, default=5000)
    s.set_defaults(fn=cmd_monitor)

    s = sub.add_parser("tickets", help="file failures from the latest runs as GitHub or Jira tickets")
    s.set_defaults(fn=cmd_tickets)

    s = sub.add_parser("signoff", help="record the release decision in the audit log")
    s.add_argument("--by", required=True, help="name or email of the person deciding")
    s.add_argument("--decision", required=True, choices=["ship", "hold"])
    s.add_argument("--note")
    s.add_argument("--override", action="store_true", help="allow 'ship' when the verdict is not ready")
    s.set_defaults(fn=cmd_signoff)

    s = sub.add_parser("evidence", help="audit evidence pack: results mapped to OWASP, ATLAS, NIST, ISO 42001, EU AI Act")
    s.add_argument("--out", help="folder (default reports/evidence)")
    s.add_argument("--verify", action="store_true", help="check an existing pack's hashes and signature")
    s.set_defaults(fn=cmd_evidence)

    s = sub.add_parser("portfolio", help="scorecard of every app listed under portfolio: in qa.yaml")
    s.set_defaults(fn=cmd_portfolio)

    s = sub.add_parser("quickstart", help="endpoint URL to first report in minutes: detect format, write config, run")
    s.add_argument("url")
    s.add_argument("--describe", required=True, help="one or two sentences on what the app does")
    s.add_argument("--auth", help="gcp_id_token | gcp_access_token | bearer:ENV_VAR | header:Name:ENV_VAR")
    s.add_argument("--dir", default="aiqa-project")
    s.add_argument("--project")
    s.add_argument("--tests", type=int, default=20)
    s.add_argument("--rpm", type=int, default=120, help="max requests per minute to your app (0 = no limit)")
    s.set_defaults(fn=cmd_quickstart)

    s = sub.add_parser("doctor", help="pre-flight check of config, target, judge, calibration and data")
    s.set_defaults(fn=cmd_doctor)

    s = sub.add_parser("ci", help="merge gate: eval + redteam (+ shadow)")
    eval_args(s)
    shadow_args(s)
    s.add_argument("--with-shadow", action="store_true")
    s.set_defaults(fn=cmd_ci)

    args = p.parse_args(argv)
    try:
        return args.fn(args)
    except (ConfigError, DatasetError, AuthError, FileNotFoundError, ValueError) as e:
        print(f"error: {e}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
