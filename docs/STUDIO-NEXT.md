# Router: current state and next steps (14 Dec 2026)

The one place for "where are we": state, what is open, what to do next. Read [VISION.md](./VISION.md)
for why, [DELIVERY.md](./DELIVERY.md) for who does what, [../README.md](../README.md) for how to use it.
Older proposals live in [archive/](./archive/); deleted plans are in git history. Rule for every repo:
`~/ai-context/rules/docs-structure.md`.

## State

- The installed app is core 0.1.1 at `f209a3b`. This branch carries the in-progress reliability
  changes. External release and installation were held while acceptance checks remained open.
- The staged arm64 candidate is
  `/private/tmp/lb-reliability-stage.u4ybr0/Lingonberry Router.app`. Its build manifest records
  `f209a3b` and `dirty: true`. The bundled executable SHA-256 is
  `257225670403814749d7e903aff0db449cc8210b7b26346468c261c169156f9c`.
  `codesign --verify --deep --strict` passed. The bundle was signed ad-hoc.

## Reliability update spec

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
