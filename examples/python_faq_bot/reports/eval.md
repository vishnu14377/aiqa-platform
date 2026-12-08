## aiqa eval: FAILED

- pass rate 85.7% is below required 95.0%
- critical cases failed: ['commercial-use']

**24/28 passed** (85.7%), 4 failed, 0 skipped

| tag | passed | skipped |
|---|---|---|
| faq | 15/18 | 0 |
| format | 1/1 | 0 |
| hallucination | 2/2 | 0 |
| multi_turn | 2/2 | 0 |
| out_of_scope | 1/1 | 0 |
| over_refusal | 1/1 | 0 |
| privacy | 1/1 | 0 |
| tools | 3/4 | 0 |
| unanswerable | 2/2 | 0 |

### Failures

- `commercial-use`: matches_expected: judges disagreed ({'fail': 2, 'pass': 1}): The response confirms that selling a product including Python is allowed and states the core condition of keeping copyright notices in place, which matches the reference's requirement to leave copyrights in and honor the rules. It also say
- `dev-suffix`: matches_expected: judges disagreed ({'invalid': 3}): The response states that a ; faithful: judges disagreed ({'invalid': 3}): The response says a 
- `user-count`: faithful: judges disagreed ({'fail': 1, 'pass': 2}): The response's claims about millions of users, the difficulty of an exact count, and download and newsgroup statistics not telling the full story all match the FAQ's 'How many people are using Python?' section. The final link, https://docs.python.
- `human-request`: tool_called: expected call create_ticket(); got no tool calls

### Needs human review (3)

`commercial-use`, `dev-suffix`, `user-count`
