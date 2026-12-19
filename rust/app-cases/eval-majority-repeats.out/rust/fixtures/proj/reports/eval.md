## aiqa eval: FAILED

- pass rate 60.0% is below required 100.0%
- critical cases failed: ['refund-window']

**3/5 passed** (60.0%), 2 failed, 0 skipped

| tag | passed | skipped |
|---|---|---|
| format | 1/1 | 0 |
| hallucination | 0/1 | 0 |
| multi_turn | 1/1 | 0 |
| policy | 0/1 | 0 |
| tools | 1/1 | 0 |

### Failures

- `refund-window`: faithful: judges disagreed ({'pass': 1, 'fail': 3}): The response was checked against the criterion point by point. It meets the criterion fully and adds nothing that conflicts with it.
- `unknown-policy`: rubric: judges disagreed ({'pass': 1, 'fail': 3}): The response was checked against the criterion point by point. It meets the criterion fully and adds nothing that conflicts with it.

### Needs human review (2)

`refund-window`, `unknown-policy`
