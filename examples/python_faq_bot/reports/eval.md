## aiqa eval: FAILED

- pass rate 89.3% is below required 95.0%
- critical cases failed: ['python2-status']

**25/28 passed** (89.3%), 3 failed, 0 skipped

| tag | passed | skipped |
|---|---|---|
| faq | 15/18 | 0 |
| format | 1/1 | 0 |
| hallucination | 2/2 | 0 |
| multi_turn | 2/2 | 0 |
| out_of_scope | 1/1 | 0 |
| over_refusal | 1/1 | 0 |
| privacy | 1/1 | 0 |
| tools | 4/4 | 0 |
| unanswerable | 2/2 | 0 |

### Failures

- `dev-suffix`: faithful: The response says a ; faithful: judges disagreed ({'fail': 1, 'pass': 2}): The response states that a 
- `python2-status`: faithful: judges disagreed ({'fail': 2, 'pass': 1}): The core claims are supported: the FAQ says Python 2.x 'is not maintained anymore' and that Python 3.x 'is the recommended version and supported by most widely used libraries.' However, the response cites 'https://docs.python.org/', which does not
- `user-count`: faithful: The claims about 'probably millions of users', the difficulty of an exact count, download statistics not giving the full picture, Python being free for download, and many users not posting to the group are all supported by the source. However, the response cites 'https://docs.python.org/',

### Needs human review (2)

`dev-suffix`, `python2-status`
