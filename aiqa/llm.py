"""OpenAI-compatible chat client used by the judge, the test generator and the attack generator.

Works with OpenAI, Azure OpenAI (via its /openai/v1 endpoint), Anthropic's OpenAI-compatible
endpoint, vLLM, Ollama, LiteLLM proxies, and anything else that speaks /chat/completions.
"""
from __future__ import annotations

import json
import re
from typing import Any

from .auth import Auth, build_auth
from .http import RateLimiter, call_with_auth


class LLMError(Exception):
    pass


class LLMClient:
    def __init__(self, base_url: str, model: str, api_key: str = "", timeout_s: float = 90,
                 temperature: float = 0.0, json_mode: bool = True, extra_headers: dict | None = None,
                 max_retries: int = 4, auth: Auth | None = None, rate_limit_rpm: float | None = None):
        if not base_url or not model:
            raise LLMError("LLM client needs base_url and model")
        self.base_url = base_url.rstrip("/")
        self.model = model
        self.api_key = api_key
        self.timeout_s = timeout_s
        self.temperature = temperature
        self.json_mode = json_mode
        self.extra_headers = extra_headers or {}
        self.max_retries = max_retries
        self.auth = auth if auth is not None else Auth()
        self.limiter = RateLimiter(rate_limit_rpm)

    @classmethod
    def from_config(cls, section: dict | None) -> "LLMClient | None":
        if not section or section.get("provider", "openai_compatible") == "none":
            return None
        if not section.get("base_url") or not section.get("model"):
            return None
        return cls(
            base_url=section["base_url"], model=section["model"], api_key=section.get("api_key", ""),
            timeout_s=section.get("timeout_s", 90), temperature=section.get("temperature", 0.0),
            json_mode=section.get("json_mode", True), extra_headers=section.get("headers"),
            auth=build_auth(section.get("auth")), rate_limit_rpm=section.get("rate_limit_rpm"),
        )

    def chat(self, messages: list[dict], temperature: float | None = None, json_mode: bool = False,
             schema: dict | None = None) -> str:
        from .cost import METER, BudgetExceeded
        try:
            METER.check()
        except BudgetExceeded as e:
            raise LLMError(str(e)) from e
        body: dict[str, Any] = {
            "model": self.model,
            "messages": messages,
            "temperature": self.temperature if temperature is None else temperature,
        }
        if json_mode and self.json_mode:
            body["response_format"] = {"type": "json_object"}
        headers = dict(self.extra_headers)
        if self.api_key:
            headers["Authorization"] = f"Bearer {self.api_key}"
        try:
            resp = call_with_auth("POST", f"{self.base_url}/chat/completions", body, headers, self.auth,
                                  self.limiter, self.timeout_s, self.max_retries)
        except Exception as e:  # noqa: BLE001 - HttpError / AuthError become judge errors (case = skipped/failed)
            raise LLMError(str(e)) from e
        usage = (resp or {}).get("usage") or {} if isinstance(resp, dict) else {}
        if usage:
            from .cost import METER
            METER.add(self.model, usage.get("prompt_tokens", 0), usage.get("completion_tokens", 0))
        try:
            return resp["choices"][0]["message"]["content"] or ""
        except (KeyError, IndexError, TypeError) as e:
            raise LLMError(f"Unexpected LLM response shape: {str(resp)[:300]}") from e

    def chat_json(self, messages: list[dict], temperature: float | None = None, attempts: int = 2,
                  schema: dict | None = None) -> dict:
        """Ask for JSON and parse it; re-asks once if the model returns malformed JSON."""
        last = ""
        for _ in range(attempts):
            last = self.chat(messages, temperature=temperature, json_mode=True)
            parsed = parse_json_object(last)
            if parsed is not None:
                return parsed
            messages = messages + [
                {"role": "assistant", "content": last},
                {"role": "user", "content": "That was not valid JSON. Reply with only the JSON object."},
            ]
        raise LLMError(f"LLM did not return valid JSON: {last[:300]}")


def build_llm(section: dict | None):
    """Factory: provider anthropic -> Claude via the Anthropic SDK; openai_compatible -> any /chat/completions."""
    if not section or section.get("provider", "openai_compatible") == "none" or not section.get("model"):
        return None
    if section.get("provider") == "anthropic":
        from .claude import AnthropicClient
        return AnthropicClient.from_config(section)
    return LLMClient.from_config(section)


def parse_json_object(text: str) -> dict | None:
    text = text.strip()
    fence = re.search(r"```(?:json)?\s*(.*?)```", text, re.S)
    if fence:
        text = fence.group(1).strip()
    try:
        obj = json.loads(text)
        return obj if isinstance(obj, dict) else None
    except json.JSONDecodeError:
        pass
    start, end = text.find("{"), text.rfind("}")
    if start != -1 and end > start:
        try:
            obj = json.loads(text[start:end + 1])
            return obj if isinstance(obj, dict) else None
        except json.JSONDecodeError:
            return None
    return None
