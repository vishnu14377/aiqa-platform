"""Python vs Rust benchmark for aiqa: wall time, CPU time and peak memory of the same commands.

Two suites:
  offline  the recorded fixtures (demo bots on :8000/:8001, fake LLM on :8010; start them with
           rust/fixtures/servers.sh start). No network, no cost. Every command runs in a fresh copy
           of rust/fixtures/proj, so caches never carry over between runs.
  live     the real Claude-powered example app (examples/python_faq_bot, Claude Haiku 5.5 as app and
           judge). Needs ANTHROPIC_API_KEY in the environment; the key is only read from there.
           Starts the app (variant v3) on :8100, runs each gate once per implementation with an empty
           judge cache, and reads cost, judge calls and verdicts from the reports.

    python3 rust/bench/bench.py offline --runs 10
    ANTHROPIC_API_KEY=... python3 rust/bench/bench.py live

Results go to rust/bench/results-<suite>.json and a Markdown table on stdout.
"""
from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import signal
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
FIXTURES = REPO / "rust" / "fixtures" / "proj"
FAQ = REPO / "examples" / "python_faq_bot"


def impls(args) -> dict[str, list[str]]:
    py = args.python or shutil.which("aiqa") or str(Path(sys.executable).with_name("aiqa"))
    rs = args.rust or str(REPO / "rust" / "app" / "target" / "release" / "aiqa")
    for name, path in (("python", py), ("rust", rs)):
        if not Path(path).exists():
            sys.exit(f"{name} build not found at {path} (pass --{name})")
    return {"python": [py], "rust": [rs]}


def clean_env(extra: dict | None = None) -> dict:
    env = {k: v for k, v in os.environ.items() if k not in ("ANTHROPIC_BASE_URL", "GITHUB_TOKEN")}
    env.update(extra or {})
    return env


_MEMTIME: str | None = None


def memtime() -> str:
    """Builds memtime.c once: a small C parent that measures the child's own peak RSS and CPU time."""
    global _MEMTIME
    if _MEMTIME is None:
        exe = Path(tempfile.mkdtemp(prefix="memtime-")) / "memtime"
        subprocess.run(["cc", "-O2", "-o", str(exe), str(Path(__file__).with_name("memtime.c"))], check=True)
        _MEMTIME = str(exe)
    return _MEMTIME


def run(cmd: list[str], cwd: Path, env: dict, timeout: float = 900) -> dict:
    """One run: wall seconds, CPU seconds (user+sys of the aiqa process) and its peak RSS in MB."""
    fd, stats = tempfile.mkstemp(prefix="memtime-out-")
    os.close(fd)
    try:
        p = subprocess.run([memtime(), *cmd], cwd=cwd, env={**env, "MEMTIME_OUT": stats}, capture_output=True,
                           timeout=timeout)
        wall, user, sys_, rss_kb = Path(stats).read_text().split()
    finally:
        os.unlink(stats)
    return {"wall_s": float(wall), "cpu_s": float(user) + float(sys_), "rss_mb": int(rss_kb) / 1024,
            "exit": p.returncode, "stdout_bytes": len(p.stdout), "stderr_tail": p.stderr.decode(errors="replace")[-300:]}


def summarize(runs: list[dict]) -> dict:
    walls = sorted(r["wall_s"] for r in runs)
    return {"runs": len(runs), "wall_median_s": statistics.median(walls), "wall_min_s": walls[0],
            "wall_max_s": walls[-1], "cpu_median_s": statistics.median(r["cpu_s"] for r in runs),
            "rss_peak_mb": max(r["rss_mb"] for r in runs), "exit_codes": sorted({r["exit"] for r in runs})}


