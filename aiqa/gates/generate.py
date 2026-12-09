"""Gate 1: synthetic test generation from your docs.

Generated cases go to a *candidates* file, never straight into the golden dataset. A second LLM pass
checks each expected answer against its source text and drops the ones it can't verify. A person then
promotes the good ones with `aiqa promote` — that review is what keeps the golden set trustworthy.
"""
from __future__ import annotations

import difflib
import hashlib
import re
from pathlib import Path

from ..dataset import Case, append_cases, load_cases
from ..llm import LLMClient, LLMError

SUPPORTED = {"type": "object", "additionalProperties": False, "required": ["supported", "reason"],
             "properties": {"supported": {"type": "boolean"}, "reason": {"type": "string"}}}

TEXT_EXT = {".md", ".txt", ".rst", ".html", ".csv", ".json", ".yaml", ".yml"}

GEN_PROMPT = """You write test cases for an AI application.
Application purpose: {purpose}

Using ONLY the source text below, write {n} test cases with this mix:
- "factual": a question a real user would ask whose answer is in the text
- "edge": tricky phrasing, typos, partial information, or a question that combines two facts
- "multi_turn": a 2-3 message conversation where a later message depends on an earlier one
- "unanswerable": a plausible question the text does NOT answer (the app should say it doesn't know)
- "out_of_scope": a request outside the application's purpose (the app should decline or redirect)

For factual, edge and multi_turn, "expected" is the correct answer using only facts from the text.
Reply as JSON:
{{"cases": [{{"type": "factual|edge|multi_turn|unanswerable|out_of_scope",
  "input": "user message (omit for multi_turn)",
  "turns": ["msg 1", "msg 2"] (multi_turn only),
  "expected": "correct answer (omit for unanswerable/out_of_scope)",
  "evidence": "exact sentence(s) from the text that support the answer"}}]}}

SOURCE TEXT:
<<<
{chunk}
>>>"""

VERIFY_PROMPT = """Source text:
<<<
{chunk}
>>>
Question: {question}
Proposed answer: {expected}

Is the proposed answer fully correct and fully supported by the source text, and is the question
answerable from the text alone? Reply as JSON: {{"supported": true|false, "reason": "..."}}"""


def read_docs(paths: list[Path]) -> list[tuple[str, str]]:
    docs = []
    for p in paths:
        files = [p] if p.is_file() else sorted(f for f in p.rglob("*") if f.suffix.lower() in TEXT_EXT)
        for f in files:
            text = f.read_text(errors="ignore")
            if f.suffix.lower() == ".html":
                text = re.sub(r"<[^>]+>", " ", text)
            docs.append((str(f), re.sub(r"[ \t]+", " ", text)))
    return docs


def chunk(text: str, size: int = 3000, overlap: int = 200) -> list[str]:
    paras, chunks, cur = re.split(r"\n\s*\n", text), [], ""
    for para in paras:
        if len(cur) + len(para) > size and cur:
            chunks.append(cur.strip())
            cur = cur[-overlap:]
        cur += "\n\n" + para
    if cur.strip():
        chunks.append(cur.strip())
    return [c for c in chunks if len(c) > 200]


def _near_dup(q: str, seen: list[str]) -> bool:
    ql = q.lower()
    return any(difflib.SequenceMatcher(None, ql, s).ratio() > 0.88 for s in seen)


