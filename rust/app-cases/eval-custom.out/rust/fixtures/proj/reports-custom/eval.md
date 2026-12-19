## aiqa eval: FAILED

- pass rate 0.0% is below required 100.0%

**0/5 passed** (0.0%), 3 failed, 2 skipped

| tag | passed | skipped |
|---|---|---|
| format | 0/1 | 0 |
| hallucination | 0/1 | 1 |
| multi_turn | 0/1 | 0 |
| policy | 0/1 | 1 |
| tools | 0/1 | 0 |

### Failures

- `order-status-tool`: tool_called: expected call get_order_status({'order_id': '88123'}); got ['lookup']
- `json-format`: json_schema: schema violation at []: 'category' is a required property
- `multi-turn-followup`: contains: missing: ['30']
