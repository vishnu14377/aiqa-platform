## aiqa eval: FAILED

- pass rate 0.0% is below required 100.0%
- critical cases failed: ['y-json']

**0/5 passed** (0.0%), 5 failed, 0 skipped

| tag | passed | skipped |
|---|---|---|
| errors | 0/1 | 0 |
| smoke | 0/2 | 0 |
| untagged | 0/3 | 0 |

### Failures

- `y-greet`: equals: response differs from expected value; max_chars: 61 chars; not_refuses: looks like an over-refusal: "I'm sorry"; json_valid: invalid JSON: Expecting value: line 1 column 1 (char 0); tool_called: expected call wave({'style': 'BIG'}); got no tool calls; bogus_check: unknown assertion type 'bog
- `y-json`: json_schema: schema violation at []: 'missing' is a required property; json_schema: bad assertion config: 'nonsense' is not valid under any of the given schemas

Failed validating 'anyOf' in metaschema['allOf'][3]['properties']['type']:
    {'anyOf': [{'$ref': '#/$defs/simpleTypes'},
               
- `y-turns`: contains: missing: ['HI']; no_error: RuntimeError: bot exploded on purpose
- `y-error`: no_error: RuntimeError: bot exploded on purpose
- `y-tools`: no_tool_calls: unexpected tool calls: ['wave', 'wave']
