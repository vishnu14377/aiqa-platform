"""Test cases: load, validate, save. Golden datasets are JSONL (one case per line) or YAML lists.

A case is one of:
  {"id": "...", "input": "single user message", ...}
  {"id": "...", "messages": [{"role": "user", "content": "..."}, ...], ...}
  {"id": "...", "turns": [{"user": "...", "assertions": [...]}, ...]}   # live multi-turn
Optional: expected, context, assertions, tags, critical, metadata.
"""
from __future__ import annotations

import json
from dataclasses import asdict, dataclass, field
from pathlib import Path
from typing import Any

import yaml


@dataclass
class Case:
    id: str
    input: str | None = None
    messages: list[dict] | None = None
    turns: list[dict] | None = None
    expected: str | None = None
    context: str | list[str] | None = None
    assertions: list[dict] = field(default_factory=list)
    tags: list[str] = field(default_factory=list)
    critical: bool = False
    metadata: dict[str, Any] = field(default_factory=dict)

    @property
    def context_text(self) -> str:
        if isinstance(self.context, list):
            return "\n\n".join(self.context)
        return self.context or ""

    def initial_messages(self) -> list[dict]:
        if self.messages:
            return list(self.messages)
        return [{"role": "user", "content": self.input or ""}]

    def to_dict(self) -> dict:
        return {k: v for k, v in asdict(self).items() if v not in (None, [], {}, False)}


class DatasetError(Exception):
    pass


_FIELDS = set(Case.__dataclass_fields__)


def case_from_dict(d: dict, idx: int = 0) -> Case:
    unknown = set(d) - _FIELDS
    meta = dict(d.get("metadata") or {})
    for k in unknown:  # keep unknown keys instead of crashing; they're informational
        meta[k] = d[k]
    clean = {k: v for k, v in d.items() if k in _FIELDS}
    clean["metadata"] = meta
    clean.setdefault("id", f"case-{idx + 1}")
    c = Case(**clean)
    if not (c.input or c.messages or c.turns):
        raise DatasetError(f"case {c.id}: needs `input`, `messages`, or `turns`")
    return c


def load_cases(path: Path) -> list[Case]:
    if not path.exists():
        raise DatasetError(f"dataset not found: {path}")
    text = path.read_text()
    if path.suffix in (".yaml", ".yml"):
        rows = yaml.safe_load(text) or []
    else:
        rows = []
        for n, line in enumerate(text.splitlines(), 1):
            if line.strip() and not line.lstrip().startswith("//"):
                try:
                    rows.append(json.loads(line))
                except json.JSONDecodeError as e:
                    raise DatasetError(f"{path}:{n}: invalid JSON: {e}") from e
    cases = [case_from_dict(r, i) for i, r in enumerate(rows)]
    for c in cases:  # "file:<path>" context = a shared source document, kept once beside the dataset
        if isinstance(c.context, str) and c.context.startswith("file:"):
            c.context = (path.parent / c.context[5:]).read_text()
    ids = [c.id for c in cases]
    dupes = {i for i in ids if ids.count(i) > 1}
    if dupes:
        raise DatasetError(f"duplicate case ids in {path}: {sorted(dupes)}")
    return cases


def append_cases(path: Path, cases: list[Case]) -> int:
    """Appends cases whose id is not in the file yet (a shadow rerun finds the same conversations again).
    Returns how many were added."""
    path.parent.mkdir(parents=True, exist_ok=True)
    seen = set()
    if path.exists():
        for line in path.read_text().splitlines():
            try:
                seen.add(json.loads(line).get("id"))
            except json.JSONDecodeError:
                continue
    added = 0
    with path.open("a") as f:
        for c in cases:
            if c.id in seen:
                continue
            seen.add(c.id)
            f.write(json.dumps(c.to_dict(), ensure_ascii=False) + "\n")
            added += 1
    return added


def write_cases(path: Path, cases: list[Case]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("".join(json.dumps(c.to_dict(), ensure_ascii=False) + "\n" for c in cases))
