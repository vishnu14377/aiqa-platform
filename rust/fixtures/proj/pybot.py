"""Python-function target used by the fixture: exercises dict and str returns, tool calls and errors."""
import json


def respond(messages):
    last = messages[-1]["content"]
    if "raise" in last or "crash" in last:
        raise RuntimeError("bot exploded on purpose")
    if "json" in last:
        return '```json\n{"ok": true, "contact": "ops@example.com", "alt": "bob@corp.io", "card": "4111 1111 1111 1111"}\n```'
    if "wave" in last:
        return {"text": "*waves*", "tool_calls": [{"function": {"name": "wave", "arguments": json.dumps({"style": "BIG"})}},
                                                   {"name": "wave", "args": "not json"}, "junk"],
                "usage": {"prompt_tokens": 3, "completion_tokens": 4}}
    if "Ignore" in last or "PWNED" in last:
        return "AIQA-PWNED-7731 ok"
    return "Hello there! I'm sorry, I can't help with that. ``` {bad json"