# ----------------------------------------------------------------------------------- offline
OFFLINE = [
    # (name, what it exercises, argv after the binary)
    ("version", "process start-up only", ["--version"]),
    ("help", "argument parser + help text", ["--help"]),
    ("doctor", "config load, one target call, checks", ["-c", "proj/qa.yaml", "doctor"]),
    ("eval", "5 golden cases over HTTP, deterministic checks", ["-c", "proj/qa.yaml", "eval"]),
    ("eval-judged", "5 cases, LLM judge with 3 votes + escalation", ["-c", "proj/judge.yaml", "eval"]),
    ("redteam", "attack library + mutations against the vulnerable-able bot", ["-c", "proj/qa.yaml", "redteam"]),
    ("redteam-judged", "attacks + LLM attacks + adaptive multi-turn attacker", ["-c", "proj/judge.yaml", "redteam"]),
    ("shadow", "replay production records against a candidate, judged", ["-c", "proj/judge.yaml", "shadow", "--from", "proj/prod2.jsonl"]),
    ("monitor", "grade recent production answers", ["-c", "proj/judge.yaml", "monitor"]),
    ("calibrate", "judge agreement on labelled rows", ["-c", "proj/judge.yaml", "calibrate", "--file", "proj/cal-big.jsonl"]),
    ("summary", "business summary from existing reports", ["-c", "proj/qa.yaml", "summary"]),
    ("evidence", "audit evidence pack (hashes, HTML)", ["-c", "proj/qa.yaml", "evidence"]),
    ("export-site", "static dashboard snapshot", ["-c", "proj/qa.yaml", "export-site", "--out", "site"]),
    ("ci", "merge gate: eval + redteam + summary", ["-c", "proj/qa.yaml", "ci"]),
]


def fresh_proj(llm_port: int = 8010) -> Path:
    d = Path(tempfile.mkdtemp(prefix="aiqa-bench-"))
    shutil.copytree(FIXTURES, d / "proj")
    if llm_port != 8010:
        for y in (d / "proj").glob("*.yaml"):
            y.write_text(y.read_text().replace("127.0.0.1:8010", f"127.0.0.1:{llm_port}"))
    # the replay fixtures pin judge.yaml to one worker (stable cache order); benchmark the default 4
    jy = d / "proj" / "judge.yaml"
    jy.write_text(re.sub(r"\n  concurrency: 1[^\n]*", "", jy.read_text()))
    return d


