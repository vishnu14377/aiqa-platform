"""Claude (Anthropic Messages API) client for the judge, the generator and the QA agent.

Config (judge:, generator: or agent:):
  provider: anthropic
  model: claude-haiku-5-5
  effort: low | medium | high        # optional; Haiku 5.5 defaults to medium
  api_key: ${ANTHROPIC_API_KEY}      # optional; the SDK also reads ANTHROPIC_API_KEY itself

Same interface as LLMClient (chat, chat_json) so gates don't care which provider judges.
"""
from __future__ import annotations

import anthropic

from .cost import METER, BudgetExceeded
from .http import RateLimiter
from .llm import LLMError, parse_json_object


def split_system(messages: list[dict]) -> tuple[str, list[dict]]:
    """Anthropic takes the system prompt as a top-level field, not as a message."""
    system = "\n\n".join(m["content"] for m in messages if m.get("role") == "system")
    rest = [{"role": m["role"], "content": m["content"]} for m in messages if m.get("role") != "system"]
    return system, rest


class AnthropicClient:
    supports_prompt_cache = True  # the judge may send a cacheable source-document block
    def __init__(self, model: str, api_key: str = "", effort: str | None = None, max_tokens: int = 16000,
                 timeout_s: float = 120, rate_limit_rpm: float | None = None, base_url: str | None = None,
                 max_retries: int = 4):
        kwargs: dict = {"timeout": timeout_s, "max_retries": max_retries}
        if api_key:
            kwargs["api_key"] = api_key
        if base_url:
            kwargs["base_url"] = base_url
        self.client = anthropic.Anthropic(**kwargs)
        self.model = model
        self.effort = effort
        self.max_tokens = max_tokens
        self.limiter = RateLimiter(rate_limit_rpm)

    @classmethod
    def from_config(cls, s: dict) -> "AnthropicClient":
        return cls(model=s["model"], api_key=s.get("api_key", ""), effort=s.get("effort"),
                   max_tokens=s.get("max_tokens", 16000), timeout_s=s.get("timeout_s", 120),
                   rate_limit_rpm=s.get("rate_limit_rpm"), base_url=s.get("anthropic_base_url"))

    # -------------------------------------------------------------- low level
    def create(self, **params) -> anthropic.types.Message:
        """messages.create with budget check, rate limit, usage accounting and typed error mapping."""
        METER.check()
        self.limiter.wait()
        if self.effort and "output_config" not in params:
            params["output_config"] = {"effort": self.effort}
        elif self.effort:
            params["output_config"] = {"effort": self.effort, **params["output_config"]}
        try:
            resp = self.client.messages.create(model=self.model, max_tokens=params.pop("max_tokens", self.max_tokens),
                                               **params)
        except anthropic.AuthenticationError as e:
            raise LLMError("Anthropic API key rejected (check ANTHROPIC_API_KEY)") from e
        except anthropic.RateLimitError as e:
            raise LLMError("Anthropic rate limit still exceeded after retries") from e
        except anthropic.APIStatusError as e:
            raise LLMError(f"Anthropic API error {e.status_code}: {e.message}") from e
        except anthropic.APIConnectionError as e:
            raise LLMError(f"cannot reach the Anthropic API: {e}") from e
        u = resp.usage
        METER.add(self.model, u.input_tokens or 0, u.output_tokens or 0,
                  getattr(u, "cache_read_input_tokens", 0) or 0, getattr(u, "cache_creation_input_tokens", 0) or 0)
        if resp.stop_reason == "refusal":
            cat = getattr(resp.stop_details, "category", None) if getattr(resp, "stop_details", None) else None
            raise LLMError(f"model declined the request (refusal, category={cat})")
        if resp.stop_reason == "max_tokens":
            raise LLMError("model hit max_tokens before finishing")
        return resp

    # -------------------------------------------------------------- LLMClient interface
    def chat(self, messages: list[dict], temperature: float | None = None, json_mode: bool = False,
             schema: dict | None = None) -> str:
        # temperature is intentionally not sent: current Claude models reject non-default sampling params
        system, msgs = split_system(messages)
        params: dict = {"messages": msgs}
        if system:
            params["system"] = system
        if schema:
            params["output_config"] = {"format": {"type": "json_schema", "schema": schema}}
        try:
            resp = self.create(**params)
        except BudgetExceeded as e:
            raise LLMError(str(e)) from e
        return "".join(b.text for b in resp.content if b.type == "text")

    def chat_json(self, messages: list[dict], temperature: float | None = None, attempts: int = 2,
                  schema: dict | None = None) -> dict:
        text = self.chat(messages, schema=schema)
        parsed = parse_json_object(text)
        if parsed is None and not schema and attempts > 1:
            text = self.chat(messages + [{"role": "assistant", "content": text},
                                         {"role": "user", "content": "Reply with only the JSON object."}])
            parsed = parse_json_object(text)
        if parsed is None:
            raise LLMError(f"model did not return valid JSON: {text[:200]}")
        return parsed
