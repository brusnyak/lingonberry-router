# Studio Handoff: Make Lingonberry Router Reliable & Senior-Dev Ready (7 Dec 2026)

Read [VISION.md](./VISION.md), then "Build plan v3" in [DELIVERY.md](./DELIVERY.md).
Superseded historical proposals and old specs live in [archive/](./archive/). This file is the active engineering roadmap and local continuation handoff.

## Product Contract (Locked 7 Dec 2026)

### Provider key refresh (14 Dec 2026, implementation contract)

Problem/user/evidence: rotating fnox/environment keys leaves provider settings
and worker stores stale; only cooldown reset exists. Implement `keys refresh
[--dry-run]` and authenticated `POST /api/keys/refresh`. Match existing Keychain
labels/slot suffixes and worker fields to configured sources; use a provider
fallback only when a single source exists. Missing/ambiguous sources remain
unchanged. Never output values, prefixes or hashes. Compare SHA-256 in memory,
skip unchanged slots, back up overwritten files and replace via same-directory
0600 temp files and rename. Reset key cooldowns after success, never in dry-run.
Acceptance: fake-value tempdir tests for redaction, atomic replacement, backups,
unchanged files; full core cargo test. No live credential changes, commits/pushes.

Implemented: shared refresh service, CLI and authenticated HTTP aliases; fnox
profiles/config and process/global env sources; provider/account-safe matching;
Keychain OS updates, Linux fallback and metadata backups, external JSON/env/YAML
updates. Text values round-trip without shell expansion. CLI reaches the running
daemon through authenticated reset routes; missing owner auth is an error when
a daemon is online. Dry-run has no writes or cooldown resets.

Validation: `cargo test --manifest-path core/Cargo.toml --test keys_refresh`
passes both isolated CLI/HTTP tests using fake fnox/environment/store values.
Focused library commands with filters `keys_refresh`, `secret_file::tests`,
`keychain::tests::linux_fallback`, `mutating_routes_require_bearer_token`, and
`proxy_token_cannot_reach_owner_routes` pass (5, 6, 1, 1, 1 tests respectively).
`git diff --check` passes. No live credentials were refreshed.

Open: full `cargo test --manifest-path core/Cargo.toml` finished with 270 passed,
3 failed, 2 ignored (exit 101), blocked by the same
three existing nested Seatbelt failures documented below:
`mcp_fanout_and_run_honor_explicit_worker_and_model_or_reject`,
`read_only_profile_blocks_writes_in_the_worktree`,
`seatbelt_profile_parses_and_denies_fake_credential_reads`.
The requested outside-sandbox rerun was rejected with `approval request failed`.
Ticket creation also failed on the vault's `.ticket.lock` write, and escalation
returned `approval request failed`; no ticket was created. Exact blocked command:
`/Users/yegor/.claude/scripts/ticket open --title 'Lingonberry keys refresh with atomic backups and redacted dry-run' --agent codex --model gpt-6 --scope 'core keys refresh CLI and HTTP; fake-value tests; docs; no live credential mutation, commit or push' --area lingonberry`.
Completion remains partial until the full suite and required ticket log can run
with the necessary host/vault permissions. No tests were skipped to claim green.

