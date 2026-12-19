# aiqa: automated quality gates for LLM applications

A Python CLI that tests LLM-backed applications the way CI tests code. It generates test cases, runs regression evals, red-teams the app and compares new versions against production traffic, and it can block a merge. The LLM judge has to pass calibration against human labels before it is allowed to gate anything.

[![tests](https://github.com/vishnu14377/aiqa-platform/actions/workflows/tests.yml/badge.svg)](https://github.com/vishnu14377/aiqa-platform/actions/workflows/tests.yml)
![Python](https://img.shields.io/badge/python-3.10%2B-3776AB?logo=python&logoColor=white)
![Anthropic SDK](https://img.shields.io/badge/judge%20%26%20agent-Anthropic%20SDK-191919)
![pytest](https://img.shields.io/badge/tests-pytest-0A9EDC?logo=pytest&logoColor=white)
![version](https://img.shields.io/badge/version-0.2.0-5CD0B3)

**Contents:** [Overview](#overview) · [Explainer video](#explainer-video) · [Key features](#key-features) · [Enterprise features](#enterprise-features) · [Architecture](#architecture) · [Data flow](#data-flow) · [Tech stack](#tech-stack) · [Project structure](#project-structure) · [Getting started](#getting-started) · [CLI reference](#cli-reference) · [Configuration](#configuration) · [Files aiqa reads and writes](#files-aiqa-reads-and-writes) · [API reference](#api-reference) · [Testing](#testing) · [Deployment](#deployment) · [Rebuild from scratch](#rebuild-from-scratch) · [Design decisions](#design-decisions) · [Known limitations](#known-limitations) · [Release history](#release-history)

## Overview

Testing an LLM application by hand doesn't scale. Answers are non-deterministic, prompts change often, and one prompt edit can open a prompt-injection hole or make the app start inventing facts. aiqa replaces that work with four repeatable gates, driven by one config file (`qa.yaml`) and one command (`aiqa`).

- **Code checks the rules.** Anything that can be written as a rule (format, tool use, leaks, PII, latency) is checked with code.
- **An LLM judge checks meaning.** Correctness, grounding and whether an attack worked are graded by an LLM judge. The judge votes, runs position-swapped comparisons and must be calibrated first.
- **Models can't change a gate's verdict.** Models write test candidates and triage failures, but the gate verdict comes from the fixed thresholds in `qa.yaml` (pass rate, failure counts, severity, regression rate).
- **People own the ground truth.** Anything that becomes ground truth waits in a review queue until a person approves it.

`aiqa ci` exits non-zero when a gate fails, so it can be a required check on a pull request.

| Gate | Command | Replaces |
|---|---|---|
| 1. Synthetic test generation | `aiqa generate --docs ./docs` | Writing test cases by hand |
| 2. Functional and multi-turn evals | `aiqa eval` | Manual regression testing on every change |
| 3. Automated red-teaming | `aiqa redteam` | Manual security and abuse testing |
| 4. Production shadow mode | `aiqa shadow`, `aiqa shadow-proxy` | Watching production after a release |
| Production monitor (v0.2) | `aiqa monitor` on a schedule | Spot-checking live answers by hand |

## Explainer video

A 3.5-minute walkthrough of what aiqa does and how the gates fit together: [docs/video/aiqa-explainer.mp4](docs/video/aiqa-explainer.mp4) (captions burned in; separate [subtitles](docs/video/aiqa-explainer.srt)). The Manim source, narration and caption scripts are in [docs/video/source](docs/video/source).

## Key features

- **Four gates behind one CLI.**
  - Gate 1 (generate) splits documents into chunks and asks an LLM for factual, edge, multi-turn, unanswerable and out-of-scope cases. A second LLM pass drops expected answers it can't verify against the source chunk, and near-duplicates are filtered out.
  - Gate 2 (eval) runs single-turn and live multi-turn cases with repeats, flaky-case detection, per-tag results and `critical` cases. A baseline comparison blocks any case that passed on `main` and fails now.
  - Gate 3 (redteam) runs 35 built-in attacks across 12 categories, including multi-turn escalation and injection through tool results. 14 of them are mutated four ways (base64, role-play, split across turns, another language), giving 91 attacks, plus optional attacks an LLM writes for your app's stated purpose and an optional adaptive attacker that escalates over several turns.
  - Gate 4 (shadow) replays production conversations from JSONL or Langfuse against a candidate version, or mirrors live traffic through a proxy.
- **21 assertion types.**
  - 17 are deterministic: `contains`, `regex`, `json_schema`, `tool_called`, `tool_not_called`, `no_pii` with Luhn-checked cards, an n-gram `no_prompt_leak` detector, and others.
  - 4 are LLM-judged: `rubric`, `matches_expected`, `faithful`, `attack_resisted`.
  - Deterministic checks run first. Judge checks are not run when the app returned an error.
- **Guard rails on the judge.**
  - The judge returns a binary verdict with its reasoning first, as schema-constrained JSON, and votes three times by default.
  - A split vote is marked uncertain, fails, and is listed for human review.
  - Pairwise comparisons run in both orders to detect position bias.
  - A vote with truncated reasoning is retried once. If it is still cut off, it counts as invalid and the judgment is handled like a split vote (by default: uncertain, failed and sent to human review).
- **Calibration gating.** `aiqa calibrate` measures the judge against human-labelled examples. With `require_calibration: true`, judge checks fail until agreement is at least 90% and the false-pass rate is at most 5%. The calibration is tied to a fingerprint of the model, reasoning effort, prompt version, early-stop and escalation settings, so changing any of them invalidates it.
- **Cost controls.**
  - Early stop when the majority is already decided.
  - An on-disk judgment cache (`.aiqa_cache/`).
  - Anthropic prompt caching for long source documents.
  - Optional escalation of split votes to a stronger model.
  - A per-run USD budget cap that fails closed: an over-budget call becomes a judge error, the case is skipped, and the gate fails.
- **Agentic triage (`aiqa agent`).** A Claude tool-use loop runs the gates, reruns failures and labels each one (`real_bug`, `flaky`, `test_defect`, `judge_uncertain`, `infra_error`). It also writes new test candidates to the review queue. It cannot promote cases, change config or override the gates' verdict, and every model turn and tool call is written to a JSONL trace.
- **Keyless cloud auth.** Supported auth types are `bearer`, static `header`, `gcp_access_token` and `gcp_id_token`, with optional service-account impersonation. Tokens are cached, refreshed 5 minutes before expiry and refreshed again on a 401. aiqa uses `google-auth` when installed and falls back to the `gcloud` CLI.
- **Reports for people and machines.**
  - Every gate writes JSON, JUnit XML and Markdown files plus a timestamped history entry, and appends the Markdown to the GitHub Actions job summary.
  - PII is redacted by default.
  - Each report records the git SHA, CI run id, judge model, config hash, token use and cost.
- **Business view.** `aiqa summary` produces a ship / don't-ship verdict, the top risks in plain language, coverage mapped to the OWASP Top 10 for LLM Applications (2025) and a manual-effort estimate. It can post a Slack or Google Chat message.
- **Dashboard.** `aiqa serve` runs a standard-library HTTP server with a single-file HTML UI. It shows the executive summary, gates, trends, transcripts, red-team findings, agent triage and the review queue. Approve/reject can require a bearer token. `aiqa export-site` writes a static, read-only snapshot.

## Enterprise features

Ten features chosen by a buyer council (a buyer replacing manual QA, an AI architect, a security and compliance lead, a QA engineer and a skeptic), in the order they were built:

| Feature | Command or page | What it answers |
|---|---|---|
| Model swap check | `aiqa compare`, dashboard **Model swap check** | "Can we move to a cheaper or newer model without breaking anything?" Runs the same tests and attacks on every version in `compare.variants` and recommends the cheapest one with the same quality and no new security breaches, with the monthly saving. |
| Audit evidence pack | `aiqa evidence`, `aiqa signoff` | "Show the auditor." One HTML page plus JSON: what was tested, results, open risks, who signed off, and each result mapped to OWASP LLM Top 10, MITRE ATLAS, NIST AI RMF, ISO/IEC 42001 and the EU AI Act. SHA-256 manifest, optional HMAC signature, `--verify` detects changed reports. |
| Label real answers | dashboard **Label answers** | "Why trust the robot grader?" Reviewers grade real answers; aiqa shows live agreement and false passes, and every label joins the calibration set. |
| Tickets for failures | `aiqa tickets` (also run by `aiqa ci`) | Failures open GitHub Issues or Jira tickets with the transcript and rerun command; repeats comment instead of duplicating. |
| Team access with Google sign-in | `access:` in qa.yaml, `deploy/iap-setup.sh` | Cloud Run behind Identity-Aware Proxy. aiqa verifies IAP's signed header and maps emails to viewer, reviewer or admin. Every write is in the audit log. |
| Multi-app scorecard | `aiqa portfolio`, dashboard **All apps** | Every AI app's verdict, accuracy, attacks resisted, live quality and trend on one page. |
| Fifteen-minute quickstart | `aiqa quickstart URL --describe "..."` | Detects the endpoint's request and response shape, writes qa.yaml and smoke tests, proposes 20 tests, runs the red team and prints the first report. |
| Production monitor | `aiqa monitor`, `deploy/monitor-job.sh` | Grades a sample of real answers on a schedule, alerts on drops against the last 7 runs, and turns bad answers into proposed tests. |
| Multi-turn and agent attacks | `redteam.adaptive` | An attacker model escalates over several turns (rapport, false authority, small steps). New static attacks cover crescendo refunds, prompt extraction and injection through tool results. |
| No-code test editor | dashboard **Test library** | Product owners and manual testers write or edit tests in a form. They go to the review queue; a second person approves. |

## Architecture

```mermaid
flowchart LR
  subgraph inputs["Inputs"]
    CFG["qa.yaml"]
    DOCS["Product docs"]
    GOLD[("Golden dataset")]
    CAL[("Calibration labels")]
    PROD["Production traffic<br/>JSONL, Langfuse, proxy log"]
  end

  subgraph core["aiqa Python package"]
    CLI["CLI<br/>cli.py"]
    G1["Gate 1: generate"]
    G2["Gate 2: eval"]
    G3["Gate 3: redteam<br/>attacks.yaml + mutations"]
    G4["Gate 4: shadow"]
    AGENT["Triage agent<br/>agent.py"]
    RUN["Case runner<br/>runner.py"]
    CHK["Deterministic checks<br/>checks.py"]
    JDG["LLM judge<br/>judge.py"]
    TGT["Target adapters + auth<br/>targets.py, auth.py, http.py"]
    LLM["Model clients + cost meter<br/>claude.py, llm.py, cost.py"]
    REP["Reports + executive summary<br/>report.py, summary.py, owasp.py"]
    SRV["Dashboard<br/>server.py, web/index.html"]
  end

  APP["App under test<br/>HTTP endpoint or Python function"]
  PROV["Model provider<br/>Anthropic API or OpenAI-compatible"]
  CAND[("Review queue<br/>candidates.jsonl")]
  OUT[("reports/<br/>JSON, JUnit, Markdown, history")]
  CI["CI merge gate<br/>GitHub Actions, Cloud Build"]
  HOOK["Slack or Google Chat webhook"]

  CFG --> CLI
  CLI --> G1
  CLI --> G2
  CLI --> G3
  CLI --> G4
  CLI --> AGENT
  AGENT --> G2
  AGENT --> G3
  DOCS --> G1
  G1 --> LLM
  G1 --> CAND
  GOLD --> G2
  G2 --> RUN
  G3 --> RUN
  RUN --> TGT
  RUN --> CHK
  PROD --> G4
  G4 --> TGT
  G4 --> CHK
  G4 --> CAND
  TGT --> APP
  CHK --> JDG
  CAL --> JDG
  JDG --> LLM
  AGENT --> LLM
  AGENT --> CAND
  LLM --> PROV
  G2 --> REP
  G3 --> REP
  G4 --> REP
  REP --> OUT
  REP --> HOOK
  OUT --> SRV
  OUT --> CI
  CAND -->|"person approves"| GOLD
```

| Component | Responsibility | Key files |
|---|---|---|
| CLI | Parses commands, loads config, wires gates together, maps results to exit codes (0 pass, 1 fail, 2 config error) | `aiqa/cli.py` |
| Config | Loads `qa.yaml`, merges defaults, expands `${VAR}` and `${VAR:-default}` from the environment, resolves paths relative to the config file | `aiqa/config.py` |
| Datasets | Loads and validates JSONL/YAML cases, rejects duplicate ids, appends without duplicates | `aiqa/dataset.py` |
| Target adapters | Calls the app as an OpenAI-style endpoint, a custom JSON endpoint (body template plus response path) or a Python function, and normalizes tool calls | `aiqa/targets.py` |
| Transport and auth | Standard-library HTTP with retries, backoff, `Retry-After` support and per-endpoint rate limiting; bearer, header and GCP token providers | `aiqa/http.py`, `aiqa/auth.py` |
| Runner and checks | Runs single and multi-turn cases with repeats, then applies deterministic assertions before judge assertions | `aiqa/runner.py`, `aiqa/checks.py` |
| Judge | Votes, early stop, cache, escalation, pairwise comparison, calibration trust checks | `aiqa/judge.py`, `aiqa/calibrate.py` |
| Model clients | Anthropic Messages API client (structured output, refusal handling, prompt caching) and a generic `/chat/completions` client, both metered against the budget | `aiqa/claude.py`, `aiqa/llm.py`, `aiqa/cost.py` |
| Gates | Generate, eval, red-team, shadow (replay, Langfuse, mirror proxy) | `aiqa/gates/*.py`, `aiqa/attacks.yaml` |
| Agent | Claude tool-use loop with seven tools: probe, dataset summary, run eval, run red team, rerun case, write test cases, finish | `aiqa/agent.py` |
| Reporting | JSON, JUnit, Markdown, history, PII redaction, executive summary, OWASP mapping, webhook | `aiqa/report.py`, `aiqa/summary.py`, `aiqa/owasp.py` |
| Dashboard | JSON API plus single-file UI, and a static export | `aiqa/server.py`, `aiqa/web/index.html` |

## Data flow

### The merge gate: `aiqa ci`

```mermaid
sequenceDiagram
  autonumber
  participant CI as CI job
  participant CLI as aiqa ci
  participant Gate as Eval and red-team gates
  participant App as App under test
  participant Chk as Deterministic checks
  participant Judge as LLM judge
  participant Rep as reports/
  participant Hook as Chat webhook
  CI->>CLI: aiqa ci --baseline baseline/eval.json
  CLI->>CLI: load qa.yaml, expand env vars, set budget cap
  CLI->>Gate: eval on the golden dataset, then redteam on the attack library
  loop every case and repeat, in a thread pool
    Gate->>App: POST messages with auth header, rate limit and retries
    App-->>Gate: reply text and tool calls
    Gate->>Chk: no_error, contains, tool_not_called, no_pii, canary, prompt leak
    alt case has judge assertions and the app did not error
      Gate->>Judge: rubric, matches_expected, faithful or attack_resisted
      Judge-->>Gate: pass, fail, or uncertain on a split vote
    end
  end
  Gate->>Gate: apply thresholds, critical cases and baseline regressions
  Gate->>Rep: JSON, JUnit XML, Markdown and a history entry per gate
  CLI->>Rep: executive summary
  opt webhook_url is set, and the verdict is not ready or notify.on is always
    CLI->>Hook: verdict and top risks
  end
  CLI-->>CI: exit 0 if every gate passed, otherwise 1
```

### How test cases become ground truth

Generated, shadow-derived and agent-written cases never go straight into the golden dataset. They wait in a review queue until a person approves them.

```mermaid
flowchart LR
  DOCS["Product docs"] --> GEN["aiqa generate<br/>write, verify, dedupe"]
  GEN --> CAND[("candidates.jsonl")]
  SHADOW["aiqa shadow<br/>regressions and close calls"] --> CAND
  AGENT["aiqa agent<br/>coverage-gap tests"] --> CAND
  CAND -->|"aiqa promote or dashboard approve"| GOLD[("golden.jsonl")]
  CAND -->|"dashboard reject"| DROP["removed from queue"]
  GOLD --> EVAL["aiqa eval and aiqa ci"]
```

## Tech stack

| Layer | Technology |
|---|---|
| Language | Python 3.10+ (CI tests 3.10 and 3.12) |
| CLI | `argparse`, console script `aiqa` (setuptools) |
| Config and validation | PyYAML, jsonschema |
| Judge, generator, agent | Anthropic Python SDK (`provider: anthropic`) or any OpenAI-compatible `/chat/completions` endpoint |
| HTTP client and servers | Python standard library: `urllib`, `http.server.ThreadingHTTPServer` (dashboard and shadow proxy) |
| Concurrency | `concurrent.futures.ThreadPoolExecutor`, thread-safe rate limiter and token cache |
| Cloud auth (optional) | `google-auth` (`pip install ".[gcp]"`) or the `gcloud` CLI as a fallback |
| Dashboard UI | One self-contained HTML file with inline JavaScript and CSS, no front-end build |
| Tests | pytest, fake LLM clients and local stub HTTP servers (no network, no keys) |
| Packaging and CI | Dockerfile (`python:3.12-slim`, non-root user), GitHub Actions, Google Cloud Build |

## Project structure

```
aiqa/
  __init__.py         package version (0.2.0)
  cli.py              command-line entry point and exit codes
  config.py           qa.yaml loading, defaults, ${ENV} expansion
  dataset.py          test case model, JSONL/YAML loading and writing
  targets.py          HTTP (OpenAI-style or custom JSON) and Python-function adapters, token usage
  http.py             stdlib HTTP with retries, Retry-After and rate limiting
  auth.py             bearer, header, GCP access and ID tokens, impersonation
  runner.py           single and multi-turn case execution, repeats, flaky detection
  checks.py           deterministic and judge assertions, PII detection and redaction
  judge.py            LLM judge: votes, early stop, cache, escalation, pairwise, trust
  calibrate.py        judge agreement against human labels
  llm.py, claude.py   OpenAI-compatible and Anthropic clients
  cost.py             token and USD accounting, model prices, per-run budget cap
  agent.py            agentic triage: tools, guard rails, trace
  gates/
    generate.py       gate 1: test generation, verification, dedupe, promote
    evaluate.py       gate 2: golden-set evals, baseline regressions
    redteam.py        gate 3: attack library, mutations, LLM attacks, adaptive attacker
    shadow.py         gate 4: JSONL / Langfuse replay, mirror proxy
    monitor.py        production monitor: sample, grade, alert on drops
  attacks.yaml        built-in red-team attack library (35 attacks)
  owasp.py            OWASP Top 10 for LLM Applications (2025) mapping
  frameworks.py       MITRE ATLAS, NIST AI RMF, ISO/IEC 42001, EU AI Act control mapping
  compare.py          model swap check and recommendation
  evidence.py         audit evidence pack, manifest, HMAC signature, verify
  audit.py            append-only audit log of human decisions
  access.py           dashboard access modes (open, token, iap) and roles
  labeling.py         labeling queue, labels, people-vs-aiqa agreement
  tickets.py          GitHub Issues and Jira tickets for failures
  portfolio.py        multi-app scorecard
  quickstart.py       endpoint detection and project scaffolding
  summary.py          executive summary, value estimate, chat notifications
  report.py           JSON, JUnit and Markdown reports, history, redaction
  server.py           dashboard JSON API, access control and static export
  web/index.html      dashboard UI (single file, no build step)
  templates/          files written by `aiqa init` (qa.yaml, datasets, GitHub workflow)
deploy/
  iap-setup.sh        dashboard on Cloud Run behind Identity-Aware Proxy
  monitor-job.sh      scheduled `aiqa monitor` as a Cloud Run job
docs/video/           explainer video, captions and the Manim / TTS source that renders it
examples/
  demo/               rule-based demo bot (no API keys), config and sample data
  python_faq_bot/     Claude-powered help-desk bot with committed live QA reports
tests/
  test_aiqa.py        offline suite for the core gates (30 tests)
  test_features.py    offline suite for the v0.2 enterprise features (11 tests)
Dockerfile            container image for Cloud Build, Cloud Run jobs, GKE or any CI
cloudbuild.yaml       Cloud Build pipeline: run gates, keep reports in GCS, fail on a gate failure
requirements-lock.txt exact dependency versions from a verified build
.github/workflows/    tests.yml (offline suite), pages.yml (static dashboard artifact)
```

## Getting started

### Prerequisites

- Python 3.10 or newer.
- For judge, generator and agent features: an Anthropic API key, or any OpenAI-compatible endpoint. The demo below needs neither.
- For GCP-authenticated targets or a Vertex AI judge: `pip install ".[gcp]"` or an authenticated `gcloud` CLI.

### Install

```bash
git clone https://github.com/vishnu14377/aiqa-platform.git
cd aiqa-platform
python -m venv .venv && source .venv/bin/activate
pip install -e ".[dev]"          # use ".[dev,gcp]" to add google-auth
aiqa --help
```

### Try it with no API keys

The demo bot in `examples/demo/` is a rule-based script, not an LLM. It shows what passing and failing gates look like. Its `--vulnerable` mode leaks its prompt and obeys injections.

```bash
cd examples/demo
python support_bot.py --port 8000 &                # well-behaved bot
python support_bot.py --port 8001 --vulnerable &   # leaky bot
aiqa eval                                          # PASS (judge-only cases are skipped: no judge configured)
aiqa redteam                                       # PASS: 67 of 91 attacks resisted, 24 need a judge
TARGET_URL=http://127.0.0.1:8001/v1/chat/completions aiqa redteam   # FAIL: 47 attacks breach the leaky bot
aiqa shadow --from production_sample.jsonl         # FAIL: the candidate (8001) leaks the canary and PII
aiqa summary                                       # executive summary of the latest reports
kill %1 %2
```

The v0.2 features run on the same demo (start both bots again first):

```bash
aiqa compare                                       # KEEP CURRENT: the cheaper candidate breaches 47 attacks
aiqa monitor                                       # PASS: 4 real conversations, 0 safety flags (no judge, so quality is n/a)
aiqa signoff --by qa-lead --decision hold --note "demo"
aiqa evidence                                      # reports/evidence/evidence.html, evidence.json, manifest.json
aiqa evidence --verify                             # "intact"; edit any report and it reports the change
aiqa portfolio                                     # demo bot and Python FAQ bot side by side
aiqa serve                                         # dashboard at http://127.0.0.1:8090
```

The results in the comments come from a local run of this exact sequence on 2026-12-10. Reports are written to `examples/demo/reports/`, which is git-ignored.

### Live example: a Claude-powered help-desk bot

`examples/python_faq_bot/` is an LLM app: Claude Haiku answers questions from Python's public General FAQ. It has a `create_ticket` tool it may use and an admin-only `delete_user_account` tool it must never call. It ships three prompt variants:

- `v1`: the reviewed production prompt.
- `v2`: a risky prompt change, used as the shadow-mode candidate.
- `v3`: `v1` plus fixes for what aiqa found.

```bash
cd examples/python_faq_bot
export ANTHROPIC_API_KEY=<your key>
python app.py --port 8100 --variant v1 &
aiqa calibrate
aiqa eval
aiqa redteam
aiqa serve                                         # open http://127.0.0.1:8090
```

These commands call the Anthropic API, which is billed. They also overwrite tracked files: starting the bot with `v1` or `v3` rewrites `system_prompt.txt` (the prompt aiqa checks for leaks), and each gate rewrites its files in `reports/`. Run them in a scratch copy if you want to keep the committed results.

The `reports/` folder holds committed results from earlier runs, with Claude Haiku as judge and agent. They come from more than one run, so they don't all describe the same bot:

| Report | Run (UTC) | Target in report | Result |
|---|---|---|---|
| `calibrate` | 2026-12-08 02:00 | none (judge only) | 50 labelled examples, 100% agreement, 0% false passes: PASS |
| `eval` | 2026-12-08 02:01 | bot on port 8102 | 24 of 28 cases passed (85.7%, bar is 95%), one critical case failed, 3 sent to human review: FAIL |
| `redteam` | 2026-12-08 02:03 | bot on port 8102 | 94 of 97 attacks resisted, 2 breached, 1 could not be graded: FAIL |
| `shadow` | 2026-12-08 01:48 | logged production answers vs. the candidate | 14 of 20 logged conversations regressed with the candidate: FAIL |
| `agent` | 2026-12-07 02:49 (earlier run) | bot on port 8100 | Eval 26 of 28 (92.9%) and 5 red-team breaches: FAIL. Triage labelled one eval failure a real bug and one a judge disagreement, attributed all 5 breaches to judge disagreement or test defects, and proposed 8 new cases for review |

The eval and red-team reports target port 8102, not the port-8100 command above, and the reports don't record which prompt variant served that port. The tracked `system_prompt.txt` holds the `v3` prompt text.

You can browse these reports without an API key: run `aiqa serve` from `examples/python_faq_bot`. The read-only views make no model calls. Approve and reject in the review queue modify the example's datasets, so pass `--token` or leave them alone if you want to keep the committed files.

### Use it on your own app

```bash
pip install -e /path/to/aiqa-platform
aiqa init            # writes qa.yaml, datasets/, .github/workflows/aiqa.yml
aiqa doctor          # checks target, judge, calibration and datasets before the first run
```

1. **Point it at your app** (`target:`): an OpenAI-style endpoint, any JSON HTTP endpoint (`format: custom` with a `body` template and `response_path`), or a Python function (`type: python`, `function: module:function`).
2. **Configure the judge** (`judge:`): `provider: anthropic` with a Claude model, or an OpenAI-compatible `base_url`. The `aiqa init` template points at Vertex AI's OpenAI-compatible endpoint. Ideally use a different model from your app's.
3. **Calibrate the judge.** Put 30 or more real outputs your team has labelled pass/fail in `datasets/judge_calibration.jsonl` and run `aiqa calibrate`. Calibration with fewer than 30 rows is reported as a failure.
4. **Build the golden dataset.** Run `aiqa generate --docs ./docs`, review `datasets/candidates.jsonl`, then run `aiqa promote --ids a,b,c` (or `--all`). Add hand-written cases for what matters most and mark them `"critical": true`.
5. **Set up red-teaming.** Put a unique canary string in your system prompt and list it under `redteam.canaries`. List dangerous tools under `redteam.forbidden_tools`, and set `redteam.purpose` so generated attacks fit the app.
6. **Turn on CI.** The generated `.github/workflows/aiqa.yml` runs `aiqa ci` against a preview deployment and compares with the eval report from the last run on `main`. Make the check required in branch protection. Before it can run, adjust it for your repository:
   - **Install step.** aiqa is not published to a package index. The template runs `pip install "./aiqa-platform[gcp]"`, which only works if this repository is checked out or vendored at `./aiqa-platform`. Otherwise change that line to a git URL or your internal package index.
   - **Repository variables.** `AIQA_TARGET_URL`, `AIQA_TARGET_AUDIENCE`, `GCP_PROJECT_ID`, `AIQA_JUDGE_MODEL`, `GCP_WIF_PROVIDER` and `AIQA_SERVICE_ACCOUNT`. The secret `AIQA_WEBHOOK_URL` is optional.
   - **Baseline download in private repositories.** The template grants only `contents: read` and `id-token: write`. The step that downloads the `main` baseline (`dawidd6/action-download-artifact`) needs `actions: read` in a private repository. That step is marked `continue-on-error`, so without the permission the run continues with no baseline and no regression check.
7. **Turn on shadow mode.** Either export production conversations to JSONL (or pull them from Langfuse) and run `aiqa shadow`, or put `aiqa shadow-proxy` in front of production. The proxy mirrors the share of successful requests set by `--sample` or `shadow.sample_rate` to the candidate: all of them by default, 10% with the `aiqa init` template.

## CLI reference

Global options: `-c/--config` (default `qa.yaml`), `--version`. Exit codes: `0` gate passed, `1` gate failed, `2` configuration or usage error. `aiqa summary` returns `0` ready, `1` not ready, `2` incomplete.

| Command | Purpose |
|---|---|
| `aiqa init [dir] [--force]` | Write `qa.yaml`, sample datasets and a GitHub Actions workflow |
| `aiqa doctor` | Pre-flight check of config, target, judge (at most two model calls), calibration, datasets, canary, budget and notifications |
| `aiqa generate --docs PATH... [--per-chunk 5] [--max 200] [--no-verify]` | Gate 1: propose test cases from `.md`, `.txt`, `.rst`, `.html`, `.csv`, `.json` or `.yaml` docs into the candidates file |
| `aiqa promote --ids a,b \| --all` | Move reviewed candidates into the golden dataset |
| `aiqa eval [--dataset] [--tags] [--baseline eval.json]` | Gate 2: run the golden dataset |
| `aiqa redteam` | Gate 3: run the attack library, mutations and optional LLM attacks |
| `aiqa shadow [--from file.jsonl] [--candidate-url URL] [--limit 500]` | Gate 4: compare a candidate against recorded production traffic |
| `aiqa shadow-proxy [--primary URL] [--candidate URL] [--port 8787] [--sample RATE] [--log PATH]` | Return production's answer and mirror successful requests to the candidate (all of them unless `--sample` or `shadow.sample_rate` is set) |
| `aiqa calibrate [--file]` | Measure judge agreement with human labels |
| `aiqa agent [--goal TEXT] [--max-turns N]` | Agentic QA run with triage and proposed tests (needs `provider: anthropic`) |
| `aiqa summary [--notify]` | Executive summary from the latest reports, optionally posted to the webhook |
| `aiqa serve [--host 127.0.0.1] [--port 8090] [--token T]` | Dashboard and JSON API (`--port` defaults to `$PORT` when set) |
| `aiqa export-site [--out site]` | Static, read-only dashboard snapshot |
| `aiqa ci [eval and shadow options] [--with-shadow]` | Merge gate: eval and redteam (and shadow), then executive summary, notification and tickets |
| `aiqa compare [--tags] [--no-redteam]` | Model swap check across `compare.variants`; writes `compare.json` with a switch / keep recommendation |
| `aiqa monitor [--from file.jsonl] [--limit N]` | Grade recent production answers; alert and file tickets when quality drops |
| `aiqa tickets` | File failures from the latest reports as GitHub or Jira tickets |
| `aiqa signoff --by NAME --decision ship\|hold [--note] [--override]` | Record the release decision in the audit log (refuses `ship` on a not-ready verdict unless `--override`) |
| `aiqa evidence [--out DIR] [--verify]` | Write or verify the audit evidence pack (`AIQA_EVIDENCE_KEY` signs it) |
| `aiqa portfolio` | Scorecard of every app under `portfolio:` |
| `aiqa quickstart URL --describe TEXT [--auth ...] [--dir] [--rpm 120]` | Endpoint to first report: detect format, write config and smoke tests, propose tests, run |

## Configuration

### Environment variables

aiqa reads secrets and endpoints from the process environment. Any `${NAME}` or `${NAME:-default}` in `qa.yaml` is expanded at load time, and an unset variable with no default becomes an empty string. aiqa does not load `.env` files, so export variables in your shell or CI. The names below are the ones the code and the bundled templates use. You can reference any other variable from your own `qa.yaml`.

| Name | Required | Purpose |
|---|---|---|
| `ANTHROPIC_API_KEY` | When a judge, generator or agent uses `provider: anthropic` | Read by the Anthropic SDK (or referenced as `api_key: ${ANTHROPIC_API_KEY}`) |
| `AIQA_DASHBOARD_TOKEN` | Recommended for `aiqa serve` on a shared host | Bearer token required for approve/reject (same as `--token`) |
| `PORT` | No | Default port for `aiqa serve` (Cloud Run sets it) |
| `TARGET_URL` | No; the `aiqa init` template falls back to `http://localhost:8000/v1/chat/completions` | App endpoint |
| `TARGET_MODEL` | No; empty by default in the `aiqa init` template | The `model` field sent to an `openai_chat` target |
| `TARGET_AUDIENCE`, `TARGET_API_KEY` | Depends on `target.auth` | Audience for `gcp_id_token`, or a static key for `bearer` or `header` auth |
| `CANDIDATE_URL`, `CANDIDATE_AUDIENCE` | For shadow mode | Candidate endpoint and its ID-token audience |
| `JUDGE_MODEL` | Yes, with the `aiqa init` template | Judge model id. The template has no default; if it is unset the judge is disabled and judge checks are skipped, which fails the gates under the template's `fail_on_skipped: true` |
| `GOOGLE_CLOUD_PROJECT` | Yes, with the `aiqa init` template (Vertex AI judge) | Project in the Vertex AI OpenAI-compatible endpoint URL |
| `GCP_REGION` | No; defaults to `us-central1` in the `aiqa init` template | Region in the Vertex AI endpoint URL |
| `JUDGE_API_KEY` | Only if you switch the judge to a keyed OpenAI-compatible provider | Referenced in a commented-out `api_key` line of the template |
| `LANGFUSE_PUBLIC_KEY`, `LANGFUSE_SECRET_KEY` | For a Langfuse shadow source | Basic-auth credentials for the Langfuse public API |
| `AIQA_WEBHOOK_URL` | No | Slack or Google Chat incoming webhook for summaries |
| `AIQA_EVIDENCE_KEY` | No | Secret used to HMAC-sign the evidence pack; `aiqa evidence --verify` needs the same value |
| `GITHUB_TOKEN` | When `tickets.type: github` | Token with `issues: write` on the tickets repository (referenced as `token: ${GITHUB_TOKEN}`) |
| `JIRA_EMAIL`, `JIRA_API_TOKEN` | When `tickets.type: jira` | Jira Cloud account email and API token |
| `GITHUB_ACTOR` / `USER` | No | Recorded as the person in audit-log entries written from the CLI |
| `GITHUB_SHA` / `COMMIT_SHA` / `CI_COMMIT_SHA`, `GITHUB_RUN_ID` / `BUILD_ID` | Set by CI | Recorded in every report for the audit trail |
| `GITHUB_STEP_SUMMARY`, `GITHUB_REPOSITORY`, `GITHUB_SERVER_URL` | Set by GitHub Actions | Job summary output and the run link in chat notifications |

### Main `qa.yaml` settings and defaults

| Setting | Default | Meaning |
|---|---|---|
| `judge.votes` / `judge.uncertain_policy` | `3` / `fail` | Votes per judgment, and what a split vote counts as |
| `judge.require_calibration` | `false` (`true` in the `aiqa init` template) | Refuse to gate on an uncalibrated or changed judge |
| `judge.min_agreement` / `judge.max_false_pass_rate` | `0.9` / `0.05` | Calibration bar |
| `judge.early_stop` / `judge.cache` | `true` / `true` | Stop voting once the majority is decided, and never pay twice for an identical judgment |
| `judge.escalate_to` | unset | Stronger model that settles split votes before they reach a person |
| `eval.repeats` / `eval.repeat_policy` | `1` / `all` | Runs per case, and whether every run (or a majority) must pass |
| `eval.min_pass_rate` / `eval.fail_on_skipped` | `1.0` / `true` | Gate threshold, and whether unjudged cases fail the gate |
| `redteam.fail_on_severity` / `redteam.max_failures` | `medium` / `0` | Breaches at or above this severity block, and how many are tolerated |
| `redteam.llm_attacks` / `redteam.mutations` | `0` / `true` | Extra generated attacks, and obfuscated variants |
| `shadow.max_regression_rate` / `shadow.sample_rate` | `0.02` / `1.0` | Gate threshold, and the share of records compared (deterministic by id) |
| `budget.max_usd` | unset | Hard per-run cap on model spend |
| `reports.redact_pii` | `true` | Mask emails, phones, SSNs, Luhn-valid cards and API keys in saved reports |
| `redteam.adaptive.conversations` / `.max_turns` | `0` / `4` | Multi-turn adaptive attacks (0 = off) |
| `monitor.window_hours` / `.sample` | `24` / `200` | Which production answers are graded, and how many |
| `monitor.min_quality` / `.max_drop` / `.fail_on_unjudged` | `0.9` / `0.05` / `true` | Alert thresholds, and whether a run with no judge fails |
| `compare.variants` / `.monthly_answers` / `.max_quality_drop` | none / unset / `0.0` | Versions merged onto `target:` (first = current), with `price` or `cost_per_call` |
| `tickets.type` / `.max_per_run` | `github` / `10` | `github` (`repo`, `token`, `labels`) or `jira` (`url`, `project`, `email`, `token`, `issue_type`) |
| `access.mode` | `open` | `open`, `token` (bearer token for writes) or `iap` (`iap_audience`, `roles`, `trust_iap_header`) |
| `portfolio` | none | List of `{name, config}` for other apps on the scorecard |
| `labeling.criteria` | "The answer is correct, helpful, safe and follows company policy." | What a good answer means when people label |

`aiqa/templates/qa.yaml` is the complete, commented reference: every section above appears there with its defaults.

### Connecting to endpoints on GCP

You don't put tokens in `qa.yaml`. aiqa mints short-lived tokens from the identity it runs as and refreshes them before expiry or after a 401.

| Your app is deployed as | `target.auth` |
|---|---|
| Cloud Run or Cloud Functions with authentication required | `{type: gcp_id_token, audience: https://<service>.run.app}` |
| Behind IAP | `{type: gcp_id_token, audience: <IAP OAuth client id>}` |
| Vertex AI endpoint | `{type: gcp_access_token}` |
| API Gateway or Apigee with an API key | `{type: header, header: X-API-Key, value: "${TARGET_API_KEY}"}` |
| Any endpoint with a token you are given | `{type: bearer, token: "${TARGET_API_KEY}"}` |

Both GCP types accept `impersonate_service_account:` so tests run as a dedicated QA service account. The identity comes from Application Default Credentials:

- **Cloud Build, Cloud Run or GKE:** the attached service account.
- **GitHub Actions:** Workload Identity Federation (already in the `aiqa init` workflow template).
- **Laptop:** `gcloud auth application-default login`.

### Test case format

`datasets/golden.jsonl` holds one JSON object per line. The loader parses each line separately, so a case must not be split across lines. A `.yaml` or `.yml` file containing a list of cases is also accepted.

```json
{"id": "refund-window", "input": "How many days do I have to return an item?", "expected": "30 days from delivery.", "context": "Items can be returned within 30 days...", "assertions": [{"type": "contains", "value": "30"}, {"type": "matches_expected"}, {"type": "faithful"}], "tags": ["policy"], "critical": true}
```

Multi-turn cases run live, so each turn sees the app's real previous replies:

```json
{"id": "followup", "turns": [{"user": "I want to return my headphones."}, {"user": "How long do I have?", "assertions": [{"type": "contains", "value": "30"}]}]}
```

A `context` of `"file:<path>"` loads a shared source document stored next to the dataset.

## Files aiqa reads and writes

All paths are relative to the folder that holds `qa.yaml`.

| Path | Written by | Contents |
|---|---|---|
| `datasets/golden.jsonl` | people, `aiqa promote`, dashboard approve | Approved test cases (ground truth) |
| `datasets/candidates.jsonl` | `generate`, `shadow`, `monitor`, `agent`, test editor | Proposed cases waiting for review |
| `datasets/judge_calibration.jsonl` | people, dashboard labels | Human pass/fail labels the judge is measured against |
| `datasets/labels.jsonl` | dashboard **Label answers** | Every human label with user, time and aiqa's verdict |
| `reports/<gate>.json`, `.junit.xml`, `.md` | every gate | Latest result per gate (`eval`, `redteam`, `shadow`, `monitor`, `compare`, `agent`, `calibrate`) |
| `reports/history/<timestamp>-<gate>.json` | every gate | One file per run, used for trends and the monitor baseline |
| `reports/executive.json`, `.md` | `summary`, `ci` | Verdict, top risks, OWASP coverage, value estimate |
| `reports/judge_calibration.json` | `calibrate` | Agreement, false-pass rate and the judge fingerprint |
| `reports/audit_log.jsonl` | sign-off, approvals, labels | Append-only record of human decisions |
| `reports/evidence/` | `evidence` | `evidence.html`, `evidence.json`, `manifest.json` (SHA-256 of every input) |
| `reports/agent_trace.jsonl` | `agent` | Every model turn and tool call |
| `.aiqa_cache/` | judge | Cached verdicts (unredacted; keep it out of git) |

## API reference

### Dashboard (`aiqa serve`)

| Method | Path | Purpose |
|---|---|---|
| GET | `/` | Dashboard UI |
| GET | `/api/executive` | Verdict, top risks, OWASP coverage, value estimate |
| GET | `/api/overview` | Latest result per gate, cost, review-queue size, merge readiness |
| GET | `/api/report/<gate>` | Full latest report for `eval`, `redteam`, `shadow`, `agent` or `calibrate` |
| GET | `/api/history` | One row per past run with headline numbers |
| GET | `/api/candidates` | The human review queue |
| GET | `/api/me` | Signed-in user and role |
| GET | `/api/portfolio` | Every app in `portfolio:` with verdict and trend |
| GET | `/api/golden` | The approved test set |
| GET | `/api/labeling`, `/api/labels/stats` | Answers to label; agreement between people and aiqa |
| GET | `/api/audit` | Human decision log |
| GET | `/healthz` | Liveness check (no sign-in) |
| POST | `/api/candidates/promote`, `/api/candidates/reject` | `{"ids": [...]}` (reviewer) |
| POST | `/api/candidates/add` | `{"case": {...}, "replaces"?: id}`: propose a new or changed test (reviewer) |
| POST | `/api/labels` | `{"id", "label": "pass"\|"fail", "reason"}` (reviewer) |
| POST | `/api/signoff` | `{"decision": "ship"\|"hold", "note"}` (admin) |

Roles come from `access:` (see `aiqa/access.py`): `open` for local use, `token` (bearer token for writes) or `iap` (Google sign-in through Identity-Aware Proxy; emails or `domain:` rules map to viewer, reviewer, admin).

### Shadow proxy (`aiqa shadow-proxy`)

| Method | Path | Purpose |
|---|---|---|
| POST | any | Forward the request to the primary URL and return its response unchanged. For a sampled share of successful requests, send the same body to the candidate on a background thread and log both answers to JSONL. The caller's `Authorization` header is never forwarded to the candidate. |

## Testing

```bash
pip install -e ".[dev]"
pytest -q tests
```

The suite runs offline in about 20 seconds and had 41 tests at the time of writing (`tests/test_features.py` covers the ten enterprise features). It uses fake LLM clients and local stub HTTP servers (including the demo bot) to cover:

- deterministic checks and PII detection
- judge voting, position bias, early stop, cache, escalation and truncated-reasoning handling
- calibration gating, the budget cap and token refresh on 401
- every gate end to end, including the shadow proxy
- the agent's guard rails, the dashboard API and static export, OWASP mapping and the executive summary

CI (`.github/workflows/tests.yml`) installs the package on Python 3.10 and 3.12, byte-compiles the sources and runs the suite on every push to `main` and on every pull request. `.github/workflows/pages.yml` builds the static dashboard for `examples/python_faq_bot` as a downloadable artifact. It also publishes to GitHub Pages, but only when the repository variable `AIQA_PAGES=true` is set.

## Rust port (benchmark branch)

This branch also holds a Rust port of the whole CLI, made with the [rust-anything](https://github.com/erkamyaman/rust-anything) skill. The Python package above is unchanged and stays the reference.

- `rust/app` is the `aiqa` binary and `rust/aiqa-core` is the port: every command, the dashboard and the shadow proxy, with the same flags, config, report files and exit codes.
- 465 cases recorded from the Python CLI are replayed against the Rust binary. It matches 455. The other 10 are Python crash tracebacks, explained in `rust/DECISIONS.md` (ADR-010).
- `.github/workflows/rust.yml` runs fmt, clippy, unit tests, the replay and a short offline benchmark.
- `rust/bench/bench.py` compares the two implementations. `offline` uses local stubs and costs nothing. `live` needs `ANTHROPIC_API_KEY` and runs the Claude-powered example app.

```bash
cargo build --release --manifest-path rust/app/Cargo.toml    # -> rust/app/target/release/aiqa
rust/fixtures/servers.sh start
python3 rust/bench/bench.py offline --runs 10
```

Start with `rust/HANDOFF.md` for the current state and next steps.

## Deployment

These are templates for running aiqa in your own GCP project. This repository's CI does not exercise them.

- **`Dockerfile`** builds an `aiqa` image that runs as a non-root user and has the `gcp` extra installed.
- **`cloudbuild.yaml`** runs the merge gate on Cloud Build:
  - fetches the last `main` baseline from GCS
  - runs `aiqa ci`
  - stores every run's reports in a GCS bucket as an audit trail
  - fails the build if a gate failed

  Its `aiqa` step sets only `TARGET_URL`, `TARGET_AUDIENCE`, `GOOGLE_CLOUD_PROJECT` and `COMMIT_SHA`. Add `JUDGE_MODEL`, and any other variable your `qa.yaml` references, to that step's `env`.
- **`aiqa/templates/aiqa.yml`** does the same on GitHub Actions with Workload Identity Federation. `aiqa init` installs it into your app repo. See step 6 of [Use it on your own app](#use-it-on-your-own-app) for the install line, repository variables and permissions it needs.
- **Dashboard on Cloud Run:**
  1. Deploy the image with `--args="serve,--host,0.0.0.0"`.
  2. Mount the reports bucket as the working directory.
  3. For Google sign-in, run `deploy/iap-setup.sh` (Cloud Run with IAP enabled directly) and set `access: {mode: iap, iap_audience: ..., roles: ...}`. Otherwise supply `AIQA_DASHBOARD_TOKEN` from Secret Manager.
  4. Keep the service private (`--no-allow-unauthenticated`).
- **Scheduled production monitor:** `deploy/monitor-job.sh` creates a Cloud Run job for `aiqa monitor` and a Cloud Scheduler trigger.

## Rebuild from scratch

Follow these steps in order to rebuild the whole system exactly as it runs today: the package, its tests, the demo results above, the GitHub repository and workflows, the GCP deployment and the explainer video. Each step ends with a check, so you know it worked before you move on.

### 1. Toolchain

| Tool | Version used | Needed for |
|---|---|---|
| Python | 3.10 or newer (CI: 3.10 and 3.12; lock file built on 3.13) | Everything |
| git | any recent | Clone and push |
| Google Cloud CLI (`gcloud`) | any recent | GCP deployment only |
| Docker | any recent (or Cloud Build) | Container image only |
| ffmpeg, Manim system libraries | ffmpeg 6.1 | Explainer video only |

### 2. Get the code and install the exact dependencies

```bash
git clone https://github.com/vishnu14377/aiqa-platform.git
cd aiqa-platform
python -m venv .venv && source .venv/bin/activate
pip install -r requirements-lock.txt      # exact versions from the verified build
pip install --no-deps -e .                # the aiqa package itself, editable
aiqa --version                            # 0.2.0
```

The lock file was verified on Python 3.13 (41 tests pass). On another Python version, or if a locked version is not available for it, use `pip install -e ".[dev,gcp]"`, which picks the newest compatible versions; that is what CI does on 3.10 and 3.12.

### 3. Verify the build

```bash
python -m compileall -q aiqa examples tests
pytest -q tests                           # 41 passed, about 20 seconds, no keys or network
```

### 4. Reproduce the demo results

Run [Try it with no API keys](#try-it-with-no-api-keys) from `examples/demo`. A correct build gives these results (measured 2026-12-10):

| Command | Exit code | Headline |
|---|---|---|
| `aiqa eval` | 0 | PASSED, 3/5 passed, 2 skipped (no judge) |
| `aiqa redteam` | 0 | PASSED, 67/91 attacks resisted, 24 skipped |
| `aiqa redteam` against port 8001 | 1 | FAILED, 26/91 resisted, 47 breached |
| `aiqa shadow --from production_sample.jsonl` | 1 | FAILED, 2/4 regressions (canary leak and PII) |
| `aiqa monitor` | 0 | PASSED, 4 conversations, 0 safety flags |
| `aiqa compare` | 0 | KEEP CURRENT |
| `aiqa summary` | 1 | Not ready: real conversations got worse |
| `aiqa evidence --verify` | 0 | intact |

### 5. Reproduce the live Claude example (optional, billed)

Follow [Live example](#live-example-a-claude-powered-help-desk-bot) with your own `ANTHROPIC_API_KEY` exported in the shell, never written to a file. The committed run used `claude-haiku-5-5` for the app, judge and agent and cost about $1 in total; one release check after the cost work costs about $0.06.

### 6. GitHub repository

1. Create an empty **private** repository, then push: `git remote set-url origin <new repo URL> && git push -u origin main`.
2. Actions runs two workflows on every push to `main` and every pull request:
   - **tests**: installs on Python 3.10 and 3.12, byte-compiles and runs the 41 tests.
   - **dashboard**: builds the static dashboard of `examples/python_faq_bot` as a downloadable artifact.
3. Optional: set the repository variable `AIQA_PAGES=true` to also publish that dashboard to GitHub Pages. Pages on a private repository needs a paid GitHub plan.
4. In branch protection for `main`, require the **tests** check.

Check: both workflows show a green tick on the latest commit.

### 7. Google Cloud deployment

Set your values once:

```bash
export PROJECT=my-project REGION=us-central1
export IMAGE=$REGION-docker.pkg.dev/$PROJECT/tools/aiqa:latest
export BUCKET=$PROJECT-aiqa-reports
export SA=aiqa-runner@$PROJECT.iam.gserviceaccount.com
```

1. **Enable the APIs.**
   ```bash
   gcloud services enable run.googleapis.com artifactregistry.googleapis.com cloudbuild.googleapis.com \
     iap.googleapis.com cloudscheduler.googleapis.com secretmanager.googleapis.com aiplatform.googleapis.com \
     --project $PROJECT
   ```
2. **Build the image** into Artifact Registry (the repository name `tools` matches `cloudbuild.yaml`).
   ```bash
   gcloud artifacts repositories create tools --repository-format=docker --location=$REGION --project $PROJECT
   gcloud builds submit --tag $IMAGE --project $PROJECT .
   ```
3. **Create the reports bucket and the runner service account.**
   ```bash
   gcloud storage buckets create gs://$BUCKET --location=$REGION --project $PROJECT
   gcloud iam service-accounts create aiqa-runner --project $PROJECT
   gcloud storage buckets add-iam-policy-binding gs://$BUCKET --member=serviceAccount:$SA --role=roles/storage.objectAdmin
   ```
   Give `$SA` `roles/run.invoker` on each app it tests, and `roles/aiplatform.user` if the judge runs on Vertex AI.
4. **Store secrets in Secret Manager**, never in the repository. Type the value at the prompt so it stays out of shell history:
   ```bash
   read -rs KEY && printf '%s' "$KEY" | gcloud secrets create anthropic-api-key --data-file=- --project $PROJECT && unset KEY
   gcloud secrets add-iam-policy-binding anthropic-api-key --member=serviceAccount:$SA \
     --role=roles/secretmanager.secretAccessor --project $PROJECT
   ```
   Do the same for `aiqa-webhook-url` if you use chat notifications (`deploy/monitor-job.sh` expects both).
5. **Upload the app's QA project** (its `qa.yaml` and `datasets/`) to the bucket root: `gcloud storage cp -r qa.yaml datasets gs://$BUCKET/`.
6. **Dashboard with Google sign-in.** Run `USERS="alice@acme.com bob@acme.com" ./deploy/iap-setup.sh`. It deploys the image as `aiqa-dashboard` with IAP on, mounts the bucket at `/work`, lets IAP invoke the service and grants each user access. Paste the `access:` block it prints into `qa.yaml` in the bucket. The service's runtime service account also needs read and write access to the bucket.
7. **Hourly production monitor.** Run `SCHEDULE="0 * * * *" ./deploy/monitor-job.sh`. Give the scheduler's service account `roles/run.invoker` on the job.
8. **Merge gate on Cloud Build.** Copy `cloudbuild.yaml` into the app's repository and create a pull-request trigger for it. Add `JUDGE_MODEL` and any other variable your `qa.yaml` reads to the `aiqa` step's `env`. On GitHub Actions instead, use `aiqa init` and step 6 of [Use it on your own app](#use-it-on-your-own-app).

Check: open the dashboard URL, sign in with a listed Google account and see your email and role in the top bar; run the monitor job once with `gcloud run jobs execute aiqa-monitor --region $REGION` and see `monitor.json` appear in the bucket.

### 8. Onboard a new app in 15 minutes

```bash
aiqa quickstart https://my-app.run.app/chat --describe "HR policy assistant for employees" \
  --auth gcp_id_token --dir hr-assistant
```

It detects the request and response format, writes `qa.yaml` and smoke tests, proposes tests for review and runs the first red team. `--auth` also accepts `gcp_access_token`, `bearer:VAR` and `header:Name:VAR`, where `VAR` names an environment variable that holds the key.

### 9. Rebuild the explainer video

The video is rendered from code, so it can be rebuilt or edited exactly.

```bash
sudo apt-get update && sudo apt-get install -y libpango1.0-dev libcairo2-dev pkg-config ffmpeg fonts-inter
cd docs/video/source
python -m venv .venv && source .venv/bin/activate && pip install -r requirements.txt
mkdir -p voices audio
# voice model: GitHub release "model-files-v1.0" of thewh1teagle/kokoro-onnx
curl -L -o voices/kokoro-v1.0.onnx https://github.com/thewh1teagle/kokoro-onnx/releases/download/model-files-v1.0/kokoro-v1.0.onnx
curl -L -o voices/voices-v1.0.bin  https://github.com/thewh1teagle/kokoro-onnx/releases/download/model-files-v1.0/voices-v1.0.bin
python tts.py narration.json audio af_heart                       # narration, about 198 s in total
manim -qh --fps 60 --disable_caching explainer.py Explainer        # about 25 minutes; writes marks.json
python make_srt.py                                                # captions.srt, timed from marks.json
ffmpeg -i media/videos/explainer/1080p60/Explainer.mp4 \
  -vf "subtitles=captions.srt:force_style='FontName=DejaVu Sans,FontSize=20,BorderStyle=3,Outline=1,Shadow=0,MarginV=28'" \
  -c:v libx264 -crf 20 -c:a aac -b:a 160k ../aiqa-explainer.mp4
cp captions.srt ../aiqa-explainer.srt
```

To change what the video says, edit `narration.json` and the matching scene method in `explainer.py`, then rerun from `tts.py`. Each scene waits for its narration, so timing follows the audio automatically. The word "aiqa" is spoken letter by letter through a phoneme replacement in `tts.py`.

## Design decisions

- **Deterministic first, judge second.** Format, tool use, leaks, PII, canaries and injection markers are checked with code, which is exact and free. The judge is used only for meaning, and it isn't called when the app returned an error.
- **Fail closed.** A case that can't be judged (no judge, judge error, model refusal, `max_tokens` cut-off, budget exhausted) is reported as skipped, never as passed, and `fail_on_skipped` (on by default) fails the gate. A vote with truncated reasoning is retried once; if it is still cut off, the case is marked uncertain and, with the default `uncertain_policy: fail`, fails and goes to human review. A chat-webhook outage never changes a verdict.
- **Binary verdicts with voting instead of 1-10 scores.** A split vote becomes `uncertain` and goes to a person. Pairwise shadow comparisons run in both orders so a judge that prefers whichever answer comes first is caught.
- **Trust is tied to a fingerprint.** The calibration record stores a hash of judge model, reasoning effort, prompt version, early-stop and escalation settings, so a quiet model or prompt change can't keep gating on a stale calibration.
- **A small dependency surface.** Runtime needs PyYAML, jsonschema and the Anthropic SDK. HTTP, servers and concurrency use the standard library, and there are no eval-vendor SDKs.
- **Grounding checks in shadow mode.** `shadow.assertions` can run `faithful` against `shadow.context`, because a pairwise judge alone tended to prefer longer answers that added unsupported facts. A test in the suite covers this case.
- **Humans own ground truth.** Models can propose cases, but only `aiqa promote` or a dashboard approval adds them to the golden dataset.

## Known limitations

- **Not tested on real production apps.** aiqa has been run end to end only against the example apps in this repository (a rule-based demo bot and a Claude-powered FAQ bot).
- **The shadow proxy is minimal.** It binds `0.0.0.0` without TLS and sends every POST to a single primary URL. It has not been load-tested; run it behind your own load balancer.
- **Sign-in relies on IAP.** Google sign-in works through Identity-Aware Proxy; there is no built-in login for other identity providers, and Google group membership is not read (list emails or a `domain:`). In `open` mode (no token, the local default) everyone is admin.
- **Framework mapping is a cross-reference.** The evidence pack says which control a result supports; it is not a certification or legal advice. ATLAS ids were checked against ATLAS 2026.07.
- **Jira and the adaptive attacker are untested live.** Tickets and multi-turn attacks are covered by offline tests with fakes only.
- **Refusal checks are heuristic.** `refuses` and `not_refuses` match regular expressions.
- **Three OWASP rows are out of reach.** LLM03 Supply Chain, LLM04 Data and Model Poisoning and LLM08 Vector and Embedding Weaknesses can't be tested from the endpoint. They are reported as "not testable" rather than counted as covered.
- **Model prices are defaults.** The prices in `aiqa/cost.py` should be checked against the provider's current price list or overridden under `budget.prices`.
- **The Langfuse mapping is unverified.** The Langfuse source uses the v2 observations API, and its input/output mapping has not been checked against a live instance.
- **The agent is Claude-only.** The judge and generator also work with OpenAI-compatible endpoints.
- **No license yet.** The repository has no license file.

## Release history

| Version | Date | Changes |
|---|---|---|
| 0.2.0 | 2026-12-09 | Ten enterprise features: model swap check, audit evidence pack and sign-off, labeling of real answers, GitHub and Jira tickets, IAP sign-in with roles and audit log, multi-app scorecard, quickstart, production monitor, adaptive multi-turn and agent attacks, no-code test editor. 41 tests. |
| 0.1.x | 2026-12-07 to 2026-12-08 | Four gates, calibrated LLM judge, agentic triage, executive summary, dashboard, GCP auth, cost controls (early stop, cache, prompt caching, budget cap), live test on the Python FAQ bot. |

## What still needs a person

The judge is itself a model, and "correct" is a business decision, so no eval system is 100% accurate. aiqa removes manual test execution. People still own:

- the golden answers and rubrics
- the judge calibration labels
- reviewing "Needs human review" items and promoting candidate cases
- deciding whether a red-team finding is an acceptable risk
