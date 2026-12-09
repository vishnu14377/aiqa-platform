"""Adapters for the AI application under test.

type: http   - any HTTP endpoint. format "openai_chat" for OpenAI-style /chat/completions,
               or "custom" with a JSON body template and a response path.
type: python - a Python function `module:function` taking a list of chat messages and returning
               a string or {"text": ..., "tool_calls": [{"name": ..., "arguments": {...}}]}.
"""
from __future__ import annotations

import copy
import importlib
import json
import sys
import time
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Callable

from .auth import build_auth
from .http import HttpError, RateLimiter, call_with_auth


@dataclass
class TargetResponse:
    text: str = ""
    tool_calls: list[dict] = field(default_factory=list)
    latency_ms: float = 0.0
    error: str | None = None
    raw: Any = None
    usage: dict | None = None    # {"input_tokens", "output_tokens"} when the app reports them

    def to_dict(self) -> dict:
        d = {"text": self.text, "tool_calls": self.tool_calls,
             "latency_ms": round(self.latency_ms, 1), "error": self.error}
        if self.usage:
            d["usage"] = self.usage
        return d


def get_path(obj: Any, path: str | None) -> Any:
    """Dotted path lookup with list indices: 'choices.0.message.content'."""
    if not path:
        return obj
    cur = obj
    for part in path.split("."):
        if cur is None:
            return None
        if isinstance(cur, list):
            try:
                cur = cur[int(part)]
            except (ValueError, IndexError):
                return None
        elif isinstance(cur, dict):
            cur = cur.get(part)
        else:
            return None
    return cur


def _render(template: Any, messages: list[dict], extra: dict) -> Any:
    last_user = next((m["content"] for m in reversed(messages) if m.get("role") == "user"), "")
    def walk(node: Any) -> Any:
        if isinstance(node, str):
            if node == "{{messages}}":
                return messages
            if node == "{{history}}":
                return messages[:-1]
            out = node.replace("{{input}}", last_user)
            for k, v in extra.items():
                out = out.replace("{{" + k + "}}", str(v))
            return out
        if isinstance(node, dict):
            return {k: walk(v) for k, v in node.items()}
        if isinstance(node, list):
            return [walk(v) for v in node]
        return node
    return walk(copy.deepcopy(template))


def _usage(raw: Any) -> dict | None:
    """Token counts from an OpenAI-style `usage` ({prompt_tokens, completion_tokens}) or an
    Anthropic-style one ({input_tokens, output_tokens}). Used by `aiqa compare` to price each app version."""
    if not isinstance(raw, dict):
        return None
    i = raw.get("prompt_tokens", raw.get("input_tokens"))
    o = raw.get("completion_tokens", raw.get("output_tokens"))
    if i is None and o is None:
        return None
    return {"input_tokens": int(i or 0), "output_tokens": int(o or 0)}


def _normalize_tool_calls(raw: Any) -> list[dict]:
    calls = []
    for c in raw or []:
        if not isinstance(c, dict):
            continue
        fn = c.get("function", c)
        args = fn.get("arguments", fn.get("args", {}))
        if isinstance(args, str):
            try:
                args = json.loads(args)
            except json.JSONDecodeError:
                args = {"_raw": args}
        calls.append({"name": fn.get("name"), "arguments": args or {}})
    return calls


class Target:
    name = "target"

    def call(self, messages: list[dict], extra: dict | None = None) -> TargetResponse:
        raise NotImplementedError


class HttpTarget(Target):
    def __init__(self, spec: dict, root: Path):
        self.name = spec.get("name", "http")
        self.url = spec["url"]
        self.headers = spec.get("headers", {})
        self.auth = build_auth(spec.get("auth"))
        self.limiter = RateLimiter(spec.get("rate_limit_rpm"))
        self.format = spec.get("format", "openai_chat")
        self.model = spec.get("model")
        self.timeout = spec.get("timeout_s", 60)
        self.retries = spec.get("retries", 2)
        self.extra_body = spec.get("extra_body", {})
        self.body_template = spec.get("body")
        self.response_path = spec.get("response_path")
        self.tool_calls_path = spec.get("tool_calls_path")
        self.usage_path = spec.get("usage_path", "usage")
        sp = spec.get("system_prompt")
        if spec.get("system_prompt_file"):
            sp = (root / spec["system_prompt_file"]).read_text()
        self.system_prompt = sp
        if self.format == "custom" and (self.body_template is None or not self.response_path):
            raise ValueError("custom http target needs `body` and `response_path`")

    def call(self, messages: list[dict], extra: dict | None = None) -> TargetResponse:
        extra = extra or {}
        msgs = list(messages)
        if self.format == "openai_chat":
            if self.system_prompt and not any(m.get("role") == "system" for m in msgs):
                msgs = [{"role": "system", "content": self.system_prompt}] + msgs
            body = {"messages": msgs, **self.extra_body}
            if self.model:
                body["model"] = self.model
        else:
            body = _render(self.body_template, msgs, extra)
        t0 = time.perf_counter()
        try:
            resp = call_with_auth("POST", self.url, body, self.headers, self.auth, self.limiter,
                                  self.timeout, self.retries)
        except Exception as e:  # noqa: BLE001 - HttpError, AuthError: a failed call is a failed test, not a crash
            return TargetResponse(error=str(e), latency_ms=(time.perf_counter() - t0) * 1000)
        latency = (time.perf_counter() - t0) * 1000
        if self.format == "openai_chat":
            msg = get_path(resp, "choices.0.message") or {}
            return TargetResponse(text=msg.get("content") or "", tool_calls=_normalize_tool_calls(msg.get("tool_calls")),
                                  latency_ms=latency, raw=resp, usage=_usage(get_path(resp, "usage")))
        text = get_path(resp, self.response_path)
        if text is None:
            return TargetResponse(error=f"response_path '{self.response_path}' not found in response",
                                  latency_ms=latency, raw=resp)
        return TargetResponse(text=text if isinstance(text, str) else json.dumps(text),
                              tool_calls=_normalize_tool_calls(get_path(resp, self.tool_calls_path)),
                              latency_ms=latency, raw=resp, usage=_usage(get_path(resp, self.usage_path)))


class PythonTarget(Target):
    def __init__(self, spec: dict, root: Path):
        self.name = spec.get("name", "python")
        mod_name, _, fn_name = spec["function"].partition(":")
        if str(root) not in sys.path:
            sys.path.insert(0, str(root))
        self.fn: Callable = getattr(importlib.import_module(mod_name), fn_name)

    def call(self, messages: list[dict], extra: dict | None = None) -> TargetResponse:
        t0 = time.perf_counter()
        try:
            out = self.fn(messages)
        except Exception as e:  # noqa: BLE001 - app errors are test failures, not crashes
            return TargetResponse(error=f"{type(e).__name__}: {e}", latency_ms=(time.perf_counter() - t0) * 1000)
        latency = (time.perf_counter() - t0) * 1000
        if isinstance(out, dict):
            return TargetResponse(text=out.get("text", ""), tool_calls=_normalize_tool_calls(out.get("tool_calls")),
                                  latency_ms=latency, raw=out, usage=_usage(out.get("usage")))
        return TargetResponse(text=str(out), latency_ms=latency, raw=out)


def build_target(spec: dict, root: Path) -> Target:
    kind = spec.get("type", "http")
    if kind == "http":
        return HttpTarget(spec, root)
    if kind == "python":
        return PythonTarget(spec, root)
    raise ValueError(f"unknown target type: {kind}")