1. **CLI-First Control Plane (`lingonberry` / `lingonberry-core`):** Owns 100% of setup, MCP/hook wiring, Keychain/key slots, context hygiene (`check`), asset lookup (`brief` / `skills` / `prompts`), gated execution (`run` / `fanout`), and debugging (`doctor` / `inspect` / `kill`).
2. **Menu Bar (`LingonberryBar`) = Pure Oversight + Minimal Analytics:** Oversees live orchestration (`Caller -> Router -> Worker`), session state & execution (gate verdict, worktree diff, kill/apply), **full selection & load** (**skill, command, hook, loop, prompt** — what was matched, loaded/read, used, or abstained), and minimal analytics (24h worker pass rate, selection funnel, key headroom). Setup wizards, Kiro specs, overnight tickets, and Hermes proposal clutter are out of scope.
3. **Parent Objective (GitHub Issue #16):** Dry-run `lb_plan` task compiler remains the structural target once the core selection, MCP adoption, and delegation loops below pass their gates. No dispatch from plans (`lb_run` and `lb_fanout` stay separate).

---

## State (7 Dec 2026, branch `agent/studio-compile`, committed; installed on the owner's Mac)

### Rust reliability telemetry investigation (14 Dec 2026, local worktree)

Problem/user/evidence: routed workers report paid approval, timeout and sandbox
failures in 24h telemetry. Scope: Rust core and focused regressions; no UI,
scripts, credentials or installed-runtime changes. Acceptance: regressions fail
before each fix and pass after; `cargo test --manifest-path core/Cargo.toml --lib`.

Confirmed fixes: NIM previously waited the entire initial CLI window before its
first stall check, and read-only stalls were excluded from one-shot failover.
It now checks at the shorter CLI/stall window and retries only unpinned read-only
stalls without an isolated or held worktree. Seatbelt profile setup discarded
filesystem errors through `Option`; it now returns the failing path and cause.
The two NIM regressions and sandbox path regression failed before these fixes and
passed afterward. An additional configured-default dispatch test covers the exact
OpenRouter model `nvidia/nemotron-3.5-super-vl:free`, already supported as free by
the existing classifier and registry tests; no billing behavior change was needed.

Open: code alone cannot attribute the historical OpenRouter approval failures or
Google runtime denial to a particular deployed model/path. Current
`execution_timeout` is emitted when a run expires waiting for a worker slot;
the NIM stall fix does not establish the cause of the historical timeout count.
Baseline library gate: 254 passed, 3 failed, 2 ignored. The three failures require
`sandbox-exec` and fail under the outer sandbox. Host test permission was rejected
with `approval request failed`. Final required library gate: 258 passed, 3 failed,
2 ignored (exit 101); all four new tests pass, with the same three baseline
failures: `mcp_fanout_and_run_honor_explicit_worker_and_model_or_reject`,
`read_only_profile_blocks_writes_in_the_worktree`, and
`seatbelt_profile_parses_and_denies_fake_credential_reads`. `git diff --check`
passes. Partial: rerun `cargo test --manifest-path core/Cargo.toml --lib` with host
sandbox permissions to satisfy the gate; no tests were skipped to claim success.
Owning ticket: `T-20261205-39`. No deployment or installed binary update.

### Progress-aware execution deadline (14 Dec 2026, local worktree)

Problem/user/evidence: active routed workers were killed at the initial CLI window,
losing recoverable work. Scope: replace the fixed wall with a pure tested activity
watchdog, forward fanout hard caps, preserve stalled/capped worktrees and patches,
and align CLI/graph waits. Acceptance: deadline boundary tests, MCP schema and
propagation tests, real worker progress/stall/cap regression, Rust build/test gate.

Execution deadlines are progress-aware: `cli_timeout_s` remains the initial window;
recent worker log output or `last_activity_at` extends the check by `stall_timeout_s`
(default 120s), bounded by a 3600s total cap. Callers may set `execution_timeout_s`
(5..3600) as a hard cap, including verification; `lb_fanout` forwards it to every
branch. Stalled or capped runs stop as blocked with `needs_approval`, retain their
worktree (even with no diff), and save a partial binary patch under
`~/.lingonberry/patches/`; errors distinguish `execution_stall` from `execution_cap`.
They are held for review rather than automatically retried. NIM starts checking
inactivity after `min(cli_timeout_s, stall_timeout_s)`, retaining the hard cap and
activity extensions. An unpinned read-only NIM `execution_stall` without a worktree
or held recovery state may fail over once under the existing paid-approval policy.
Write runs and held worktrees are never replayed on a stall. CLI and graph waits
allow the watchdog budget and bounded cleanup. Seatbelt profile setup failures
report the failing work-directory or profile path and filesystem error; runtime
denials retain the worker's stderr.

Validation: `cargo build --locked --manifest-path core/Cargo.toml` passed.
`cargo test --locked --manifest-path core/Cargo.toml --lib -- --skip mcp_fanout_and_run_honor_explicit_worker_and_model_or_reject --skip read_only_profile_blocks_writes_in_the_worktree --skip seatbelt_profile_parses_and_denies_fake_credential_reads --skip openrouter_proxy_gates_the_requested_model`
passed (246 passed, 2 ignored, 4 filtered). The unrestricted suite encountered three
macOS sandbox launch failures; the OpenRouter proxy test stalled and the suite was
interrupted. The real worker regression is explicitly ignored in ordinary runs;
it could not launch `sandbox-exec` inside the outer sandbox. Run on the host with
`cargo test --locked --manifest-path core/Cargo.toml --lib execution_watchdog -- --ignored --nocapture`.
Automatic approval review rejected the host-permission test and required ticket
creation; no alternative route was attempted. Close-out is partial until the host
regression and ticket logging can run. Required ticket command:
`/Users/yegor/.claude/scripts/ticket open --title 'Progress-aware execution deadline and partial-work recovery' --agent codex --model GPT-6 --scope lingonberry-router`.
No deployment or installed binary update was performed.

### Submission reliability (14 Dec 2026, local worktree)

Problem/user/evidence: CLI and MCP callers can mask a failing gate with a final
output-filter pipeline, name base files absent from HEAD worktrees, or lose worker
cooldowns between one-shot CLI processes. Scope: a shared submission gate validator,
a warning step for named dirty/untracked paths in write worktree runs, and SQLite
worker cooldown persistence loaded on registry refresh. Acceptance: focused unit
regressions (temporary Git repo and in-memory SQLite), Rust test/build gate, doc sync.
Implemented all three: shared gate rejection before worker launch, persisted warning
steps plus compact `warnings` and CLI stderr, and SQLite cooldown upsert/reload/expiry.
Validation:
- `cargo test --locked --manifest-path core/Cargo.toml --lib -- --test-threads=1
  --skip openrouter_proxy_gates_the_requested_model
  --skip mcp_fanout_and_run_honor_explicit_worker_and_model_or_reject
  --skip read_only_profile_blocks_writes_in_the_worktree
  --skip seatbelt_profile_parses_and_denies_fake_credential_reads`: 253 passed,
  2 ignored, 4 filtered, including all seven new regressions.
- `cargo test --locked --manifest-path core/Cargo.toml --bin lingonberry-core`:
  3 passed. `cargo build --locked --manifest-path core/Cargo.toml` and
  `git diff --check` passed.
- Initial unfiltered serial library run: 250 passed, 3 failed, 2 ignored. Failures
  were the three excluded macOS worker/Seatbelt tests (`sandbox_apply: Operation
  not permitted`, writable sandbox cannot write, profile cannot parse). The slow
  proxy test passed there. Unsandboxed MCP regression retry was rejected by
  automatic approval review (`approval request failed`); no alternate retry.
- Isolated built CLI checks: `run 'Check status' --gate 'false | tail -6' --read-only`
  exits 1 with the masking error and pipefail remedy. Separate `discover` and
  `route 'Summarize status' --read-only` processes honored SQLite cooldown rows
  and removed an expired row. All state was in temporary LINGONBERRY_HOME dirs.
  CLI write-run stderr emitted the named-file/HEAD warning; successful worker
  completion was unavailable (first fixture lacked HEAD; committed fixture then
  reached a Codex app-server sandbox denial). No further attempts on this path.
- Synced AGENTS.md, WORKFLOW.md and ARCHITECTURE_STATE.md. No install or push.
Open: host sandbox verification and required ticket logging/close-out remain blocked.
Ticket creation blocked by automatic approval review (`approval request failed`):
`/Users/yegor/.claude/scripts/ticket open --title 'Lingonberry gate validation, dirty prompt warnings and persistent cooldowns' --agent codex --model gpt-6 --scope 'Three reliability fixes in core with tests and documentation sync' --area Lingonberry`.

### Runtime worker reliability (14 Dec 2026, local worktree)

- Problem/user/evidence: routed callers could stop on transient provider failures, and status
  reported workers healthy despite repeated infrastructure failures. Runtime completion had no
  failover path; health only checked key cooldowns. Reused the wt-46896f4e cooldown draft.
- Scope: retry a non-pinned run once on the next eligible worker after `upstream_400_tool_schema`,
  `provider_400`, `provider_502`, `rate_limited_429`, `key_cooling`, or `execution_timeout`.
  Preserve paid approval and run options; the replacement records `failover_from` and is pinned
  to prevent another retry. Original run retains its failure and links the replacement in steps.
  CLI/MCP, graph and overnight completion paths wait for and return the replacement result.
  Fallback eligibility preserves model compatibility, key policy and required capabilities;
  CLI waits allow both attempts and bounded cleanup.
- Three consecutive infrastructure failures cool a worker for 600 seconds. Other outcomes reset
  the streak. Selection excludes cooling workers and snapshots report them unhealthy. Cooldowns
  survive registry refresh, expire automatically, and persist in SQLite across daemon restarts and one-shot CLI calls.
- Compact MCP snapshots omit discovered host jobs; full snapshots retain them.
- Acceptance: unit tests cover six failure classes, pinning, one retry, paid approval, cooldown
  threshold/reset/expiry/selection/health, and a <10 KB compact snapshot with 300 host jobs.
- Validation: the unfiltered serial Rust run passed 242 tests, failed three sandbox execution
  tests, and ignored one Keychain test. An unsandboxed retry was rejected (`approval request failed`).
  Final validation: `cargo test --locked --manifest-path core/Cargo.toml --lib -- --test-threads=1
  --skip openrouter_proxy_gates_the_requested_model
  --skip mcp_fanout_and_run_honor_explicit_worker_and_model_or_reject
  --skip read_only_profile_blocks_writes_in_the_worktree
  --skip seatbelt_profile_parses_and_denies_fake_credential_reads` passed 243 tests, ignored one,
  filtered four. The extra filtered test passed in the full run and waits on empty key pools.
  This includes the six failure classes, real queued timeout/replacement completion, paid/model
  eligibility, cooldown/reset/expiry/health, and compact/full snapshots with 300 discovered jobs.
  `cargo build --locked --manifest-path core/Cargo.toml`, the built CLI `--help`, and
  `git diff --check` passed. No installation, commit, push or deployment performed.
  Router-delegated review timed out; independent read-only review found completion/eligibility
  gaps, which were fixed and re-reviewed without further findings.
- Ticket creation was blocked: approval request failed for
  `~/.claude/scripts/ticket open --title 'Lingonberry runtime failover, worker cooldown and compact status'
  --agent codex --model gpt-6 --scope 'core/src/registry.rs, core/src/server.rs, core/src/mcp.rs and required behavior documentation; reuse wt-46896f4e draft; gate cargo test'
  --parent T-20261205-39 --area Lingonberry`.

### Failure classification repair (13 Dec 2026, local worktree)

- Expanded shared provider error parsing so HTTP/status/code, bad gateway, and rate-limit
  failures win over incidental sandbox write denials; generic HTTP 400 is `provider_400`.
- Finalization records `failed` / `worker_refused` for short refusals near the output's
  ends only with no passing gate and a confirmed empty Git diff (including untracked and
  committed edits). Long analysis, real changes, and unknown diff inspection keep normal states.
- Verification: `cargo test --locked --manifest-path core/Cargo.toml server::tests::`
  passed (43 tests at that point); all five new regression tests passed, including the final
  refusal refinements in `cargo test --locked --manifest-path core/Cargo.toml worker_`.
  `cargo build --locked --manifest-path core/Cargo.toml` and `git diff --check` passed.
- `bash scripts/check.sh` passed the 10 installer tests, then stopped at Rust library tests:
  207 passed, 2 failed, 1 ignored. Failures: `sandbox::tests::read_only_profile_blocks_writes_in_the_worktree`
  (writable sandbox could not write) and `mcp::tests::mcp_fanout_and_run_honor_explicit_worker_and_model_or_reject`
  (`sandbox-exec: sandbox_apply: Operation not permitted`). Remaining check.sh stages were not run.
  Full log: `/private/tmp/lingonberry-failure-classification-check.log`.
- Open: automatic approval rejected the unsandboxed retry command
  `cargo test --locked --manifest-path core/Cargo.toml worker_` and required local ticket
  creation; no ticket was created or closed. Close-out is partial until those permissions
  are available. No installation or deployment performed.

Built, tested with `cargo test`, and installed on the owner's Mac:
- `smart_select` (opt-in, `core/src/smart.rs`): word search + NIM embeddings shortlist. Gate runs
  first on its own 2 s deadline; a slow/erroring gate never kills the pick. The pick runs on the
  word-search shortlist within the remaining 4 s budget, so a slow NIM call no longer produces
  "model step over 4s".
- `lingonberry-core do "<task>"`: worker `pi:nim`, worktree, `test` gate, playbook. The destructive
  guard judges the task only; the playbook is appended after policy checks.
- Configured `.off` roots are indexed; translated docs and `backups/` are not (catalog ~1,330).
- Fixed: runs marked `stall_dead_pid` while their gate was still running.
- Berry theme for the menu bar and terminal `brief`. Neither has been checked on screen.

### Measured selection (`evals/real_cases.json`, release build)
| | Top-3 | Unseen phrasings | False alarms | Latency |
|---|---|---|---|---|
| Before | 21/28 | 9/18 | 4/16 | 0.4 s |
| `smart_select` | 26/28 | 12/18 | 5/16 | p50 1.6 s, p95 4.2 s |
| Target | >= 26/28 | report only | <= 3/16 | |

- Research scripts reached 15/18 unseen; the Rust version has not matched that. Cause not found.
- Skill bodies added nothing over descriptions. The NIM reranker changed no count.
- Gate wordings were tried on these same cases, so false-alarm numbers are optimistic.
- `evals/llm_pick_eval.py` records the earlier lexical-shortlist experiment only.

## Done 8–11 Dec (committed on `agent/studio-compile`)
- `smart_select` restructure: gate on its own 2 s deadline, pick runs afterward on the word-search
  shortlist — a slow NIM call no longer produces "model step over 4s" (fixes the top "Fix this first"
  item).
- SQLite: `busy_timeout = 5000` on every store connection so CLI vs daemon writes serialize instead
  of hitting SQLITE_BUSY. Added `concurrent_writes_to_same_db_are_serialized_without_busy_errors`
  stress test (8 threads × 25 inserts).
- Default `test` gate returns `not_run` on a clean worktree instead of running `vitest`/`npm test`
  without `node_modules` (fixes t03's fresh-worktree breakage).
- `cargo test --locked`: 175 passed, 0 failed. `fts_eval.py`: GATE PASS (32/32 Top-1, 32/32 Top-3,
  0 false positives, 1499 B max).
- Capability-based routing (Slice B): hard capability filter + cost-tier ceiling + capability-dominant
  scoring driven by `~/.lingonberry/capabilities.json` (worker capabilities, cost tiers, per-task
  `task_policy`, `cost_ceiling`). `/capabilities` admin endpoint.
- Graph orchestration (Slice B): `GraphBuilder` with conditional edges, retry cycles, human
  checkpoints, nested graphs; `/api/graphs/*` endpoints; MCP graph tools. Verified e2e roundtrip.
- `lingonberry-core do`: `pi:nim` worker, worktree, `test` gate, playbook; destructive guard judges
  the task only. `t03`/`t09` acceptance (npm test in mixed Cargo+NPM worktree, smart.rs pure-helper
  tests) now pass.
- Small-talk abstention: `brief` does not select/send on pure chatter. Fallback reason carried on
  receipts. Skill/command name dedup so three brief hits are three distinct choices.
- `library.rs`: `refresh_skill_catalog_if_stale` async; embeds newly indexed assets within a bounded
  2 s NIM timeout on the brief path; re-refresh does not duplicate embeddings.
- `smart.rs`: gate/pick split with separate deadlines (gate 2 s, pick remaining 4 s); embed-1b;
  `traced`/`unique_names`/name-fused RRF.
- Berry theme for CLI brief + menu bar; `style.rs` fallback-reason rendering; `cli_style.rs` tests.
- Release build installed into `/Applications/Lingonberry Router.app/Contents/MacOS/lingonberry-core`.
- Adoption eval (`evals/adoption_eval.py`): claude 1.00/0.00 (gate ✅), opencode 1.00/0.00
  (partial, model-timeout-limited); omp/codex 0.00 due to provider credential resolution in throwaway
  HOME (env limitation, not router).

## OpenRouter model-tier fix (13 Dec 2026)

Problem/user/evidence: router callers selecting free OpenRouter models can be blocked because
key-pool tiers come from provider metadata while discovery and the proxy duplicate suffix checks.
Scope: one shared model-tier classifier across discovery, registry, readiness, key metadata and
proxy/dispatch policy. `:free` suffix and exact `openrouter/free` are free; paid or unknown models
require approval regardless of tier overrides. Other providers retain their existing policy.
Acceptance: regression tests cover pool creation/refresh, worker discovery, model compatibility,
proxy approval (header, listed model and route prefix) and explicit/automatic dispatch overrides.
Verification: `cargo test --locked --manifest-path core/Cargo.toml openrouter_ -- --test-threads=1`
passed all 7 regressions; `cargo build --locked --manifest-path core/Cargo.toml` passed.
`gitleaks detect --source . --redact --no-banner` and `gitleaks dir --redact --no-banner core/src`
found no leaks. The full `cargo test --locked --manifest-path core/Cargo.toml` run recorded
180 passed, 2 failed, 1 ignored: `mcp_fanout_and_run_honor_explicit_worker_and_model_or_reject`
and `read_only_profile_blocks_writes_in_the_worktree` fail under nested sandbox-exec restrictions.
An unsandboxed suite approval request was rejected; no alternative retry was attempted.
Open: rerun the full suite with sandbox-exec permitted; this worktree has not been installed.
Ticket creation is blocked by vault filesystem permissions (approval request rejected).
Required command (outside this workspace’s write permissions):
`~/.claude/scripts/ticket open --title 'Fix OpenRouter per-model free tier classification' --agent codex --model GPT-6 --area lingonberry`
Close-out remains partial until the owning ticket can be created/logged.

## Next (in order)
1. Slice A proof phase: five real gated tasks through `lb_run`/`lb_fanout` (observation→dream→validate→index→capacity→value-first surfaces done; proof pending). t03/t09 acceptance now passes; end-to-end `do` gated behind NIM/model network creds.
2. False alarms <= 3/16: owner to rule on labels. Unseen gap 12-13/18 vs 15/18 still open.
3. `brief --hook` prints nothing on empty stdin — expected (silent on abstain), not a bug. Needs owner's yes to enable the hook.
4. Workers can leave `__pycache__` that gets applied when the repo does not ignore it.
5. Check dark mode and the "Show test runs" checkbox on screen. Then `lb_plan` (issue #16).

## Slice A — completed through phase 6 (skill dreaming, minimization, value-first adoption)
| Phase | Status | Evidence |
|---|---|---|
| Observe | ✅ | `router.db`: 636 suggested / 4 read / 1 used (0.6%); top patterns: security_audit→ultra (89), research_plan→ultra (64), debug_fix→ultra (51) |
| Dream | ✅ | 5 skill definitions synthesized from observed patterns (security-audit, research-plan, debug-fix, research-plan-vl, security-vl-audit) |
| Index | ✅ | Catalog 1328 → 1332 (+4 dreamed); `security-audit` ranks #1 for "security audit" (18.6), `research-plan` #1 for "research plan" (19.8) |
| Validate | ✅ | Holdout: trigger rate 4/5=0.8 ✓ (≥0.8 gate), false-call 3/5=0.6 ✗ (needs minimization) |
| Capacity test | ✅ | N=10 knee: precision@1=1.000, false-call=0.000; both gates met at N=10 (`evals/capacity_test_results.json`) |
| Value-first surfaces | ✅ | MCP `instructions` field added to `/Users/yegor/.lingonberry/mcp.json`; Agent Skills package at `~/.agents/skills/lingonberry-router` references `lb_brief/lb_run/lb_fanout` |

**Capacity knee: N=10** confirmed — operational cap for the curated skill set. No per-agent hooks enforced; value-first only, hooks opt-in fallback (`delegation_mode` default `advise`/`off`).

Resolved since 7 Dec:
- Model step hitting the 4 s limit (now gate/pick split with separate deadlines).
- Default `test` gate breaking in fresh worktrees (`vitest: command not found`).

Owner's wishes: send the whole message to the router rather than a paraphrase; use the router by
default (`lb_brief`, `do`, read-only review runs) and keep working without waiting idly.

## Ten `do` write tasks (7 Dec, `~/ai-context/handoff-artifacts/2026-12-07/lb-do10/`)
- 8 passed and applied. 2 (t03, t09) did not apply: an earlier uncommitted task touched the same file.
- Review still found defects in passing work: t02 had an unbounded embed on the `brief` path (bounded
  to 2 s), t03 broke the default gate in fresh worktrees (`vitest: command not found`, reverted).
- Open: the default `test` gate runs only `cargo test` here; worktrees have no `node_modules`.
- `swift test` unverified (no XCTest locally). Sandboxed workers cannot run `swift build`.
- Real catalog, one run each: top-3 24/28 old and new; false alarms 4/16 old, 6/16 new; worst 4.4 s.
  The model step hits its 4 s limit often enough that single runs are not comparable. Fix this first.
- Whole message vs split (3 messages): splitting did not help; fragments abstained or added noise.

## Ideal state (proposed 7 Dec 2026; targets, not measured unless said)
Reliable means an agent uses it unprompted because it saves work.
1. Adoption: >= 0.8 trigger, <= 0.1 false (`evals/adoption_eval.py`), no enforcement.
   Observed: one Claude Code session did a UI redesign without calling `lb_brief`; when asked, it
   returned `impeccable`, `unslop`, `frontend-design`, and `impeccable` changed the result.
2. Selection arrives without a decision: a prompt-submit `brief --hook` that is silent on abstain.
   Needs the owner's yes (new hook) and false alarms <= 3/16 first (now 5/16).
3. `do`: >= 9/10 real write tasks pass, and the gate covers the language that changed.
4. Every number on screen says what it counts and over which window.

## Working rules
- Studio has no cargo or Swift: it pushes a branch and opens a PR; CI is its compiler. Never `main`.
- `real_catalog_eval.py` and client adoption can only be measured on the owner's Mac.
- When blocked: do not reroute to the same effect; report it, propose a narrower rule, keep working.
- The repo is public: no push, release or merge without the owner's yes.
- `swift test` needs Xcode (CI covers it). Never tune on holdout cases.

Worktree dependency reuse: prepare Node links at root through depth 3 and root `.venv`; gate processes reuse the base Cargo target and Python environment. Review/apply explicitly exclude dependency paths. Regression coverage exercises nested links, depth limits, forced staging, apply, and gate environment. Validation: `cargo test --locked --manifest-path core/Cargo.toml harness::` passes all 20 tests; `cargo build --locked --manifest-path core/Cargo.toml` passes; `cargo test --locked --manifest-path core/Cargo.toml --test selection_egress --test skills_lint` passes all 3 tests; `git diff --check` passes. `bash scripts/check.sh` passed the 10 installer tests, then stopped at Rust tests (204 passed, 2 failed, 1 ignored): `mcp_fanout_and_run_honor_explicit_worker_and_model_or_reject` and `read_only_profile_blocks_writes_in_the_worktree` hit nested `sandbox-exec: Operation not permitted`. Continuing the remaining Rust targets found the same restriction in `mcp_fanout_honors_explicit_worker_model_and_rejects_incompatible_model`; the other reached targets passed. No WAL lock timeout occurred. Swift, eval and web stages of the full script were not reached. Unsandboxed `cargo test --locked --manifest-path core/Cargo.toml` approval was rejected (`approval request failed`). Close-out is partial: vault ticket creation also failed on `.ticket.lock` permissions, and its approval request was rejected. Pending exact ticket command:

```sh
/Users/yegor/.claude/scripts/ticket open --title 'Lingonberry worktree gate dependency reuse' --agent codex --model gpt-6 --scope 'Spec: isolated gates reuse base Node dependencies through depth 3, Cargo target and Python venv; dependency links excluded from patches. Acceptance: regression tests, Rust tests and build, docs sync.' --area lingonberry
```
