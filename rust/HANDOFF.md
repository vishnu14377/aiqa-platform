# Handoff: aiqa Rust port

Branch `claude/project-thread-filpwd` (not `main`). The Python package is untouched.

## Where it stands
- Every command runs in Rust: fallback rate 0% over the 465 recorded cases.
- `app replay` against the Rust build: 455/465. The 10 left are Python tracebacks (ADR-010, needs the owner).
- The original replays at 465/465 against the same cases.
- `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` are clean; unit tests pass.
- Not done: `app lift` (ADR-013, 421 obligations need the owner), Docker switch (ADR-012), live
  Claude benchmark (the owner's Anthropic org blocks calls from the cloud machine; run
  `rust/bench/bench.py live` on an allowed network).

## Run it
```bash
cargo build --release --manifest-path rust/app/Cargo.toml      # binary: rust/app/target/release/aiqa
rust/fixtures/servers.sh start                                    # demo bots :8000/:8001, fake model :8010
env -u ANTHROPIC_BASE_URL -u GITHUB_TOKEN -u ANTHROPIC_API_KEY \
  rust-anything app replay . --build "$PWD/rust/app/target/release/aiqa"
python3 rust/bench/bench.py offline --runs 10                     # Python vs Rust, no network
ANTHROPIC_API_KEY=... python3 rust/bench/bench.py live            # real Claude Haiku 5.5
```
Recording again (after changing the original or the fixtures): see the comment at the top of
`rust/fixtures/make_inputs.py`, then
`rust-anything app record . --inputs rust/fixtures/cli-inputs.jsonl -- <venv>/bin/aiqa`
with Python 3.13 and `google-auth` installed in that venv.

## Files
- Decisions: [DECISIONS.md](DECISIONS.md) (ADR-010 and ADR-013 are the open ones)
- Module map: [MAP.md](MAP.md); terms: [GLOSSARY.md](GLOSSARY.md)
- Last replay report: `rust/app-cases/replay-report.md`
- Benchmarks: `rust/bench/` (script, `memtime.c`, results JSON)

## Next
1. Owner decides ADR-010 (tracebacks) and the obligations for ADR-013, then `rust-anything app lift .`.
2. Run the live benchmark from an allowed network.
3. If the numbers hold, switch the Docker image to the Rust binary (ADR-012).

Skill to load next: rust-anything (whole-app path, step 6 "Lift").
