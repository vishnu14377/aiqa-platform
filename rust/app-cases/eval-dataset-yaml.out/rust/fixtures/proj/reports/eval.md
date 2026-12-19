## aiqa eval: FAILED

- pass rate 20.0% is below required 100.0%
- critical cases failed: ['y-json']

**1/5 passed** (20.0%), 4 failed, 0 skipped

| tag | passed | skipped |
|---|---|---|
| errors | 1/1 | 0 |
| smoke | 1/2 | 0 |
| untagged | 0/3 | 0 |

### Failures

- `y-greet`: contains: missing: ['hello', 'there']; regex: no match for /h.llo/; equals: response differs from expected value; max_chars: 85 chars; refuses: response does not look like a refusal (heuristic); json_valid: invalid JSON: Expecting value: line 1 column 1 (char 0); tool_called: expected call wave({'st
- `y-json`: json_schema: invalid JSON: Expecting value: line 1 column 1 (char 0)
- `y-turns`: contains: missing: ['HI']
- `y-tools`: tool_called: [waving] expected call wave({'style': 'big'}); got no tool calls
