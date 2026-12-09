"""Append-only audit log of human decisions: approvals, rejections, labels, release sign-offs.

reports/audit_log.jsonl, one JSON object per line: {at, user, role, action, detail}. The dashboard writes it
for every change a person makes, and `aiqa signoff` records who released what. Evidence packs include it.
"""
from __future__ import annotations

import json
import threading
from datetime import datetime, timezone

_LOCK = threading.Lock()


def path(cfg):
    return cfg.reports_dir / "audit_log.jsonl"


def record(cfg, user: str | None, action: str, detail: dict | None = None, role: str | None = None) -> dict:
    row = {"at": datetime.now(timezone.utc).isoformat(), "user": user or "unknown", "role": role,
           "action": action, "detail": detail or {}}
    with _LOCK, path(cfg).open("a") as f:
        f.write(json.dumps(row, ensure_ascii=False) + "\n")
    return row


def read(cfg, limit: int | None = None) -> list[dict]:
    p = path(cfg)
    if not p.exists():
        return []
    rows = []
    for line in p.read_text().splitlines():
        try:
            rows.append(json.loads(line))
        except json.JSONDecodeError:
            continue
    return rows[-limit:] if limit else rows


def latest_signoff(cfg) -> dict | None:
    rows = [r for r in read(cfg) if r.get("action") == "signoff"]
    return rows[-1] if rows else None
