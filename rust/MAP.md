# Port map

| Unit | Crate | Covers | State |
|---|---|---|---|
| aiqa-core | `rust/aiqa-core` | every module of `aiqa/` and every command | wired to all 21 commands and the bare `aiqa`; replay 455/465 (ADR-010 for the rest) |

Front door: `rust/app` (binary `aiqa`). Kill switch: `RUST_ANYTHING_UNIT_AIQA_CORE=original`.

## Python module to Rust file

| Python | Rust |
|---|---|
| `aiqa/cli.py` | `cli.rs` (argparse), `cli_spec.rs` (generated help), `port.rs` (commands, `main`) |
| `aiqa/config.py` | `config.rs`, `yaml.rs` (PyYAML `safe_load`/`safe_dump`) |
| `aiqa/dataset.py` | `dataset.rs` |
| `aiqa/targets.py` | `targets.rs` (HTTP and Python-helper targets) |
| `aiqa/http.py` | `http.rs` (urllib behaviour, proxies, trust roots) |
| `aiqa/auth.py` | `auth.rs` |
| `aiqa/llm.py`, `aiqa/claude.py` | `llm.rs` |
| `aiqa/cost.py` | `cost.rs` |
| `aiqa/judge.py` | `judge.rs` |
| `aiqa/checks.py` | `checks.rs`, `pyre.rs` (Python `re` on fancy-regex), `jsonschema.rs` |
| `aiqa/runner.py` | `runner.rs` |
| `aiqa/report.py` | `report.rs` |
| `aiqa/gates/*.py` | `gates/{evaluate,generate,redteam,shadow,monitor}.rs`, `difflib.rs` |
| `aiqa/compare.py` | `compare.rs` |
| `aiqa/calibrate.py`, `aiqa/labeling.py` | `calibrate.rs`, `labeling.rs` |
| `aiqa/server.py`, `aiqa/web/` | `server.rs`, `assets/index.html` |
| `aiqa/summary.py`, `aiqa/portfolio.py` | `summary.rs`, `portfolio.rs` |
| `aiqa/evidence.py`, `aiqa/frameworks.py`, `aiqa/owasp.py` | `evidence.rs`, `frameworks.rs`, `owasp.rs` |
| `aiqa/access.py`, `aiqa/audit.py`, `aiqa/tickets.py` | `access.rs`, `audit.rs`, `tickets.rs` |
| `aiqa/agent.py` | `agent.rs` |
| `aiqa/quickstart.py` | `quickstart.rs` |
| `aiqa/attacks.yaml`, `aiqa/templates/` | `assets/` (compiled in) |
| Python `repr`/`json`/`round` semantics | `py.rs` |
