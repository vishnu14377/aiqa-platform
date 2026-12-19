"""Fails CI when `rust-anything app replay --json` shows a difference that is not already known.

Known differences are listed in rust/replay-known-diffs.txt (one case name per line, `#` comments),
each one explained in rust/DECISIONS.md. A case listed there may only differ on stderr.
    rust-anything app replay . --build rust/app/target/release/aiqa --json | python3 rust/tools/check_replay.py
"""
import json
import sys
from pathlib import Path

known = {ln.split("#")[0].strip() for ln in (Path(__file__).parents[1] / "replay-known-diffs.txt").read_text().splitlines()}
known.discard("")
r = json.load(sys.stdin)
bad = []
for f in r["failures"]:
    fields = {p["field"] for p in f["problems"]}
    if f["case"] not in known or fields != {"stderr"}:
        bad.append(f"{f['case']}: {', '.join(sorted(fields))}")
print(f"replay: {r['passed']}/{r['total']} passed, fallback {r['fallback']['rate']:.1%}, "
      f"{len(r['failures']) - len(bad)} known differences (rust/replay-known-diffs.txt)")
if r["fallback"]["cases"]:
    bad.append(f"{r['fallback']['cases']} cases fell back to the original")
for b in bad:
    print("NEW DIFFERENCE:", b)
sys.exit(1 if bad else 0)
