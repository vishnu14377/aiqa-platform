"""aiqa: one tool for automated QA of AI applications.

Four gates, one config file, one CLI:
  1. generate  - synthetic test cases from your docs (reviewed by a human before they count)
  2. eval      - golden dataset run on every change (deterministic checks + calibrated LLM judge)
  3. redteam   - prompt injection, prompt leaks, unauthorized tools, PII, jailbreaks
  4. shadow    - replay or mirror production traffic to a candidate and flag regressions
"""

__version__ = "0.1.0"
