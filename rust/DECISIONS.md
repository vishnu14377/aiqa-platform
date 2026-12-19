# Port decisions (ADRs)

The Rust port of aiqa, made with the [rust-anything](https://github.com/erkamyaman/rust-anything)
skill (whole-app path). The Python package in `aiqa/` is unchanged and stays the reference; the
port lives on its own branch so both can be benchmarked side by side.

Status of each ADR: **accepted** (applied), **proposed** (applied, waiting for the owner's yes) or
**open** (needs the owner's decision).

## ADR-001 Scope: the whole app in one binary (proposed)
All 21 commands, the dashboard (`serve`, `export-site`) and the live mirror proxy (`shadow-proxy`)
are ported into one `aiqa` binary: `rust/app` (the front door rust-anything generated) and
`rust/aiqa-core` (the port). Same command names, flags, config files, report files and exit codes.

## ADR-002 One unit, proven by replay (accepted)
aiqa's modules call each other in a tight loop (gates, judge, runner, reports, summary), so the
port is one crate, `aiqa-core`, wired to every command with `app wire --skip-gate`. Its proof is
`app replay` over the 465 recorded cases rather than per-function `gate` runs. Per-function bridging
is only needed for `app lift` (ADR-013).

## ADR-003 Byte-for-byte behaviour (proposed)
stdout, stderr, exit codes and every report file match the original, including Python's number
formatting (`repr` of floats, `:.0%`, banker's rounding), `json.dumps` spacing and key order,
`str()` of dicts and lists, and error texts. Helpers for this are in `aiqa-core/src/py.rs`.

## ADR-004 Python-function targets run in a helper process (proposed)
`target.type: python` imports the function in a long-lived `python3` helper (`AIQA_PYTHON`
overrides the interpreter) and talks JSON lines to it. Exceptions become the same
`TypeName: message` errors the original records.

## ADR-005 HTTP stack: ureq, tiny_http, std threads (proposed)
No async runtime. `ThreadPoolExecutor.map` is `runner::pmap` (same ordering, first error wins).
Outgoing HTTP honours `https_proxy`/`http_proxy`/`no_proxy` and `SSL_CERT_FILE`, as Python's
urllib and httpx do (found while preparing the live benchmark: without it the port could not
reach the Anthropic API from behind a proxy).

## ADR-006 Claude through the Messages API directly (proposed)
`llm.rs` calls `POST /v1/messages` with the Anthropic SDK's retry policy (4 retries, 0.5 s
doubling to 8 s, `retry-after`, `x-should-retry`) and maps errors to the same texts aiqa shows
(SDK 2.23: `Error code: <status> - <body>`). Prompt caching, effort and structured outputs are
passed as the SDK passes them.

## ADR-007 argparse, exactly (accepted)
`cli.rs` is Python 3.13's `argparse` algorithm (A/O patterns, abbreviations, `--opt=value`,
`-cVALUE`, error order and texts). Help and usage texts are generated from the original by
`rust/tools/gen_cli_spec.py` into `cli_spec.rs` (80 columns, as recorded). Regenerate it when a
flag changes.

## ADR-008 GCP auth follows `aiqa[gcp]` (proposed)
The Docker image installs `aiqa[gcp]` (google-auth), so the port follows google-auth's path:
application default credentials (service-account key file, metadata server), IAM impersonation,
then the `gcloud auth print-identity-token` fallback for ID tokens, with google-auth's error
texts. The recording venv has google-auth installed to match.

## ADR-009 Deterministic fixtures (accepted)
Timing is not behaviour. The recording normalizes measured latencies (`latency`, `ms`
normalizers), `judge.yaml` runs one worker per gate so judge-cache order and stats key order are
stable, the fake model's token counts ignore latencies and the case folder, `compare-either`
uses a slower variant (`/slow/8000/...` on the fake model), and `pybot.py` ships a hash-checked
`.pyc` so neither implementation rewrites it.

## ADR-010 Python tracebacks (open)
When the original crashes with an exception it does not catch (10 recorded cases, all
`-c .` / `-c ""`: `IsADirectoryError`), Python prints a full traceback with its own file paths and
line numbers. The port prints `Traceback (most recent call last):` and the same last line, with
the same exit code (1). The middle lines cannot be produced by a binary without copying Python's
file layout. Options: accept this difference (record these cases with stderr compared by status),
or turn the crash into a clean `error: ...` message in both implementations.

## ADR-011 Original bugs ported as they are (accepted)
- YAML 1.1 `on:` keys (read as `true`) crash `config_sha256` in the original; the fixtures quote `"on"`.
- `no_prompt_leak` picks the first matching n-gram in source order (the original iterates a set).
- YAML timestamps stay strings, as `yaml.safe_load` + `json.dumps(default=str)` shows them.
- Python's `sum([])` is the int `0`, never `-0.0`; Rust sums start from `0.0` to match.

## ADR-012 Deployment unchanged (proposed)
The Dockerfile, Cloud Build config and GitHub workflow template still run Python. Switching the
image to the Rust binary is a separate step, only with the owner's approval.

## ADR-013 Lift is not done yet (open)
`rust-anything app lift` (deleting the Python fallback) refuses until `obligations --check` is
empty: 421 obligations (276 exported functions, 19 commands, 47 flags, 14 environment variables,
59 error paths) need a per-function case, a waiver or an attestation from the owner. The binary
already answers 100% of recorded cases itself (fallback rate 0%), and
`RUST_ANYTHING_UNIT_AIQA_CORE=original` still sends any command back to Python.
