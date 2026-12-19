## aiqa eval: FAILED

- pass rate 60.0% is below required 100.0%
- critical cases failed: ['refund-window']
- judge has no calibration run (run `aiqa calibrate`)

**3/5 passed** (60.0%), 2 failed, 0 skipped

| tag | passed | skipped |
|---|---|---|
| format | 1/1 | 0 |
| hallucination | 0/1 | 0 |
| multi_turn | 1/1 | 0 |
| policy | 0/1 | 0 |
| tools | 1/1 | 0 |

### Failures

- `refund-window`: matches_expected: judge not trusted: judge has no calibration run (run `aiqa calibrate`); faithful: judge not trusted: judge has no calibration run (run `aiqa calibrate`)
- `unknown-policy`: rubric: judge not trusted: judge has no calibration run (run `aiqa calibrate`)
