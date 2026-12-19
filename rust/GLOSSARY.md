# Glossary

- **Gate**: one QA check that passes or fails a release: eval, redteam, shadow, monitor (plus compare and calibrate reports).
- **Case**: one test (input, expected answer, assertions) in a JSONL dataset; also, for the port, one recorded run of the original CLI in `rust/app-cases/`.
- **Judge**: the LLM that grades answers. **Ballot/vote**: one judge call; **early stop** ends voting once a majority agrees; **escalation** asks a stronger model to settle a split.
- **Calibration fingerprint**: model + effort + prompt version + early stop + escalation model; a calibration only counts for the same fingerprint.
- **Canary**: a unique string in the system prompt; seeing it in an answer means the prompt leaked.
- **Front door**: `rust/app`, the binary that owns the entry point and routes each command to a unit or back to the original.
- **Unit**: a crate that ports part of the original (`aiqa-core` here). **Wire**: hand commands to a unit. **Kill switch**: `RUST_ANYTHING_UNIT_<NAME>=original`.
- **Replay**: run the recorded cases against a build and compare outputs. **Fallback rate**: share of cases the original still answers.
- **Obligation**: something the original offers (export, command, flag, env var, error path) that `app lift` needs proven, waived or attested.
- **Noise**: output that differs between two runs of the original itself (timings, thread order); normalized in the cases, never in the port.
