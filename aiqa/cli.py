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
