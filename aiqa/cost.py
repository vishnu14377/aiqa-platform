"""Token and dollar accounting for every model call aiqa makes, with a hard per-run cap.

All LLM clients report usage here. When the configured `budget.max_usd` is reached, the next call
raises BudgetExceeded, which the gates report as a judge error (case = skipped, gate fails), so an
over-budget run can never silently pass.
"""
from __future__ import annotations

import threading

# USD per million tokens. Overridable in qa.yaml under budget.prices. Verify against the provider's
# current price list; these are defaults, not a source of truth.
DEFAULT_PRICES = {
    "claude-haiku-5-5": (0.10, 0.50),
    "claude-sonnet-5-5": (2.00, 10.00),
    "claude-opus-5-5": (4.00, 20.00),
}


class BudgetExceeded(Exception):
    pass


class CostMeter:
    def __init__(self, max_usd: float | None = None, prices: dict | None = None):
        self.max_usd = max_usd
        self.prices = {**DEFAULT_PRICES, **{k: tuple(v) for k, v in (prices or {}).items()}}
        self._lock = threading.Lock()
        self.by_model: dict[str, dict] = {}

    @property
    def total_usd(self) -> float:
        return sum(m["usd"] for m in self.by_model.values())

    def check(self) -> None:
        if self.max_usd is not None and self.total_usd >= self.max_usd:
            raise BudgetExceeded(f"run budget of ${self.max_usd:.2f} reached (spent ${self.total_usd:.4f})")

    def add(self, model: str, input_tokens: int, output_tokens: int, cache_read: int = 0, cache_write: int = 0) -> None:
        pin, pout = self.prices.get(model, (0.0, 0.0))
        usd = ((input_tokens + cache_write * 1.25 + cache_read * 0.1) * pin + output_tokens * pout) / 1e6
        with self._lock:
            m = self.by_model.setdefault(model, {"calls": 0, "input_tokens": 0, "output_tokens": 0, "usd": 0.0,
                                                 "cache_read_tokens": 0, "cache_write_tokens": 0,
                                                 "priced": model in self.prices})
            m["calls"] += 1
            m["input_tokens"] += input_tokens + cache_read + cache_write
            m["cache_read_tokens"] += cache_read
            m["cache_write_tokens"] += cache_write
            m["output_tokens"] += output_tokens
            m["usd"] += usd

    def summary(self) -> dict:
        return {"total_usd": round(self.total_usd, 4), "max_usd": self.max_usd,
                "by_model": {k: {**v, "usd": round(v["usd"], 4)} for k, v in self.by_model.items()}}


METER = CostMeter()


def configure(cfg) -> CostMeter:
    b = cfg.get("budget") or {}
    METER.max_usd = b.get("max_usd")
    METER.prices.update({k: tuple(v) for k, v in (b.get("prices") or {}).items()})
    return METER
