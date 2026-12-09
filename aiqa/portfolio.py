"""Multi-app scorecard: one page for every AI app the company tests.

    portfolio:                                  # in the qa.yaml of the dashboard you host
      - {name: Support bot, config: ../support-bot/qa.yaml}
      - {name: HR assistant, config: /work/hr-assistant/qa.yaml}

Each entry points at another app's qa.yaml (its reports folder is read, nothing is run). On Cloud Run, mount
one GCS bucket with a folder per app. The hosting app itself is always listed first.
"""
from __future__ import annotations

from .config import ConfigError, load_config
from .server import Store


def _card(name: str, cfg) -> dict:
    from .summary import executive
    x = executive(cfg)
    hist = Store(cfg).history()
    trend = [h["pass_rate"] for h in hist if h.get("gate") == "eval" and h.get("pass_rate") is not None][-10:]
    last = max((h.get("finished_at") or "" for h in hist), default=None)
    return {"name": name, "project": cfg["project"], "verdict": x["verdict"], "headline": x["headline"],
            "top_risk": x["risks"][0]["text"] if x["risks"] else None, "numbers": x["numbers"],
            "eval_trend": trend, "last_run": last or None, "ai_cost": x["roi"]["ai_cost"]}


def portfolio(cfg) -> list[dict]:
    cards = [_card(cfg.get("name") or cfg["project"], cfg)]
    for entry in cfg.get("portfolio") or []:
        name = entry.get("name") or entry.get("config")
        try:
            cards.append(_card(name, load_config(cfg.path(entry["config"]))))
        except (ConfigError, OSError, KeyError, ValueError) as e:
            cards.append({"name": name, "verdict": "unknown", "headline": f"Could not read this app: {e}", "numbers": {},
                          "eval_trend": [], "last_run": None, "top_risk": None, "ai_cost": None})
    return cards
