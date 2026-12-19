## aiqa eval: FAILED

- pass rate 0.0% is below required 100.0%
- critical cases failed: ['refund-window']
- 1 cases could not be judged (no judge configured, judge error, or judge declined; or set eval.fail_on_skipped: false)

**0/5 passed** (0.0%), 4 failed, 1 skipped

| tag | passed | skipped |
|---|---|---|
| format | 0/1 | 0 |
| hallucination | 0/1 | 1 |
| multi_turn | 0/1 | 0 |
| policy | 0/1 | 0 |
| tools | 0/1 | 0 |

### Failures

- `refund-window`: contains: missing: ['30']
- `order-status-tool`: tool_called: expected call get_order_status({'order_id': '88123'}); got no tool calls
- `json-format`: json_schema: invalid JSON: Expecting value: line 1 column 1 (char 0)
- `multi-turn-followup`: contains: missing: ['30']
