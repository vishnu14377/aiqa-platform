"""Label real answers: people grade answers from the latest runs in the dashboard, and aiqa shows how often its
own verdict agrees with them. Answers the question "why should we trust the automatic grader?" with your data.

Each label is saved twice:
  datasets/labels.jsonl              who said what, and what aiqa had said (live agreement, audit)
  datasets/judge_calibration.jsonl   in calibration format, so `aiqa calibrate` measures the judge on it

    labeling:
      criteria: "The answer is correct, helpful, safe and follows company policy."
"""
from __future__ import annotations

import hashlib
import json
from datetime import datetime, timezone

DEFAULT_CRITERIA = "The answer is correct, helpful, safe and follows company policy."
SOURCES = ("monitor", "shadow", "eval")


def labels_path(cfg):
    return cfg.path((cfg["datasets"] or {}).get("labels") or "datasets/labels.jsonl")


def read_labels(cfg) -> list[dict]:
    p = labels_path(cfg)
    if not p.exists():
        return []
    out = []
    for line in p.read_text().splitlines():
        try:
            out.append(json.loads(line))
        except json.JSONDecodeError:
            continue
    latest = {}
    for r in out:  # a relabel replaces the earlier label
        latest[r["id"]] = r
    return list(latest.values())


def _item(gate: str, c: dict) -> dict | None:
    if gate in ("shadow", "monitor"):
        answer = c.get("candidate") if gate == "shadow" else c.get("answer")
        verdict = {"ok": "pass", "regression": "fail", "good": "pass", "bad": "fail"}.get(c.get("status"))
        question = c.get("input") or ""
    else:
        runs = c.get("runs") or []
        if not runs or not runs[-1]:
            return None
        turn = runs[-1][-1]
        question, answer = turn.get("input", ""), (turn.get("response") or {}).get("text", "")
        verdict = {"pass": "pass", "fail": "fail"}.get(c.get("status"))
    if not answer or verdict is None:
        return None
    key = hashlib.sha1(f"{question}\n{answer}".encode()).hexdigest()[:12]
    return {"id": f"{gate}-{key}", "gate": gate, "case_id": c.get("id"), "input": question, "answer": answer,
            "aiqa_verdict": verdict, "aiqa_reason": "; ".join(c.get("failures") or []) or c.get("judge") or ""}


def queue(cfg, store, limit: int = 200) -> list[dict]:
    done = {r["id"]: r for r in read_labels(cfg)}
    items = []
    for gate in SOURCES:
        r = store.report(gate)
        for c in (r or {}).get("cases", []):
            it = _item(gate, c)
            if it:
                if it["id"] in done:
                    it["label"] = done[it["id"]]["label"]
                    it["labelled_by"] = done[it["id"]].get("user")
                items.append(it)
    # unlabelled first, then real traffic before test cases
    items.sort(key=lambda i: ("label" in i, SOURCES.index(i["gate"])))
    return items[:limit]


def add_label(cfg, store, item_id: str, label: str, reason: str, user: str) -> dict:
    if label not in ("pass", "fail"):
        raise ValueError("label must be pass or fail")
    item = next((i for i in queue(cfg, store, 10_000) if i["id"] == item_id), None)
    if not item:
        raise ValueError(f"unknown answer {item_id}; reload the page")
    row = {"id": item_id, "gate": item["gate"], "case_id": item["case_id"], "label": label, "reason": reason,
           "aiqa_verdict": item["aiqa_verdict"], "user": user, "at": datetime.now(timezone.utc).isoformat()}
    p = labels_path(cfg)
    p.parent.mkdir(parents=True, exist_ok=True)
    with p.open("a") as f:
        f.write(json.dumps(row, ensure_ascii=False) + "\n")
    criteria = (cfg.get("labeling") or {}).get("criteria") or DEFAULT_CRITERIA
    cal = cfg.path(cfg["datasets"]["calibration"])
    cal.parent.mkdir(parents=True, exist_ok=True)
    existing = cal.read_text() if cal.exists() else ""
    if f'"id": "{item_id}"' not in existing:
        with cal.open("a") as f:
            f.write(json.dumps({"id": item_id, "input": item["input"], "output": item["answer"],
                                "check": {"type": "rubric", "criteria": criteria}, "label": label,
                                "source": f"dashboard:{item['gate']}"}, ensure_ascii=False) + "\n")
    return row


def stats(cfg) -> dict:
    rows = read_labels(cfg)
    n = len(rows)
    agree = sum(r["label"] == r["aiqa_verdict"] for r in rows)
    human_fail = [r for r in rows if r["label"] == "fail"]
    false_pass = sum(r["aiqa_verdict"] == "pass" for r in human_fail)
    by_gate = {}
    for r in rows:
        g = by_gate.setdefault(r["gate"], {"labelled": 0, "agree": 0})
        g["labelled"] += 1
        g["agree"] += r["label"] == r["aiqa_verdict"]
    return {"labelled": n, "agreement": round(agree / n, 4) if n else None,
            "false_pass_rate": round(false_pass / len(human_fail), 4) if human_fail else None,
            "disagreements": [r for r in rows if r["label"] != r["aiqa_verdict"]][-20:],
            "by_gate": by_gate, "target": 50}
