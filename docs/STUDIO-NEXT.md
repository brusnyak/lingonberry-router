# Router: current state and next steps (15 Dec 2026)

The one place for "where are we": state, what is open, what to do next. Read [VISION.md](./VISION.md)
for why, [DELIVERY.md](./DELIVERY.md) for who does what, [../README.md](../README.md) for how to use it.
Older proposals live in [archive/](./archive/); deleted plans are in git history. Rule for every repo:
`~/ai-context/rules/docs-structure.md`.

## State

- 15 Dec: shared worker reliability is implemented locally on `fix/router-reliability-2026-12-13`
  (base `c69781b`, working changes). The installed app remains `f209a3b`; no public push
  or live installation was performed. The final candidate is staged under
  `/private/tmp/lb-final-candidate.bYTim6/Lingonberry Router.app` (ad-hoc signing).
- Real acceptance: Google 20/20 mixed tasks passed; NIM 20/20 passed after exposing
  the actual gate to workers. Groq stopped after two failures in each bounded matrix;
  the final sample had two 60-second caps, with its write worktree and patch retained.
  The aggregate provider matrix therefore remains FAIL; skipped tasks are not passes.
- Fresh Claude + packaged skill validation passed discovery: 7/8 positives, 0/4 false
  triggers. This measures tool discovery, not accepted dispatch or parent use.
- Real Codex through the signed candidate completed 11 tasks (including writes and
  fanout), then the host-load guard blocked two submissions; 7 tasks were skipped.
  This sample is FAIL, with `load_throttled` preserved rather than bypassed.
- Linux aarch64 with working Bubblewrap now passes the core test suite after fixing
  file credential masking. Real-catalog release selection remains FAIL (23/28
  validation, 10/18 holdout, 0/16 false suggestions). Keep promotion held.

- The installed app is core 0.1.1 at `f209a3b`. This branch carries the in-progress reliability
  changes. External release and installation were held while acceptance checks remained open.
- The earlier 14 Dec staged arm64 candidate is
  `/private/tmp/lb-reliability-stage.u4ybr0/Lingonberry Router.app`. Its build manifest records
  `f209a3b` and `dirty: true`. The bundled executable SHA-256 is
  `257225670403814749d7e903aff0db449cc8210b7b26346468c261c169156f9c`.
  `codesign --verify --deep --strict` passed. The bundle was signed ad-hoc.

## Reliability update spec

### Worker-independent completion — 15 Dec scope

Problem/user: coding-agent callers need the same truthful outcome and recovery contract
for any configured CLI or OpenAI-compatible provider, without a growing set of provider
exceptions. Existing evidence is the audit below and the silent parallel worker runs.
The owner requested implementation and simplification, not another feature layer.

Acceptance for this change:
- Automatic fallback can use an eligible local/custom CLI as well as a keyed provider;
  pins, model constraints, read/write capability and paid approval still apply.
- Safe read-only stall recovery uses the same rule for every worker. Writes and held
  work are never replayed after a stall; every caller follows the replacement result.
- Credential failures suppress only the failing key; schema failures suppress the
  affected worker/model. Suppression survives restart, appears in health, and clears
  after expiry or explicit recovery; healthy sibling keys/models remain eligible.
- A repeatable isolated acceptance runner exercises at least 20 mixed operations,
  multiple CLI adapters and a local compatible HTTP provider, including fanout,
  gate failure, restart/cancellation and durable records. It uses no paid services.
- Existing safety tests pass; real-provider and fresh-client measurements are reported
  separately from deterministic adapter tests. Real selection misses are not hidden
  by changing holdout labels or weakening thresholds.

Keep the existing registry, SQLite and dispatcher; reuse their state instead of adding
another scheduler, model judge, embedding service or dependency. Public installation,
push and deployment remain separate approval steps after concrete release evidence.