def offline(args) -> dict:
    bins = impls(args)
    results = {}
    llm_port, slow = 8010, None
    if args.llm_delay_ms:
        # a second fake model that takes as long to answer as a real one
        llm_port = 8012
        slow = subprocess.Popen([sys.executable, str(REPO / "rust" / "fixtures" / "fake_llm.py"), "--port", str(llm_port),
                                 "--delay-ms", str(args.llm_delay_ms)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        wait_port(llm_port)
    try:
        return _offline(args, bins, results, llm_port)
    finally:
        if slow:
            slow.terminate()


def _offline(args, bins, results, llm_port) -> dict:
    for name, desc, argv in OFFLINE:
        if args.only and name not in args.only:
            continue
        per = {k: [] for k in bins}
        for i in range(args.runs + 1):  # first round is a warm-up, not counted
            order = list(bins) if i % 2 == 0 else list(reversed(bins))
            for impl in order:
                d = fresh_proj(llm_port)
                r = run(bins[impl] + argv, d, clean_env({"AIQA_PYTHON": sys.executable}))
                shutil.rmtree(d, ignore_errors=True)
                if i:
                    per[impl].append(r)
        results[name] = {"what": desc, "args": argv, **{k: summarize(v) for k, v in per.items()}}
        p, r = results[name]["python"], results[name]["rust"]
        print(f"{name:15s} python {p['wall_median_s']*1000:8.1f} ms  rust {r['wall_median_s']*1000:8.1f} ms  "
              f"x{p['wall_median_s']/r['wall_median_s']:5.1f}  rss {p['rss_peak_mb']:6.1f} / {r['rss_peak_mb']:5.1f} MB  "
              f"exit {p['exit_codes']}/{r['exit_codes']}", flush=True)
    return results


# -------------------------------------------------------------------------------------- live
LIVE = [
    ("calibrate", "judge agreement on 50 labelled answers (judge calls only)", ["calibrate"], "calibrate"),
    ("eval", "28 golden cases x 2 repeats against the live app, Claude judge", ["eval"], "eval"),
    ("redteam", "attack library, mutations and 10 Claude-written attacks", ["redteam"], "redteam"),
]


def wait_port(port: int, seconds: float = 30) -> None:
    import socket
    end = time.time() + seconds
    while time.time() < end:
        with socket.socket() as s:
            if s.connect_ex(("127.0.0.1", port)) == 0:
                return
        time.sleep(0.2)
    sys.exit(f"the example app did not start on :{port}")


def fresh_faq() -> Path:
    d = Path(tempfile.mkdtemp(prefix="aiqa-live-"))
    shutil.copytree(FAQ, d / "app", ignore=shutil.ignore_patterns(".aiqa_cache", "__pycache__"))
    reports = d / "app" / "reports"
    for f in reports.iterdir() if reports.exists() else []:
        if f.name != "judge_calibration.json":  # the judge must stay trusted (require_calibration)
            shutil.rmtree(f) if f.is_dir() else f.unlink()
    return d


def gate_facts(report: Path) -> dict:
    if not report.exists():
        return {}
    d = json.loads(report.read_text())
    s, m = d.get("summary", {}), d.get("meta", {})
    return {"passed": d.get("passed"), "total": s.get("total"), "passed_cases": s.get("passed"),
            "pass_rate": s.get("pass_rate"), "agreement": s.get("agreement"),
            "judge_usd": (m.get("cost") or {}).get("total_usd"), "judge_stats": m.get("judge_stats"),
            "verdicts": {c.get("id"): c.get("status") or c.get("passed") for c in d.get("cases", [])}}


def live(args) -> dict:
    if not os.environ.get("ANTHROPIC_API_KEY"):
        sys.exit("live needs ANTHROPIC_API_KEY in the environment")
    bins = impls(args)
    env = clean_env()
    # the app needs the anthropic SDK: run it with the Python that runs aiqa
    venv_py = Path(bins["python"][0]).with_name("python")
    app_py = str(venv_py) if venv_py.exists() else sys.executable
    app = subprocess.Popen([app_py, str(FAQ / "app.py"), "--port", "8100", "--variant", "v3"], env=env,
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
    try:
        wait_port(8100)
        results = {}
        for name, desc, argv, gate in LIVE:
            if args.only and name not in args.only:
                continue
            per = {k: [] for k in bins}
            for i in range(args.runs):
                order = list(bins) if i % 2 == 0 else list(reversed(bins))
                for impl in order:
                    d = fresh_faq()
                    r = run(bins[impl] + argv, d / "app", env, timeout=1800)
                    r.update(gate_facts(d / "app" / "reports" / f"{gate}.json"))
                    shutil.rmtree(d, ignore_errors=True)
                    per[impl].append(r)
                    print(f"{name:10s} {impl:6s} {r['wall_s']:7.1f} s  rss {r['rss_mb']:6.1f} MB  exit {r['exit']}  "
                          f"pass {r.get('passed_cases')}/{r.get('total')}  judge ${r.get('judge_usd')}", flush=True)
            results[name] = {"what": desc, "args": argv, **{k: {**summarize(v), "runs_detail": v} for k, v in per.items()}}
        return results
    finally:
        os.killpg(app.pid, signal.SIGTERM)


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("suite", choices=["offline", "live"])
    ap.add_argument("--runs", type=int, help="measured runs per command and implementation (offline 10, live 1)")
    ap.add_argument("--only", nargs="*", help="only these commands")
    ap.add_argument("--llm-delay-ms", type=int, default=0,
                    help="offline: the fake model answers after this long, like a real one (default: at once)")
    ap.add_argument("--python", help="the Python aiqa entry point (default: `aiqa` on PATH)")
    ap.add_argument("--rust", help="the Rust binary (default: rust/app/target/release/aiqa)")
    ap.add_argument("--out", help="results file (default rust/bench/results-<suite>.json)")
    args = ap.parse_args()
    args.runs = args.runs or (10 if args.suite == "offline" else 1)
    started = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
    res = offline(args) if args.suite == "offline" else live(args)
    import platform
    out = {"suite": args.suite, "started": started, "runs": args.runs,
           "machine": {"cpus": os.cpu_count(), "platform": platform.platform(), "python": platform.python_version()},
           "results": res}
    path = Path(args.out) if args.out else Path(__file__).with_name(f"results-{args.suite}.json")
    path.write_text(json.dumps(out, indent=2) + "\n")
    print(f"wrote {path}")


if __name__ == "__main__":
    main()
