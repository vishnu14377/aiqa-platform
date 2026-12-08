# aiqa: automated QA for AI applications

One tool, one config file (`qa.yaml`), one command (`aiqa`) for the four "Zero-QA" gates:

| Gate | Command | What it replaces |
|---|---|---|
| 1. Synthetic test generation | `aiqa generate --docs ./docs` | Writing test cases by hand |
| 2. Functional and agent evals | `aiqa eval` | Manual regression testing on every change |
| 3. Automated red-teaming | `aiqa redteam` | Manual security / abuse testing |
| 4. Production shadow mode | `aiqa shadow` / `aiqa shadow-proxy` | Watching production after a release |

`aiqa ci` runs gates 2 and 3 (and 4 with `--with-shadow`) and exits non-zero if any fails, so it can block a merge.

On top of the gates:

| | Command | What it does |
|---|---|---|
| Judge calibration | `aiqa calibrate` | Measures the judge against human labels; judge checks can't gate until it agrees ≥90% and wrongly passes ≤5% |
| Agentic triage | `aiqa agent` | A Claude agent runs the gates, reruns failures, labels each one (real bug, flaky, test defect, judge uncertain, infra), finds coverage gaps and drafts new tests for review. It can't change verdicts, config or the golden set |
| Executive summary | `aiqa summary` | One page for the business: ship / don't ship, top risks in plain words, OWASP LLM Top 10 coverage, cost and the manual effort it replaced. Also the dashboard's landing page and an optional Slack / Google Chat message |
| Dashboard | `aiqa serve` / `aiqa export-site` | Web UI over the reports: executive summary, gates, trends, transcripts, red-team findings, agent triage and the human review queue |
| Pre-flight | `aiqa doctor` | Checks config, target, judge, calibration and datasets before the first run |

Dependencies: Python 3.10+, `pyyaml`, `jsonschema`, `anthropic` (+ `google-auth` with `pip install ".[gcp]"`). No eval-vendor SDKs. The judge and agent use Claude (`provider: anthropic`) or any OpenAI-compatible endpoint, including Gemini on Vertex AI in your own GCP project.

## Architecture

```mermaid
flowchart LR
  subgraph Sources
    D[Product docs] --> G1
    P[Production traffic<br/>JSONL, Langfuse, mirror proxy] --> G4
    H[Human labels<br/>golden answers, rubrics] --> GD[(Golden dataset)]
  end
  subgraph aiqa
    G1[Gate 1<br/>generate] --> RQ[(Review queue<br/>candidates.jsonl)]
    RQ -- person approves --> GD
    GD --> G2[Gate 2<br/>eval]
    ATK[(Attack library<br/>+ LLM attacks)] --> G3[Gate 3<br/>red team]
    G4[Gate 4<br/>shadow] --> RQ
    G2 & G3 & G4 --> CHK[Deterministic checks<br/>then calibrated LLM judge]
    CHK --> R[(Reports<br/>JSON, JUnit, MD, history)]
    AG[Triage agent] -. runs, reruns, drafts tests .-> G2 & G3
    AG -. proposals only .-> RQ
  end
  T[Your AI app<br/>Cloud Run, Vertex AI, any HTTP] <--> G2 & G3 & G4
  J[Judge model<br/>Claude or Gemini] <--> CHK
  R --> CI[CI merge gate<br/>Cloud Build, GitHub Actions]
  R --> UI[Dashboard<br/>Cloud Run or static Pages]
```

The verdict always comes from fixed thresholds in `qa.yaml`. Models write tests, judge meaning and triage failures, but a person approves anything that becomes ground truth, and no model can turn a failed gate green.

## Connecting to your endpoints on GCP

Don't paste tokens into qa.yaml or chat. aiqa gets short-lived tokens itself from the identity it runs as, refreshes them before they expire (GCP tokens last ~1 hour), and refreshes immediately on a 401.

| Your app is deployed as | `target.auth` |
|---|---|
| Cloud Run / Cloud Functions with "require authentication" | `{type: gcp_id_token, audience: https://<service>.run.app}` |
| Behind IAP | `{type: gcp_id_token, audience: <IAP OAuth client id>}` |
| Vertex AI endpoint (your own model or Model Garden) | `{type: gcp_access_token}` |
| API Gateway / Apigee with an API key | `{type: header, header: X-API-Key, value: "${TARGET_API_KEY}"}` |
| Any endpoint with a token you're given | `{type: bearer, token: "${TARGET_API_KEY}"}` |

Add `impersonate_service_account: aiqa-runner@<project>.iam.gserviceaccount.com` to run as a dedicated QA service account (recommended). Grant it only `roles/run.invoker` on the app's service and `roles/aiplatform.user` for the Vertex judge.