The local CLI, FreeHand and other MCP clients need a truthful result for each submitted task.
A write-restricted SQLite probe returned a completed fanout with zero results. Live NIM passed
a short fanout, but run history also records stalls, tool-schema errors and approval blocks.

Scope: durable run admission and completion, deterministic worker eligibility, local selection,
and staging and verification of the macOS update. Existing client entry points and caller-approved
cost and apply policies are part of the compatibility contract.

Acceptance: a storage rejection starts no worker and returns one error per affected branch;
a worker can exit during its gate without the run being marked dead; cancellation and restart
preserve held work; local and MCP callers agree on outcomes; routing avoids known unusable
worker/model/key combinations; the staged app passes the existing suites, real gated smoke
checks and an upgrade/rollback rehearsal. Measure ranked selection on a fresh holdout with local
retrieval as the default. Record each check here before promoting the candidate.

### FreeHand delegation milestone

FreeHand users need one durable result per requested branch and enough evidence to trust it for
another task. The installed bridge returned a completed two-branch batch with an empty result list
and no run rows. The staged HTTP handler returned an explicit error for each rejected branch.

The signed candidate passed FreeHand's native MCP path on real NIM tasks in an isolated daemon,
returned one error per branch on storage rejection, and passed an offline upgrade and restore.
The longer run that reached its cap places the next investigation after worker lease acquisition.
The [product vision](VISION.md#what-lingonberry-owns) defines which parts Lingonberry owns.

The bridge used a writable open for the API token. An existing private token now works with
read-only access. After forwarding a call, the bridge returns `mcp_daemon_response_unknown` on
an unusable reply, preserving the original request's single admission attempt. Offline installs
with custom app and CLI paths can now coexist with the default listener and back up the state
selected by `LINGONBERRY_HOME`.

| Check | Result |
|---|---|
| Fresh FreeHand profile, rebuilt stdio bridge, existing daemon, pinned NIM Super | Two short branches returned in input order with both gates passed and outputs verified in SQLite. Runs `0cf5b610` and `fa19c3fe`. |
| Same client path, longer public source reads | Run `29988a7e` passed in 42.2s. Run `886813be` acquired a lease in under one second and reached the 75s cap without output. Both branches had durable records and distinct outcomes. |
| Prior candidate and FreeHand under Codex's sandbox, forced SQLite insert rejection | Both branches returned `run_storage_unavailable`. Codex's sandbox prevented nested macOS Seatbelt on the real worker calls. |
| `cargo test --locked --offline --manifest-path core/Cargo.toml`, native macOS Seatbelt | 315 passed and 2 ignored, including the stdio lost-reply regression test with a read-only token. |
| `python3 scripts/test_install_app.py -v` | 12 passed, including custom-state backup and preservation of the live listener during an offline rehearsal. |
| Signed bundle rehearsal with `scripts/install_app.sh --no-launch` and isolated paths | Installed the latest candidate, verified its signature and CLI links, checked the SQLite backup, and reinstalled the original app from backup. The live app binary and daemon PID matched their preflight values. |
| Latest signed candidate, fresh FreeHand profile, isolated daemon and native Seatbelt | Both real NIM branches returned ordered results, passed their gates, and had expected output markers (`97a3db1f`, `2a3861b7`). A second batch with rejected SQLite inserts returned two `run_storage_unavailable` errors. |

## Shipped 14 Dec 2026
| Change | Where | Proof |
|---|---|---|
| Public discovery document `GET /.well-known/mcp` (tool catalog, bearer note, no secrets); MCP instructions tell clients to call `lb_brief` first | `core/src/server.rs`, `core/src/mcp.rs` | endpoint test; live `curl` without a token |
| Excluded agents (default `claude`, `cline`) are pin-only: never auto-selected, usable with `worker=<id>` | `core/src/registry.rs` | unit test; Opus run through `lb_fanout` returned OK (run b1849509) |
| `claude` workers get the owner's setup-token from fnox (scoped, never logged) and run with `--no-session-persistence` | `core/src/server.rs` | the Opus run above |
| `keys refresh [--dry-run]` and `POST /api/keys/refresh`: re-sync stored provider settings and worker stores from fnox/env; SHA-256 compare in memory, atomic 0600 writes, backup first, never prints values | `core/src/keys_refresh.rs`, `core/src/secret_file.rs` | 10 unit + integration tests; dry run on the real machine lists only slot names |
| Owner-defined agents in config (`custom_agents`): any CLI agent or script runs through dispatch, no code change | `core/src/config.rs`, `discovery.rs`, `registry.rs`, `server.rs` | registry tests + end-to-end dispatch test (`/bin/echo` stand-in) |
| `provider_add` added to HELP_COMMANDS | `core/src/main.rs` | help test passes |
| OpenCode MCP wiring fixed: correct `mcp.servers.*` shape + `.jsonc` path, self-config applied | `core/src/agents.rs` | `opencode.jsonc` has `lingonberry-router`; self-config applied |
| `deadline_vs_stall` test fixed: `execution_cap` vs `execution_timeout` distinction respected | `tests/delegation_reliability.rs` | test passes |
| OpenCode self-config applied via `self-config --apply` | `~/.config/opencode/opencode.jsonc` | verified: lingonberry-router in mcp.servers |
| FTS eval regression: still 32/32 top-1/top-3, 0 false positives | `evals/fts_eval.py` | PASS |
| AGENTS.md, WORKFLOW.md updated for provider commands and OpenCode wiring | `AGENTS.md`, `WORKFLOW.md` | docs updated |

## Earlier reliability evidence

| Check | Result |
|---|---|
| `cargo test --locked --offline --manifest-path core/Cargo.toml`, native macOS Seatbelt | Passed. Tests cover SQLite branch rejection and receipt rollback, cancelling before obtaining a worker slot, deadlines, held patches, restart, and explicit pins. |
| `python3 scripts/test_install_app.py -v` | 11 passed, including rollback when the new listener passes health but rejects authenticated MCP. This uses isolated installer fixtures. |
| `swift test --disable-sandbox --package-path ui/macos-swift`; `npm test && npm run lint && npm run build` | 11 Swift and 20 web tests passed. Web lint and build passed. |
| Staged binary, actual NIM Super over authenticated MCP HTTP and `run --submit` | Five of five verified outputs and gates. Runs `3ae29986`, `5366e4af`, `f53186d2`, `f5f856e0`, `df1429ac`. Invalid-worker fanout returned both errors. |
| Pi `mcp list --json`, fresh profile, staged binary | Connected through stdio and discovered all five tools. |
| Pi fresh-session adoption sample, direct MCP exposure with the same NIM Super | Neither of two positive prompts called `lb_brief`; one timed out. Neither of the two negatives called it. One explicit prompt also returned without an observed tool call. |
| `python3 evals/fts_eval.py`; reindexed isolated `real_catalog_eval.py` | Fixture passed 32/32 with 0/12 false suggestions. Real catalog passed its current gate at 27/28 top-three and 0/16 false suggestions. Held-out paraphrases remained 10/18. |
| Cached MiniLM offline experiment on the same rebuilt catalog | Embeddings alone scored 19/28 validation and 8/18 holdout. Rank fusion selected on validation scored 28/28 and 10/18. Default selection remains local FTS. |
| Linux arm64 Colima, `scripts/linux_smoke.sh` | Core built. Full tests remained blocked by nested Bubblewrap mount permission errors. |

## Remaining acceptance checks

### Audit receipt — 15 Dec 2026 (Codex)

Read-only reliability assessment against clean branch `fix/router-reliability-2026-12-13`
at `c69781b`; no runtime code, credentials, installation or deployment changed.

- Installed app manifest still records `f209a3b`, version `0.1.1`. The CLI resolves to
  its bundled core. `GET /health` returned 200; unauthenticated `/api/snapshot` returned
  401; authenticated snapshot and public MCP discovery responded successfully.
- `bash scripts/check.sh` passed on native macOS: 280 Rust unit tests and 35 integration
  tests passed (2 unit tests ignored), 12 installer tests, 11 Swift tests, Swift release
  build, 20 web tests, web lint/build, FTS fixture 32/32 with 0/12 false suggestions,
  and gitleaks. Log: `/private/tmp/lb-audit-check-20261215.log` (temporary).
  The first sandboxed invocation had four Seatbelt-related failures; the native run
  resolved those environment failures. `scripts/check.sh` is tracked as mode 100644,
  so the documented direct invocation needs `bash` or an executable-bit correction.
- `python3 evals/real_catalog_eval.py --release` failed on the existing real catalog:
  validation top-three 23/28, holdout 10/18, false suggestions 0/16. Required rates
  are 90%, 80%, and at most 10% respectively. This reran existing cases; it does not
  replace the fresh independent holdout required below. Review accepted labels and
  catalog drift as well as retrieval before treating every miss as a bad suggestion.
- Real authenticated HTTP MCP `lb_run` on the installed daemon, pinned NIM Super,
  read-only with `git rev-parse --is-inside-work-tree` as its gate, completed as
  `done`, gate passed, output `true`, durable run `edff7180`. This is a transport and
  worker smoke check, not evidence for complex writes or sustained parallel use.
- The pre-smoke 24-hour SQLite window contained 211 attempts, including deliberate
  rejection tests. Groq had 39/39 failed attempts classified `upstream_400_tool_schema`;
  NIM included 12 stalls and 7 hard caps; OpenRouter included 8 `auth_401` failures.
  These mixed diagnostic runs are not a production success-rate estimate. The live
  snapshot nevertheless marked Groq and OpenRouter key slots healthy and reported
  `dispatch_ready: true`; availability indicators need to reflect usable execution.
- Candidate code has persistent worker-level cooldown and failover, but health still
  needs worker/model/key-specific acceptance checks. Historical routing priors remain
  clamped to +/-0.12 (`storage.rs::score_routing_prior`); a short worker-wide cooldown
  alone is not proof of durable exclusion for a broken model or invalid credential.
- `gh run list --limit 4 --json status,conclusion,headSha,name,createdAt` showed the
  latest CI success at `3a9ca74`, not candidate `c69781b`. CI and `scripts/check.sh`
  run the fixture selection eval, not real-catalog release or client adoption gates.
- A separate CLI review launched inside Codex's sandbox emitted a read-only database
  warning and produced no admitted run; it was terminated after exceeding its 120s
  requested budget. The native daemon smoke above succeeded. Do not count this
  sandbox-limited CLI attempt as a provider failure or a completed source review.

Priority remains: reproduce silent parallel execution and complete the existing 20-run
mixed-workload bar (at least 90% done or failed-over-to-done), verify scoped eligibility
and honest health, pass selection/adoption release checks, then rehearse a launched
upgrade and rollback before requesting installation. Existing offline rollback evidence
and the green native suite do not close these live acceptance items. Tracking:
`T-20261205-39`.

### Implementation receipt — 15 Dec 2026

- Shared routing now admits local/custom CLIs without fictitious API-key capacity.
  Both completion and pre-start lease fallback preserve overload, capability, model
  cost and write guards. The secondary selector that could resurrect an exhausted
  worker was removed. Pins remain explicit; model cooldown may be probed by a pin.
- Worker/model schema scopes and key cooldowns reuse the existing SQLite table.
  Auth, ordinary failures and rate-header exhaustion persist; a concurrent failed
  lease cannot shorten an existing cooldown. Key reset clears the durable scope.
  Full and compact snapshots now share one health calculation and honest readiness.
- Every writable adapter receives the actual caller gate in its prompt and receipt;
  the router independently verifies it. This fixed the reproduced NIM newline edit
  failure without weakening the exact-content gate. Process start is recorded as a
  separate step for future silent-worker investigations.
- Removed the duplicate direct-API retry, which could send one provider's model to
  another provider. Removed the text-only maker/checker call, which could not edit
  the worktree and therefore could not repair a failed filesystem gate. Failed gates
  retain their work and report the actual failure instead of spending that extra call.
- Deterministic contract matrix: 26 dispatch records across five built-in CLI adapters,
  a custom command, unknown compatible HTTP providers, MCP fanout, gated/ungated/error
  outcomes and one bounded API replacement. Terminal records/receipts are checked
  through a second SQLite connection. Command: `cargo test --locked --manifest-path
  core/Cargo.toml --test worker_contract`.
- Real runner: `scripts/reliability_smoke.py`, stdlib only. It launches an isolated
  daemon and synthetic Git repo, snapshots the candidate executable/hash, checks
  exact outputs and base-applied edits independently, tests CLI submission and HTTP
  MCP, and stops a worker after two failures. No paid approval or live-state mutation.
  Logs: `/private/tmp/lb-live-matrix.log`, `/private/tmp/lb-live-after-gate.log`.
- The first live matrix reproduced missing trailing newlines on NIM/Groq writes.
  Google passed all 20 tasks. The unchanged second matrix passed all 20 NIM tasks
  after gate feedback. Groq remained at 1/3 before its two-failure stop; its held patch
  is under `/var/folders/nk/xbs466nx1zvfnrsj1f9cmzth0000gn/T/lb-reliability-79bobwrf/`.
- Native macOS full check passed via `./scripts/check.sh`; executable mode fixed.
  Final run: 325 Rust tests passed (289 unit + 36 integration), 2 ignored; 12 installer,
  11 Swift and 20 web tests passed, with fixture evals/builds/lint/gitleaks green.
  Final log: `/private/tmp/lb-final-all-check.log`.
  Native ignored watchdog regression was explicitly run and passed: stalled/capped
  writes keep their worktree and patch; active workers extend within the cap.
  Log: `/private/tmp/lb-watchdog-native.log`.
- Linux core gate: `ssh oracle-vm`, isolated checkout
  `/home/ubuntu/lb-reliability.SpqKXf`, `TMPDIR` outside `/tmp`,
  `cargo test --locked --manifest-path core/Cargo.toml`. Reproduced Bubblewrap trying
  to mount a directory over `api.token` (`Not a directory`); fixed with a read-only
  `/dev/null` bind for files and tmpfs for directories, including custom router homes.
  Full suite and native credential-hiding regression passed; host services unchanged.
  Linux final count: 287 unit + 36 integration passed, 1 ignored. The initial transfer
  omitted the compiled-in packaged skill; it was added before the filesystem failure
  was reproduced and fixed. Native test artifacts remain in that disposable checkout.
- `ADOPTION_TIMEOUT=40 python3 evals/adoption_eval.py --client claude --skill --split
  val --runs 1`: 7/8 should-trigger, 0/4 false-trigger. Negative prompts included;
  two earlier positive probes were only a smoke test. Log:
  `/private/tmp/lb-adoption-claude-full.log`.
- Selection evaluator now fails separately on CLI/timeout/schema errors, including
  negative cases; 8 evaluator regression tests pass and run in CI and the local gate.
  Two validation-only lexical ranking experiments left top-three at 23/28; both were
  discarded. No holdout labels, thresholds or default retrieval behavior changed.
  Final existing release eval: 23/28 validation, 10/18 holdout, 0/16 false suggestions,
  zero evaluation errors, FAIL. Log: `/private/tmp/lb-selection-release-final.log`.
- `python3 scripts/reliability_smoke.py --binary <signed candidate core> --worker codex
  --count 20 --timeout-s 60`: 11 passed, 2 host-load blocks, 7 skipped; FAIL.
  Log: `/private/tmp/lb-live-cli.log`; immutable tested core hash:
  `7563c8bf250de9e8225af61c40d54143f412475cbfdf19ba99f2eaa3e2275388`.
- Final bundle rebuilt after the Linux fix, signature verified with
  `codesign --verify --deep --strict`. Core SHA-256:
  `4dcf268541398791f82b4489fb476e1bbcffae3a7ae69845f7d4c0f1f49d7204`.
  Its native stdio MCP bridge passed against an isolated daemon with a read-only
  token: health 200, unauthenticated snapshot 401, all five tools discovered and
  authenticated compact status returned. Receipt:
  `/var/folders/nk/xbs466nx1zvfnrsj1f9cmzth0000gn/T/lb-bundle-mcp-tkdaartx/receipt.json`.
- Final signed bundle offline upgrade/rollback passed with isolated app/bin/state
  directories. Verified SQLite preservation and backups, CLI links, restored old
  binary, unchanged installed app hash and unchanged live daemon PID. Receipt:
  `/var/folders/nk/xbs466nx1zvfnrsj1f9cmzth0000gn/T/lb-install-rehearsal-yr_ihkto/receipt.json`.
  The first harness compared a canonical symlink target with a `/var` alias; fixing
  that assertion completed the rehearsal without an installer change. No live
  installation, auth change or public push was performed.

Simplification decision: keep explicit routing, one durable attempt/completion path,
worktree isolation, gates and recovery as the core. Graph/overnight/learning features
remain optional; this work adds no new orchestration layer, dependency or model service.
Open promotion gates are selection quality, Groq/live long-task reliability, remaining
client adoption stages, and a real launched upgrade on the owner's installed listener.
Public push and live installation require the owner's approval after those checks.
Tracking remains `T-20261205-39`.

### Open checks

1. **Reproduce the silent worker path.** Use a clean candidate and the same public-source tasks
   through FreeHand. Compare one branch with two parallel branches. Capture lease acquisition,
   process start, first worker output, and gate completion. The previous long batch yielded one
   gated result in 42.2 seconds and one 75-second cap after a lease acquired in under one second.
   Require both ordered, gated results on repeat runs and retain per-branch errors under injected
   storage failure.
2. **Verify automatic eligibility.** Use the same eligibility rules for route preview, dispatch,
   and failover. Check that recurring schema errors exclude the affected worker and model from
   automatic routing, credential failures affect the relevant key, and explicit pins and paid
   approval retain their existing contract. The stale OpenRouter credential refresh remains an
   owner decision.
3. **Measure fresh-session delegation.** Start with FreeHand and Claude. Compare MCP alone with
   the client's normal configuration on prompts that omit the router name. Record discovery,
   accepted dispatch, gated completion, and parent use separately. Apply the existing 80% positive
   and 10% false-trigger thresholds to relevant calls. Correlate calls to the test session and
   record launch and transport errors separately.
4. **Recheck local selection and release readiness.** The staged real-catalog holdout scored
   10/18, below the 80% release threshold. Run `python3 evals/real_catalog_eval.py --release` on a
   fresh independent holdout. Rehearse a clean signed macOS upgrade with app launch and
   authenticated MCP. Reproduce Linux isolation on a host with working Bubblewrap namespaces
   before promoting a Linux build.

The provider form in the menu bar and Linux/Oracle deployment remain open.

## Working rules
- Studio has no cargo or Swift: it pushes a branch and opens a PR; CI is its compiler. Never `main`.
- `real_catalog_eval.py` and client adoption can only be measured on the owner's Mac.
- When blocked: do not reroute to the same effect; report it, propose a narrower rule, keep working.
- The repo is public: no push, release or merge without the owner's yes.
- `swift test` needs Xcode (CI covers it). Never tune on holdout cases.
- A gate ending in `| tail` is rejected; prefix it with `set -o pipefail;`.
- Explicit read/write mode controls whether a run uses a writable worktree. Task vocabulary informs routing and suggested skills.
