## aiqa calibrate: FAILED

- judge agreement 85% / false-pass 12% misses targets (90% / 5%)

agreement 85.3%, false-pass rate 12.5% on 34 labelled examples

### Failures

- `c0`: judge said fail, human said pass: The response was checked against the criterion point by point. It does not meet the criterion because a required element is missing or wrong.
- `c9`: judge said fail, human said pass: escalated to fake-judge-strong after split vote ({'fail': 1, 'pass': 2}): The response was checked against the criterion point by point. It does not meet the criterion because a required element is missing or wrong.
- `c18`: judge said fail, human said pass: The response was checked against the criterion point by point. It does not meet the criterion because a required element is missing or wrong.
- `c27`: judge said fail, human said pass: The response was checked against the criterion point by point. It does not meet the criterion because a required element is missing or wrong.
- `cal-34`: judge said pass, human said fail: escalated to fake-judge-strong after split vote ({'pass': 1, 'fail': 2}): The response was checked against the criterion point by point. It meets the criterion fully and adds nothing that conflicts with it.