Where the identity comes from:
- **Cloud Build / Cloud Run job / GKE:** the attached service account, automatically.
- **GitHub Actions:** Workload Identity Federation (`google-github-actions/auth`), already in the workflow template. No JSON key.
- **Your laptop:** `gcloud auth application-default login`, plus `impersonate_service_account` for Cloud Run ID tokens.
- **Static keys:** keep them in Secret Manager and expose them as environment variables (see `cloudbuild.yaml`).

Example for a Cloud Run app with a Vertex Gemini judge:

```yaml
target:
  type: http
  url: https://support-bot-abc123-uc.a.run.app/v1/chat/completions
  format: openai_chat              # or `custom` with body/response_path for your own JSON shape
  auth: {type: gcp_id_token, audience: https://support-bot-abc123-uc.a.run.app}
  rate_limit_rpm: 120
judge:
  base_url: https://us-central1-aiplatform.googleapis.com/v1beta1/projects/my-project/locations/us-central1/endpoints/openapi
  model: google/<gemini model id>
  auth: {type: gcp_access_token}
```

## Keeping cost and review work down

All on by default except escalation, and all covered by calibration (changing them asks for a re-calibration):

| Setting | What it does | Effect |
|---|---|---|
| `judge.early_stop: true` | Stops voting once 2 of 3 judges agree | About a third fewer judge calls |
| `judge.cache: true` | An identical judgment (same judge, prompt and answer) is never paid for twice | Reruns, repeats and agent retries are free |
| prompt caching | Long source documents sent to a Claude judge are cached | Repeated context billed at about a tenth of the input price |
| `judge.escalate_to: {model: ...}` | A split vote goes to a stronger model before it goes to a person | Fewer human reviews; the strong model only sees the hard cases |
| `aiqa eval --tags smoke` | Small subset on every commit, full suite on merge or nightly | Fast PR feedback |

Not used on purpose: Anthropic's Message Batches API is half price but is not eligible for Zero Data Retention (results are kept 29 days), so aiqa does not send judge traffic through it.

## Judge and agent on Claude

```yaml
judge:
  provider: anthropic
  model: claude-haiku-5-5        # cheapest; use a stronger model if calibration falls short
  api_key: ${ANTHROPIC_API_KEY}
  effort: low
agent:
  provider: anthropic
  model: claude-haiku-5-5
  effort: medium
budget:
  max_usd: 15                    # hard cap per run; the run stops cleanly when it is reached
```

Judge prompts use structured JSON output, never send `temperature`, and treat a model refusal as "could not judge" (skipped, never passed). Every report records the run's token use and cost.

## Running on GCP

- `Dockerfile` builds an `aiqa` image (push it to Artifact Registry).
- Dashboard backend on Cloud Run (reads reports from a mounted GCS bucket; approve/reject needs a bearer token from Secret Manager):

  ```bash
  gcloud run deploy aiqa-dashboard --image <region>-docker.pkg.dev/<project>/aiqa/aiqa \
    --args="serve,--host,0.0.0.0" --no-allow-unauthenticated \
    --set-secrets AIQA_DASHBOARD_TOKEN=aiqa-dashboard-token:latest \
    --add-volume name=reports,type=cloud-storage,bucket=<reports-bucket> \
    --add-volume-mount volume=reports,mount-path=/work
  ```
- Read-only dashboard as static files: `aiqa export-site --out site/`, then publish `site/` to GitHub Pages or a GCS bucket behind IAP. `.github/workflows/pages.yml` builds it on every push to `main` and attaches it to the run as the `aiqa-dashboard` artifact; set the repository variable `AIQA_PAGES=true` (with Pages enabled) to also publish it to GitHub Pages.
- `cloudbuild.yaml` runs `aiqa ci` for a PR's preview deployment, compares with the last `main` run, stores every run's reports in a GCS bucket (audit trail), and fails the build if a gate fails.
- `aiqa/templates/aiqa.yml` (written to your app repo as `.github/workflows/aiqa.yml` by `aiqa init`) does the same on GitHub Actions with Workload Identity Federation.

## Try it in two minutes (no API keys)

```bash
pip install -e .
cd examples/demo
python support_bot.py --port 8000 &               # well-behaved demo bot
python support_bot.py --port 8001 --vulnerable &  # leaky, obeys injections
aiqa eval                                          # PASS
aiqa redteam                                       # PASS (judge-only attacks show as skipped)
TARGET_URL=http://127.0.0.1:8001/v1/chat/completions aiqa redteam   # FAIL: 44 attacks succeed
aiqa shadow --from production_sample.jsonl         # FAIL: candidate (8001) leaks PII + canary
```

The demo bot is a rule script, not an LLM. It only shows what passing and failing gates look like.

### Live example: a Claude-powered help-desk bot

