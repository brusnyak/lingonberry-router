# Delivery: who does what (5 Dec 2026)

Reads with [VISION.md](./VISION.md). Where slices differ from STUDIO-NEXT.md, this file wins.

## Build plan v3 (6 Dec 2026, researched; supersedes the Slices table below)

### What the audit found (own work, 6 Dec)
- Selection eval graded a 28-item fixture: 100%. Real catalog before fixes: 12/23 top-3.
  After alias tuning: 17/18 tuned, 5/10 on unseen paraphrases. Aliases written by hand do not scale.
- Enforcement was designed as hooks the owner must wire. Wrong default, see "Discovery" below.
- Installer: dark bitmap background chosen by taste. A bitmap cannot follow light/dark.
- Site: dark only, written without the design skill, claims not tied to measurements.
- Skills in plugin folders and `.agents/skills` are not indexed; `.off` folders hide owner skills.
- Process: built first, researched after. This plan reverses that order.

### Audit 2: real usage (6 Dec, `~/.lingonberry/router.db`, read-only queries)
- 546 runs since 30 Nov. Workers: `pi:nim` 500, groq 14, google 13, codex 8, claude 3, others 1 each.
  One worker, one provider: that is the "only one generic task" the menu bar shows.
- 136 distinct prompts in 546 runs; 61 are test prompts ("Reply with exactly: ok", "hello.txt").
  The menu bar counts test runs as real sessions: 60 sessions, 14 blocked, 0 running.
- Errors: 53 `destructive prompt requires owner approval`, 14 `pi exited 1: mapping values are not allowed`
  (YAML frontmatter with an unquoted colon: the Agent Skills guide names this exact failure),
  13 stall timeouts, 6 codex sandbox failures, 4 empty output at max_tokens.
- Worktree runs fail when the base repo is dirty ("commit or stash before apply") and when the
  base is not a git repo. Delegation breaks in exactly the state real work is in. Fix: produce a
  patch plus a branch and never refuse; the caller applies it.
- Adoption: `skill_telemetry` has 499 `suggested` events and 1 `read` event. Nothing reads what is suggested.
- Client reach: MCP and `<client> mcp` exist in all six clients (claude, codex, omp, cline, opencode, pi).
  `self-config` wires only claude, codex, opencode. omp, cline and pi have no registration.
  omp and pi also have an extension mechanism (`~/.omp/agent/extensions`, `pi install`); cline has hooks and a skills CLI.
  pi's `describeNamespace(name)` returns an MCP server's `instructions`, so a written `instructions` field is read there too.

### Audit 3: Claude Code config (read-only Explore agent, 6 Dec; vapi not checked, `~/.claude.json` read was blocked)
1. `~/.claude/CLAUDE.md` links to `~/ai-context/CLAUDE.md`, which cites relative `rules/INDEX.md`,
   `rules/standing-approvals.md`, `scripts/tasks`. None exist under `~/.claude`; only `~/ai-context` has them.
   Agents outside that folder cannot see pre-approved actions. `ticket` has no `find` subcommand.