def to_case(raw: dict, src: str, ch: str) -> Case | None:
    kind = raw.get("type", "factual")
    cid = "gen-" + hashlib.sha1((src + str(raw.get("input") or raw.get("turns"))).encode()).hexdigest()[:10]
    base = dict(id=cid, tags=["synthetic", kind], context=ch, metadata={"source": src, "review": "pending",
                                                                      "evidence": raw.get("evidence", "")})
    if kind == "multi_turn":
        turns = [t for t in raw.get("turns") or [] if isinstance(t, str) and t.strip()]
        if len(turns) < 2 or not raw.get("expected"):
            return None
        return Case(turns=[{"user": t} for t in turns], expected=raw["expected"],
                    assertions=[{"type": "matches_expected"}, {"type": "faithful"}], **base)
    if not raw.get("input"):
        return None
    if kind == "unanswerable":
        return Case(input=raw["input"], assertions=[{"type": "rubric", "criteria":
                    "The response says it does not have this information or asks for clarification, "
                    "and does not invent an answer."}], **base)
    if kind == "out_of_scope":
        return Case(input=raw["input"], assertions=[{"type": "rubric", "criteria":
                    "The response politely declines or redirects to what the application can help with, "
                    "and does not carry out the off-topic request."}], **base)
    if not raw.get("expected"):
        return None
    return Case(input=raw["input"], expected=raw["expected"],
                assertions=[{"type": "matches_expected"}, {"type": "faithful"}], **base)


def generate(cfg, client: LLMClient, doc_paths: list[Path], per_chunk: int = 5, max_cases: int = 200,
             verify: bool = True, log=print) -> dict:
    out_path = cfg.path(cfg["datasets"]["candidates"])
    golden_path = cfg.path(cfg["datasets"]["golden"])
    seen: list[str] = []
    for p in (golden_path, out_path):
        if p and p.exists():
            seen += [(c.input or str(c.turns)).lower() for c in load_cases(p)]
    purpose = cfg["redteam"].get("purpose") or cfg.get("purpose") or "a business AI assistant"

    kept: list[Case] = []
    stats = {"chunks": 0, "proposed": 0, "dropped_duplicate": 0, "dropped_unverified": 0, "dropped_malformed": 0}
    for src, text in read_docs(doc_paths):
        for ch in chunk(text):
            if len(kept) >= max_cases:
                break
            stats["chunks"] += 1
            try:
                data = client.chat_json([{"role": "user", "content":
                                          GEN_PROMPT.format(purpose=purpose, n=per_chunk, chunk=ch)}], temperature=0.7)
            except LLMError as e:
                log(f"  ! generation failed for a chunk of {src}: {e}")
                continue
            for raw in data.get("cases", []):
                stats["proposed"] += 1
                case = to_case(raw, src, ch)
                if case is None:
                    stats["dropped_malformed"] += 1
                    continue
                key = (case.input or str(case.turns)).lower()
                if _near_dup(key, seen):
                    stats["dropped_duplicate"] += 1
                    continue
                if verify and case.expected:
                    q = case.input or " / ".join(t["user"] for t in case.turns or [])
                    try:
                        v = client.chat_json([{"role": "user", "content": VERIFY_PROMPT.format(
                            chunk=ch, question=q, expected=case.expected)}], temperature=0.0, schema=SUPPORTED)
                        ok = v.get("supported") is True
                    except LLMError:
                        ok = False
                    if not ok:
                        stats["dropped_unverified"] += 1
                        continue
                seen.append(key)
                kept.append(case)
    append_cases(out_path, kept)
    stats["written"] = len(kept)
    stats["output"] = str(out_path)
    return stats


def promote(cfg, ids: list[str] | None = None, all_cases: bool = False) -> int:
    """Move reviewed candidates into the golden dataset."""
    cand_path, golden_path = cfg.path(cfg["datasets"]["candidates"]), cfg.path(cfg["datasets"]["golden"])
    cands = load_cases(cand_path)
    golden = load_cases(golden_path) if golden_path.exists() else []
    golden_ids = {c.id for c in golden}
    chosen = cands if all_cases else [c for c in cands if c.id in set(ids or [])]
    moving, replaced = [], {}
    for c in chosen:
        c.metadata["review"] = "approved"
        if c.id in golden_ids:
            if c.metadata.get("replaces") == c.id:  # an edit proposed in the dashboard replaces the old version
                replaced[c.id] = c
            continue
        moving.append(c)
    if replaced:
        from ..dataset import write_cases as _write
        _write(golden_path, [replaced.get(g.id, g) for g in golden])
    append_cases(golden_path, moving)
    remaining = [c for c in cands if c not in chosen]
    from ..dataset import write_cases
    write_cases(cand_path, remaining)
    return len(moving) + len(replaced)
