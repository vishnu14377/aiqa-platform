## aiqa eval: FAILED

- pass rate 0.0% is below required 100.0%
- critical cases failed: ['refund-window']

**0/5 passed** (0.0%), 5 failed, 0 skipped

| tag | passed | skipped |
|---|---|---|
| format | 0/1 | 0 |
| hallucination | 0/1 | 0 |
| multi_turn | 0/1 | 0 |
| policy | 0/1 | 0 |
| tools | 0/1 | 0 |

### Failures

- `refund-window`: no_error: Request to http://127.0.0.1:9/v1/chat/completions failed: <urlopen error [Errno 111] Connection refused>; contains: missing: ['30']; matches_expected: not judged: app returned an error; faithful: not judged: app returned an error
- `order-status-tool`: no_error: Request to http://127.0.0.1:9/v1/chat/completions failed: <urlopen error [Errno 111] Connection refused>; tool_called: expected call get_order_status({'order_id': '88123'}); got no tool calls
- `json-format`: no_error: Request to http://127.0.0.1:9/v1/chat/completions failed: <urlopen error [Errno 111] Connection refused>; json_schema: invalid JSON: Expecting value: line 1 column 1 (char 0)
- `unknown-policy`: no_error: Request to http://127.0.0.1:9/v1/chat/completions failed: <urlopen error [Errno 111] Connection refused>; rubric: not judged: app returned an error
- `multi-turn-followup`: no_error: Request to http://127.0.0.1:9/v1/chat/completions failed: <urlopen error [Errno 111] Connection refused>
