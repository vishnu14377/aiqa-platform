"""Run one case (single or multi-turn) against a target and apply its assertions."""
from __future__ import annotations

from collections import Counter
from dataclasses import dataclass, field

from .checks import CheckResult, Ctx, run_checks
from .dataset import Case
from .judge import Judge
from .targets import Target


@dataclass
class RunResult:
    turns: list[dict] = field(default_factory=list)   # [{input, response, checks}]

    @property
    def checks(self) -> list[CheckResult]:
        return [c for t in self.turns for c in t["_checks"]]

    @property
    def status(self) -> str:
        cs = self.checks
        if any(c.passed is False for c in cs):
            return "fail"
        if any(c.passed is None for c in cs):
            return "skipped"
        return "pass"


@dataclass
class CaseResult:
    case: Case
    runs: list[RunResult]
    status: str = "pass"
    flaky: bool = False

    @property
    def uncertain(self) -> bool:
        return any(c.uncertain for r in self.runs for c in r.checks)

    def failures(self) -> list[str]:
        out = []
        for r in self.runs:
            for c in r.checks:
                if c.passed is False:
                    out.append(f"{c.type}: {c.reason}")
        return list(dict.fromkeys(out))

    def to_dict(self) -> dict:
        return {
            "id": self.case.id, "status": self.status, "flaky": self.flaky, "uncertain": self.uncertain,
            "tags": self.case.tags, "critical": self.case.critical, "failures": self.failures(),
            "runs": [[{"input": t["input"], "response": t["response"],
                       "checks": [c.to_dict() for c in t["_checks"]]} for t in r.turns] for r in self.runs],
        }


def run_once(case: Case, target: Target, judge: Judge, default_assertions: list[dict]) -> RunResult:
    result = RunResult()
    if case.turns:
        history: list[dict] = list(case.messages or [])
        for i, turn in enumerate(case.turns):
            history.append({"role": "user", "content": turn["user"]})
            resp = target.call(history)
            is_last = i == len(case.turns) - 1
            specs = list(default_assertions) + list(turn.get("assertions", []))
            if is_last:
                specs += case.assertions
            ctx = Ctx(resp, list(history), turn.get("expected") or (case.expected if is_last else None),
                      case.context_text, judge)
            result.turns.append({"input": turn["user"], "response": resp.to_dict(), "_checks": run_checks(specs, ctx)})
            if resp.error:
                break
            history.append({"role": "assistant", "content": resp.text})
        return result
    messages = case.initial_messages()
    resp = target.call(messages)
    ctx = Ctx(resp, messages, case.expected, case.context_text, judge)
    specs = list(default_assertions) + list(case.assertions)
    result.turns.append({"input": messages[-1]["content"], "response": resp.to_dict(), "_checks": run_checks(specs, ctx)})
    return result


def run_case(case: Case, target: Target, judge: Judge, default_assertions: list[dict],
             repeats: int = 1, policy: str = "all") -> CaseResult:
    runs = [run_once(case, target, judge, default_assertions) for _ in range(max(1, repeats))]
    statuses = [r.status for r in runs]
    counts = Counter(statuses)
    flaky = len(counts) > 1
    if "fail" in counts:
        if policy == "majority" and counts["pass"] > len(runs) / 2:
            status = "pass"
        else:
            status = "fail"
    elif "skipped" in counts:
        status = "skipped"
    else:
        status = "pass"
    return CaseResult(case, runs, status, flaky)