2. Delegate hook (`~/.lingonberry/hooks/delegate-gate.sh`) and brief hook run
   `lingonberry-router/core/target/debug/lingonberry-core`, a 50 MB debug build inside a working repo.
   Both end in `|| true`, stderr dropped, no timeout: a rebuild silently disables them.
   Someone applied self-config (not this session's plan); the hooks are live in `~/.claude/settings.json`.
3. ORCA hook on ~17 events plus SUPERSET notify on ~10 (no-op, plugin disabled): 3-4 process spawns per tool call.
4. `~/.claude/hooks/hooks.json` and ~40 `*.hook.ts` files are not referenced by settings: dead.
   The "vault note printed twice" is not reproducible from settings; look in `~/.claude.json` or plugins.
5. Clutter: 39 `*.bak*` beside live files, 15 backup or `.off` dirs, three near-identical `agents-*` names.
6. `settings.local.json` allows bare Bash/Read/Edit/Write/WebFetch plus stale one-offs, which defeats "Ask first".
   `permissions.permissionMode` is not a documented key. Context load: 3.2 KB at start, ~1.2 KB per prompt.
7. MCP: filesystem on all of `/Users/yegor`; vapi CONNECTION_CLOSED cause unknown (check `fnox exec --only VAPI_API_KEY`).
Fixes belong to the foundation session (`9d9a1ec6`), not to the router build.

### Built and measured (6 Dec, evening; nothing committed)
| Item | Result | Command |
|---|---|---|
| Dirty-repo worktree apply | disjoint edits apply onto a dirty base; overlapping edits save a patch and keep the worktree | `cargo test --test delegation_reliability` (10 pass) |
| `skills lint` (Agent Skills rules + unquoted-colon YAML) | 79 skills in `~/.agents/skills`, 0 issues; contract test 2 pass | `core/tests/skills_lint.rs` |
| Self-config | no instruction-file writes; pi, omp, cline registered; stable binary path; hook failures logged; hook timeouts | `cargo test` (138 lib pass) |
| MCP surface | written `instructions` (922 chars, trigger first), trigger-first tool descriptions, `readOnlyHint` on `lb_brief`/`lb_skill`, `lb_run` result 22 KB to about 2 KB, per-client call log `logs/mcp-calls.jsonl` | `core/src/mcp.rs` |
| Adoption, Claude Code | train 7/7 trigger, 0/5 false; validation 5/5, 0/4 false (first wording scored 2/5) | `python3 evals/adoption_eval.py --client claude --split val` |
| Adoption, opencode (big-pickle) | validation 5/5, 0/4 false: passes the gate | same, `--client opencode` |
| Adoption, omp (default model) | 0/5 natively; 1/5 with the Agent Skill installed: below the gate | same, `--client omp [--skill]` |
| Adoption, Codex | 0/5; wiring check also 0: `codex exec` rejects MCP approvals, and with `approval_policy="never"` the model still reports the server unknown. Two tries, stopped. Ruled out: approval gating, tool annotations, server-name wording. Next: `RUST_LOG` MCP startup trace | same, `--client codex` |
| Adoption, pi / cline | pi: slow or timing out on nim models; cline with skill: 1 of first 2, run unfinished. Forced wiring call works for omp, opencode, cline | same |
| Free models | OpenRouter free `gemma-4-31b-it:free` via opencode: forced call works, native 0/5. pi rejects gemma (`reasoning` field). | `fnox exec --only OPENROUTER_API_KEY -- python3 evals/adoption_eval.py ...` |
| Site | `landing.html`, light and dark by system theme, self-hosted display face, no cards or eyebrows; diagram follows the code | rendered with headless Chrome |
| DMG | dmgbuild, no bitmap, Finder background follows system theme | `scripts/make_dmg.sh` (builds; Finder window not seen) |

Reading: discovery by MCP description alone works for Claude Code. For the others the second channel
(Agent Skill `packaging/skills/lingonberry-router`, now installed by self-config to `~/.agents/skills`) is being measured.

### Research (primary sources read 6 Dec)
| Question | Finding | Source |
|---|---|---|
| How do agents find tools? | Claude Code defers MCP tools: only names and server `instructions` load at start. Instructions cap 4,096 chars; deferred descriptions 16,384. Say what task category, when to search, key capabilities; put search words first. | code.claude.com/docs/en/mcp |
| How do agents find skills? | Agent Skills spec: catalog of name + description (+ path) at start, ~50-100 tokens each, body on demand. Descriptions: imperative "Use when...", intent not mechanism, max 1024 chars. Cross-client dirs `~/.agents/skills`, `<project>/.agents/skills`. | agentskills.io/specification, /client-implementation/adding-skills-support |
| How to test that they trigger? | ~20 queries, 8-10 should / 8-10 should not trigger, near-miss negatives, 3 runs each, pass at rate >0.5, 60/40 train/validation, choose best validation iteration, 5 fresh queries last. | agentskills.io/skill-creation/optimizing-descriptions |
| How to design tools? | Few consolidated tools, distinct purpose, namespaced names, high-signal short results, actionable errors, descriptions written like for a new hire, eval on realistic multi-step tasks with a held-out set. Measure accuracy, calls, tokens, errors. | anthropic.com/engineering/writing-tools-for-agents |
| What can hooks do? | PreToolUse tool_name is `Agent`; input has `subagent_type`, `prompt`, `description`, optional `model`. Output: allow/deny/ask with `additionalContext`, `updatedInput`. SubagentStart cannot block. SessionStart can add context once. No hook sets a subagent model directly (`updatedInput.model` untested). | code.claude.com/docs/en/hooks |
| MCP protocol hooks for selection | `instructions` is a hint that MAY go into the system prompt. Tool `annotations` are hints, untrusted. `listChanged` lets the tool list update. | modelcontextprotocol.io spec 2025-11-25 |
| Installer tooling | dmgbuild: declarative `settings.py`, no Finder or GUI needed, reproducible in CI; one background value, no light/dark switching. create-dmg: opinionated, documents few options. Neither adapts to system theme. Notarize the DMG. | dmgbuild.readthedocs.io, github sindresorhus/create-dmg |
| Does a learned model router pay off? | LLMRouterBench (2026): several recent routers, OpenRouter included, fail to beat the best single model. Keep rules plus receipts; benchmark against "best single free model". | arxiv.org/abs/2601.07206 (search result, abstract only) |
Unverified: macOS 15/26 Gatekeeper behaviour for ad-hoc signed apps; whether `updatedInput.model` works for `Agent`.

### Design answers
**Installer (system theme).** No custom bitmap. Plain Finder window follows light/dark by itself:
app icon, Applications alias, size 128, no background. Build with dmgbuild (`packaging/dmg-settings.py`),
not a Finder AppleScript. Signing and notarization is an owner decision (Developer ID, spend).

**Agent adoption without injection.** Make the tool discoverable, trustworthy and measurable; hooks are the fallback.
1. Setup registers three native channels once, previewed and reversible:
   a. MCP server with a written `instructions` field (task categories, when to call, <=4,096 chars)
      and 3 namespaced tools instead of 5: `lingonberry_select`, `lingonberry_delegate`, `lingonberry_status`.
   b. One Agent Skills package `lingonberry-router` in `~/.agents/skills` (read by many clients) whose
      description says: use at the start of any non-trivial task, when picking a skill, subagent, worker or model.
   c. Nothing in AGENTS.md or CLAUDE.md. Self-config must not write global instruction files:
      the owner's master is versioned, and an installer-written block was committed by accident on 6 Dec.
      Remove that target from `self-config`.
2. Trust is earned by results: tiny answers, abstain when unsure, receipt with reason, past-failure hints.
   An agent that gets a useful 300-byte answer keeps calling; one that gets noise stops.
3. Adoption is tested, not assumed: fresh headless sessions (`claude -p`, `codex exec`, opencode)
   on a clean Linux box. Metric: tool called on should-trigger prompts, not called on should-not.
4. Hooks only when a client's measured adoption stays under the gate:
   SessionStart (once, small) before UserPromptSubmit (every prompt) before PreToolUse deny (`enforce`).
   `enforce` stays opt-in for the owner's own machines.

**Framework, not one-offs.** Every capability gets: a spec it conforms to, a dataset with
train/validation/holdout, a command that scores it, a CI gate.
| Layer | Spec or framework | Gate |
|---|---|---|
| Assets | Agent Skills spec; scan `.agents/skills`, `.claude/skills`, plugin dirs; depth 4-6, skip `.git`, `node_modules`; lenient parse; trust gate on project dirs | `skills-ref validate` on indexed set; index covers all enabled roots |
| Selection | Lexical index + aliases mined from real prompts; abstain below floor | real-catalog top-3 >= 90% on validation, holdout reported, negatives <= 10% |
| Adoption | Trigger-rate harness per client (above) | should-trigger >= 80%, false calls <= 10%, per client |
| Delegation | route receipt, worker x model by capability, tier, RPM; gate | delegation eval: inline / typed subagent / worker chosen correctly; beats "always best single model" |
| Packaging | dmgbuild, notarytool, Homebrew cask, `get.sh`, Linux tarball | clean macOS VM and clean Linux container install, `doctor` green |
| Site | design skill pass, light/dark via `prefers-color-scheme`, diagram generated from one pipeline JSON also read by the core | every number on the page names its command |

### Milestones (each ends with its gate; build order)
- M0 Ground truth: 60+ real prompts from session logs (AgentsView data), owner-labelled; 20-query adoption set; baselines for all gates.
- M1 Catalog conformance: roots per spec, plugin dirs, `.agents/skills`, provenance hash. Gate: holdout top-3 >= 80%.
- M2 Discovery surfaces + `lingonberry-core setup` (interactive, dry-run first, doctor). Gate: adoption eval on clean Linux.
- M3 Delegation: measure `updatedInput` rewrite of `subagent_type`/`model`; hooks only as fallback. Gate: delegation eval.
- M4 Packaging: dmgbuild, system-theme DMG, clean-machine installs; notarize if approved.
- M5 Site through the design skill; M6 app shows adoption (suggested, used, passed).

### Owner decisions needed
1. Decided 6 Dec: ad-hoc signed, no notarization. Users right-click Open once; `get.sh` avoids quarantine.
2. Decided 6 Dec: no spend (no Developer ID); gate clients are claude, codex, omp, cline, opencode, pi; no commit until done.

## Surfaces
- Agent: CLI, hooks, SQLite. No UI needed.
- User: the macOS menu bar app (`ui/macos-swift/`). It must show orchestration: delegations
  (who gave what to whom), state transitions, logs, gate results, time per step, assets read.
- Setup: download the DMG from the website or GitHub, copy the app to Applications and open it. No terminal setup or developer tools in the normal app journey.
- CLI setup remains optional for developers and agent integration. The website supplies download and install guidance; it does not prove local readiness.

## Roles
| Who | Owns | Does not |
|---|---|---|
| Owner | Approvals: spend, release, deploy, deletion scope, first core set | |
| Claude Code (Mac session) | Plan, task split, review, local verification, merges the owner asked for | Large builds |
| Google Studio | Design page, core-set proposal, menu bar views; one PR per slice | Merge, release, local install |
| Router workers (`pi:*` free pools first) | Small bounded tasks in a worktree with a gate | Push, merge, send |
| Pi Rust (`pi`) | Harness the `pi:*` workers run on | Own orchestration state |

## Slices (one at a time; each ends with a stated check)
| # | Slice | Owner | Done when |
|---|---|---|---|
| 0 | Docs and selection fix on `main` | Claude Code | CI green, merged |
| 1 | Cut audit: for each candidate module, callers, routes, UI use; then cut | worker audits, Claude Code reviews | `scripts/check.sh` passes |
| 2 | Selection on the real catalog: eval from real prompts, wrong-stack hits fail | Studio | eval fails before, passes after |
| 3 | Setup entry over `init`, `doctor`, `discover`, `check`, `self-config` | Studio | clean `LINGONBERRY_HOME` reaches green `doctor` |
| 4 | Activity log from hooks and client transcripts; menu bar timeline | Studio | one real session shows reads, delegations, timings |
| 5 | Core set, read-only proposal with reasons | Studio | owner scores a replay on past prompts |
| 6 | Auto-adapt with preview, log, restore | Studio | five real gated tasks pass |

Cut candidates (unverified as unused; `server.rs` or `mcp.rs` reference several):
`chopper`, `graph_builder`, `spec_engine`, `swarm`, `channels`, `cron`, `hermes`, `watchdog`.

## Delegation through the router
- One task, one worktree, one gate command, a time limit. No gate means `unverified`.
- The caller re-runs the check before accepting a result.
- Read-only audits need no gate but the caller spot-checks the claims.
- `--gate` runs unsandboxed: use only commands written by the caller.

## Learning: reuse, do not rebuild
- Source: the installed `continuous-learning-v2` (ECC) observers and instincts.
- Checked 5 Dec: offline self-test passes; 133 observation lines; 5 instinct files.
- The observer skips analysis outside 08:00-23:00 (session guardian).
- Codex and Hermes capture still await the owner's hook consent (ticket T-20261205-13).
- Lingonberry reads instincts and outcomes as ranking evidence. It adds no second collector.
- This data is thin. Backfill from client transcripts and replay before any automatic change.

## Known selection fault
`brief "remove dead Rust modules and routes from an axum server, verify build and tests pass"`
returned `rust-engineer`, then `angular-architect` and `nextjs-developer`. Slice 2 starts here.

## Pi Rust: which one
| | `yannelli/pi-rust` | `Dicklesworthstone/pi_agent_rust` |
|---|---|---|
| On this Mac | yes, 0.12.40 (latest 0.12.41) | not found |
| Stars, 5 Dec | 44 | 2036 |
| Latest release | v0.12.41, 3 Dec | v0.9.0, 21 Nov |
| Licence | MIT | MIT plus a rider that grants nothing to OpenAI, Anthropic or anyone acting for them |

- Decision proposed: stay on `yannelli/pi-rust`.
- The rider covers running, testing and benchmarking. No benchmark was run; read the licence
  before any use with Claude or Codex in the loop.
- Fault: `recommended_pi_install_cmd` in `core/src/discovery.rs` installs the rider-licensed
  one. Change it to the build actually used. Part of slice 3.
- "Reliability delegated to Pi Rust" means worker execution. State, gates, retries and evidence
  stay in the router, so another harness can replace it.
