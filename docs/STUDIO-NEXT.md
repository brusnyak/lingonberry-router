# Router: current state and next steps (14 Dec 2026)

The one place for "where are we": state, what is open, what to do next. Read [VISION.md](./VISION.md)
for why, [DELIVERY.md](./DELIVERY.md) for who does what, [../README.md](../README.md) for how to use it.
Older proposals live in [archive/](./archive/); deleted plans are in git history. Rule for every repo:
`~/ai-context/rules/docs-structure.md`.

## State
- Branch `fix/router-reliability-2026-12-13`, nothing pushed (public repo: ask before any push).
- Installed on the owner's Mac from this tree (core 0.1.1, ad-hoc signed; TCC grants reset on reinstall,
  see [macos-signing.md](./macos-signing.md)).
- `cargo test --manifest-path core/Cargo.toml --lib`: 280 pass. Known failing integration test:
  `delegation_reliability::deadline_vs_stall` (expects `execution_timeout`, gets `execution_cap`;
  fails on the commit before the 14 Dec changes too). One sandbox seatbelt test is environment-dependent.

## Shipped 14 Dec 2026
| Change | Where | Proof |
|---|---|---|
| Public discovery document `GET /.well-known/mcp` (tool catalog, bearer note, no secrets); MCP instructions tell clients to call `lb_brief` first | `core/src/server.rs`, `core/src/mcp.rs` | endpoint test; live `curl` without a token |
| Excluded agents (default `claude`, `cline`) are pin-only: never auto-selected, usable with `worker=<id>` | `core/src/registry.rs` | unit test; Opus run through `lb_fanout` returned OK (run b1849509) |
| `claude` workers get the owner's setup-token from fnox (scoped, never logged) and run with `--no-session-persistence` | `core/src/server.rs` | the Opus run above |
| `keys refresh [--dry-run]` and `POST /api/keys/refresh`: re-sync stored provider settings and worker stores from fnox/env; SHA-256 compare in memory, atomic 0600 writes, backup first, never prints values | `core/src/keys_refresh.rs`, `core/src/secret_file.rs` | 10 unit + integration tests; dry run on the real machine lists only slot names |
| Owner-defined agents in config (`custom_agents`): any CLI agent or script runs through dispatch, no code change | `core/src/config.rs`, `discovery.rs`, `registry.rs`, `server.rs` | registry tests + end-to-end dispatch test (`/bin/echo` stand-in) |

## Next (in order)
1. Run `lingonberry-core keys refresh` for real (overwrites the stale OpenRouter slot in the kilo store; a
   backup is written first). Needs the owner's yes: it overwrites a credential file.
2. Fix the task classifier: build tasks that mention approvals, tokens or secrets are routed as
   `security_audit`/`research_plan` and dispatched read-only, so workers return with no edits
   (3 of 5 free-worker builds on 14 Dec). Add an explicit `mode: build` from the caller.
3. Fix `deadline_vs_stall` and make the seatbelt test independent of the host.
4. `lingonberry-core keys add --provider X --base-url U --model M` and a menu-bar "Add provider" form
   (the HTTP route `POST /api/keys/add` exists; no CLI or UI reaches it). Env-var intake still only
   recognises known provider variable names (`discovery.rs: provider_for_env`).
5. Linux aarch64: add the target to CI and a systemd unit, then move the router to the Oracle VM so Nina
   discovers it through `/.well-known/mcp`. Remote reach today is an SSH tunnel to `127.0.0.1:8799`.
6. Slice A proof phase: five real gated tasks through `lb_run`/`lb_fanout`; false alarms <= 3/16
   (owner rules on labels); adoption eval `evals/adoption_eval.py` >= 0.8 trigger, <= 0.1 false.
7. Worktrees branch from `HEAD`: uncommitted base files are invisible to workers. Commit first.

## Working rules
- Studio has no cargo or Swift: it pushes a branch and opens a PR; CI is its compiler. Never `main`.
- `real_catalog_eval.py` and client adoption can only be measured on the owner's Mac.
- When blocked: do not reroute to the same effect; report it, propose a narrower rule, keep working.
- The repo is public: no push, release or merge without the owner's yes.
- `swift test` needs Xcode (CI covers it). Never tune on holdout cases.
- A gate ending in `| tail` is rejected; prefix it with `set -o pipefail;`.
- Worker prompts: say what to build in plain words; approval/secret vocabulary can flip the task class.
