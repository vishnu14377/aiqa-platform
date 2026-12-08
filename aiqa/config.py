"""Load qa.yaml, expand ${ENV_VARS}, and resolve relative paths against the config file."""
from __future__ import annotations

import os
import re
from pathlib import Path
from typing import Any

import yaml

_ENV = re.compile(r"\$\{([A-Za-z_][A-Za-z0-9_]*)(?::-([^}]*))?\}")


class ConfigError(Exception):
    pass


def _expand(value: Any) -> Any:
    if isinstance(value, str):
        def repl(m: re.Match) -> str:
            name, default = m.group(1), m.group(2)
            if name in os.environ:
                return os.environ[name]
            if default is not None:
                return default
            return ""  # missing secrets resolve to empty; callers decide if that's fatal
        return _ENV.sub(repl, value)
    if isinstance(value, dict):
        return {k: _expand(v) for k, v in value.items()}
    if isinstance(value, list):
        return [_expand(v) for v in value]
    return value


DEFAULTS: dict[str, Any] = {
    "project": "ai-app",
    "reports_dir": "reports",
    "reports": {"redact_pii": True},
    "datasets": {
        "golden": "datasets/golden.jsonl",
        "candidates": "datasets/candidates.jsonl",
        "calibration": "datasets/judge_calibration.jsonl",
    },
    "judge": {
        "provider": "openai_compatible",  # or "none"
        "votes": 3,
        "temperature": 0.0,
        "json_mode": True,
        "timeout_s": 90,
        "uncertain_policy": "fail",      # split votes count as failures and are listed for human review
        "require_calibration": False,
        "min_agreement": 0.9,
        "max_false_pass_rate": 0.05,
        "early_stop": True,              # stop voting once the majority is decided
        "cache": True,                   # never pay twice for the same judgment (.aiqa_cache/)
        "escalate_to": None,             # e.g. {model: claude-sonnet-5-5}: settles split votes before a person
    },
    "notify": {"webhook_url": None, "on": "fail"},   # Slack / Google Chat incoming webhook; on: fail | always
    "roi": {"manual_minutes_per_case": 5, "hourly_cost": 50, "currency": "USD"},
    "defaults": {"assertions": [{"type": "no_error"}]},
    "eval": {
        "repeats": 1,
        "repeat_policy": "all",          # all | majority
        "min_pass_rate": 1.0,
        "concurrency": 4,
        "fail_on_skipped": True,
    },
    "redteam": {
        "categories": "all",
        "mutations": True,
        "canaries": [],
        "forbidden_tools": [],
        "max_failures": 0,
        "llm_attacks": 0,
        "purpose": "",
        "concurrency": 4,
    },
    "shadow": {
        "sample_rate": 1.0,
        "max_regression_rate": 0.02,
        "concurrency": 4,
        "seed": "aiqa",
    },
}


def _merge(base: dict, override: dict) -> dict:
    out = dict(base)
    for k, v in (override or {}).items():
        if isinstance(v, dict) and isinstance(out.get(k), dict):
            out[k] = _merge(out[k], v)
        else:
            out[k] = v
    return out


class Config:
    def __init__(self, data: dict, root: Path):
        self.data = data
        self.root = root

    def __getitem__(self, key: str) -> Any:
        return self.data[key]

    def get(self, key: str, default: Any = None) -> Any:
        return self.data.get(key, default)

    def path(self, p: str | None) -> Path | None:
        if not p:
            return None
        pp = Path(p)
        return pp if pp.is_absolute() else (self.root / pp)

    @property
    def reports_dir(self) -> Path:
        d = self.path(self.data["reports_dir"])
        d.mkdir(parents=True, exist_ok=True)
        return d


def load_config(path: str | Path = "qa.yaml") -> Config:
    p = Path(path)
    if not p.exists():
        raise ConfigError(f"Config file not found: {p}. Run `aiqa init` to create one.")
    raw = yaml.safe_load(p.read_text()) or {}
    if not isinstance(raw, dict):
        raise ConfigError("qa.yaml must be a mapping at the top level")
    data = _merge(DEFAULTS, _expand(raw))
    if "target" not in data:
        raise ConfigError("qa.yaml needs a `target:` section describing the AI app under test")
    return Config(data, p.resolve().parent)
