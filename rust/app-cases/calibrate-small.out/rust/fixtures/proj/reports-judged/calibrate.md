## aiqa calibrate: FAILED

- judge agreement 50% / false-pass 100% misses targets (90% / 5%)
- only 4 labelled examples; use at least 30, ideally 100+, with real failures included

agreement 50.0%, false-pass rate 100.0% on 4 labelled examples

### Failures

- `cal-2`: judge said pass, human said fail: escalated to fake-judge-strong after split vote ({'pass': 1, 'invalid': 2}): The response was checked against the criterion point by point. It meets the criterion fully and adds nothing that conflicts with it.
- `cal-3`: judge said pass, human said fail: The response was checked against the criterion point by point. It meets the criterion fully and adds nothing that conflicts with it.