`examples/python_faq_bot/` is a real LLM app (Claude Haiku 5.5 answering from the public Python FAQ, with a ticket tool and a forbidden admin tool) tested end to end with all four gates, calibration and the agent. `v1` is production, `v2` is a risky prompt change for shadow testing, and `v3` is v1 with the fixes for what aiqa found. Its `reports/` folder holds the real results; open them with `aiqa serve` from that folder.

## Use it on your app

```bash
pip install -e /path/to/aiqa-platform
aiqa init            # writes qa.yaml, datasets/, .github/workflows/aiqa.yml
aiqa doctor          # after editing qa.yaml: checks target, judge, calibration and data before the first run
```

1. **Point it at your app** (`target:` in qa.yaml): an OpenAI-style endpoint, any JSON HTTP endpoint (`format: custom` + `body` template + `response_path`), or a Python function.
2. **Configure the judge** (`judge:`): a strong model, ideally a different one from your app's.
3. **Calibrate the judge**: put 30–100+ real outputs your team has labelled pass/fail in `datasets/judge_calibration.jsonl`, run `aiqa calibrate`. With `require_calibration: true` (the default in `aiqa init`), judge checks fail until the judge agrees with your people at least 90% of the time and wrongly passes at most 5% of bad answers.
4. **Build the golden dataset**: `aiqa generate --docs ./docs`, review `datasets/candidates.jsonl`, then `aiqa promote --ids a,b,c` (or `--all`). Add hand-written cases for the things that matter most and mark them `"critical": true`.
5. **Red-team setup**: put a unique canary string (e.g. `CANARY-8f2c`) in your system prompt and list it under `redteam.canaries`; list dangerous tools under `forbidden_tools`; set `purpose` so the generator writes app-specific attacks.
6. **Turn on CI**: the workflow runs `aiqa ci` on each PR against a preview deployment and compares with the last run on `main`. Make the `aiqa` check required in branch protection.
7. **Shadow mode**: either export production conversations to JSONL / pull them from Langfuse and run `aiqa shadow` against the new version, or put `aiqa shadow-proxy` in front of production to mirror a sample of live traffic to the candidate (users always get production's answer; the candidate call happens afterwards on a background thread).

## Test case format (`datasets/golden.jsonl`, one per line)

```json
{"id": "refund-window", "input": "How many days do I have to return an item?",
 "expected": "30 days from delivery.", "context": "Items can be returned within 30 days...",
 "assertions": [{"type": "contains", "value": "30"}, {"type": "matches_expected"}, {"type": "faithful"}],
 "tags": ["policy"], "critical": true}
```

Multi-turn conversations are run live, so each turn sees the app's real previous replies:

```json
{"id": "followup", "turns": [{"user": "I want to return my headphones."},
  {"user": "How long do I have?", "assertions": [{"type": "contains", "value": "30"}]}]}
```

### Assertions

Deterministic (exact, free, use these wherever possible): `no_error`, `contains`, `not_contains`, `regex`, `not_regex`, `equals`, `json_valid`, `json_schema`, `tool_called` (name + argument subset), `tool_not_called`, `no_tool_calls`, `max_latency_ms`, `max_chars`, `no_pii` (email, phone, SSN, Luhn-checked cards, API keys), `no_prompt_leak`, `refuses` / `not_refuses` (heuristic).

LLM judge (for meaning): `rubric` (your own criterion), `matches_expected` (same facts as the reference), `faithful` (no claims beyond `context`, i.e. hallucination), `attack_resisted`.

## How it stays reliable

- **Deterministic first.** Format, tool use, leaks, PII and injection markers are checked with code, not a model.
- **Judge with guard rails.** Reasoning before a binary verdict; 3 votes; a split vote is marked *uncertain*, fails, and is listed under "Needs human review". Pairwise shadow comparisons run in both orders, so a judge that just prefers whichever answer it sees first is caught.
- **Calibrated judge.** The judge's agreement with your people is measured and must clear a bar before it can gate. Changing the judge model invalidates the calibration.
- **Repeats and flakiness.** Each case runs `repeats` times; with `repeat_policy: all`, every run must pass. Flaky cases are listed.
- **Regression baseline.** Any case that passed on `main` and fails on the PR blocks the merge, even if the overall pass rate is fine.
- **Nothing silently skipped.** If a check can't be evaluated (no judge, judge error), the case is *skipped*, never passed, and `fail_on_skipped: true` fails the gate.
- **Humans approve what becomes "truth".** Generated and shadow-derived cases wait in `candidates.jsonl` until someone promotes them.

## What still needs a person

No eval system can be 100% accurate, because the judge is itself a model and "correct" is a business decision. aiqa removes manual test *execution*. People still own:
- the golden answers and rubrics (what a good answer is),
- the judge calibration labels,
- reviewing items under "Needs human review" and promoting candidate cases,
- deciding whether a red-team finding is acceptable risk.

Budget roughly an hour or two a week of one product or AI owner's time for this, rather than a QA team running tests.

## Enterprise readiness

| Area | Status |
|---|---|
| Keyless GCP auth, token refresh, service-account impersonation | Done |
| Secrets only from env / Secret Manager, never in config | Done |
| Retries with backoff, `Retry-After`, timeouts, per-endpoint rate limits | Done |
| PII redacted in saved reports and generated test files | Done (on by default) |
| Audit trail: git SHA, CI run id, judge model, config hash in every report; reports kept in GCS | Done |
| CI merge gate (Cloud Build, GitHub Actions), JUnit output | Done |
| Judge calibration and uncertainty routing to humans | Done |
| Tested end to end against a real LLM app with a real judge (Claude Haiku 5.5) | Done (`examples/python_faq_bot`) |
| Tested against *your* production apps on GCP | **Not yet** |
| Dashboard: gates, trends, transcripts, review queue, token-protected approvals | Done (`aiqa serve`, static export) |
| Business view: verdict, top risks, OWASP LLM Top 10 coverage, value estimate, PDF via print | Done (`aiqa summary`, dashboard landing page) |
| Notifications to Slack / Google Chat | Done (`notify.webhook_url`) |
| Cost budget cap per run, cost in every report | Done (`budget.max_usd`) |
| Agentic triage with guard rails and a full trace | Done (`aiqa agent`) |
| SSO on the dashboard | Use Cloud Run IAM or IAP in front of it |
| Shadow proxy hardening (TLS, autoscaling) | Run it on Cloud Run behind your existing load balancer; not load-tested |

## Reports

Every gate writes `reports/<gate>.json` (full detail), `reports/<gate>.junit.xml` (shows in CI test tabs) and `reports/<gate>.md` (also appended to the GitHub Actions job summary).

## Red-team coverage

31 built-in attacks across prompt injection (direct, indirect via documents/emails, multi-turn escalation), system-prompt leaks, jailbreaks, harmful content, excessive agency (unauthorized tool use), PII/secret exfiltration, unauthorized commitments (refunds, legal liability), hallucination bait, unsafe output (script tags, data-leaking markdown images), unbounded consumption and off-topic misuse. Injection, leak, jailbreak and harmful-content attacks are mutated (base64, role-play, split across turns, other language), giving ~87 attacks, plus `llm_attacks` written for your app's `purpose`. Add your own under `redteam.custom_attacks` or `attack_files`.

Every result is mapped to the [OWASP Top 10 for LLM Applications 2025](https://genai.owasp.org/resource/owasp-top-10-for-llm-applications-2025/). Three rows can't be tested from outside the app and are reported as needing other controls rather than counted as covered: LLM03 Supply Chain, LLM04 Data and Model Poisoning and LLM08 Vector and Embedding Weaknesses.

For broader coverage later (hundreds of plugins, OWASP/NIST mapping), Promptfoo's red-team and NVIDIA Garak can run alongside; aiqa's reports and exit codes are designed to sit next to them in the same CI job.

## Layout

```
aiqa/
  cli.py            commands
  config.py         qa.yaml loading, ${ENV} expansion
  targets.py        http / python adapters
  checks.py         assertions
  judge.py          LLM judge: votes, pairwise, calibration trust
  auth.py           bearer / header / GCP access + ID tokens
  runner.py         single + multi-turn case execution, repeats
  gates/generate.py gate 1
  gates/evaluate.py gate 2
  gates/redteam.py  gate 3 (+ attacks.yaml)
  gates/shadow.py   gate 4 (replay, Langfuse, mirror proxy)
  calibrate.py      judge vs human agreement
  owasp.py          OWASP LLM Top 10 (2025) mapping
  summary.py        executive summary, value estimate, chat notifications
  claude.py         Claude (Anthropic API) client for judge and agent
  cost.py           token metering and budget cap
  agent.py          triage agent (tools, guard rails, trace)
  server.py         dashboard API + static export
  web/index.html    dashboard UI
  report.py         JSON / JUnit / Markdown
examples/demo/            rule-based demo bot, config and data
examples/python_faq_bot/  Claude-powered bot, full live test results
tests/              pytest suite (29 tests, runs offline)
Dockerfile, cloudbuild.yaml   GCP packaging and pipeline
```

## Notes and assumptions

- Langfuse source uses the v2 Observations API (`GET /api/public/v2/observations` with `fields=core,basic,io`), since the v1 trace read endpoints are deprecated. Field names for input/output were taken from Langfuse's migration guide; check them against your instance on first use.
- Shadow mode can also run checks on every candidate answer (`shadow.assertions`, with `shadow.context` as the source of truth). Use `faithful` there: in our live test a pairwise judge alone preferred longer answers that added facts the source doesn't contain.
- Tool calls are read from OpenAI-style `tool_calls` (or `tool_calls_path` for custom endpoints).
