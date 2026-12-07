# Foundation v2: keep the app, replace the core (5 Dec 2026, proposal)

Replaces the slice table in DELIVERY.md once the owner approves. Roles and rules there still apply.

## Current repair authority (5 Dec 2026)

The current repair uses the existing `core/`, app and packaging at baseline
`6b9d1e1`, preserving the reviewed website edits. The `core2/` design below is a
historical proposal, not an implemented replacement or the current repair gate.
The originating task is **T-20261205-39**; its latest owner-confirmed brief sets
acceptance and keeps product work parked until the foundation is verified.

| Role | Canonical owner and boundary |
|---|---|
| Common constitution | Versioned `~/ai-context/CLAUDE.md`; local client links resolve to that master. Project `AGENTS.md` adds scoped constraints. Status and reports cannot override policy. |
| Code and navigation | Project `AGENTS.md`, `core/`, `ui/macos-swift/` and existing project docs. Source, built bundle and installed app are distinct artifacts. |
| Task and current status | Original Vault ticket ID, acceptance checks and receipts. Reports are evidence; no competing GitHub board or automatic mirror is adopted. |
| Roles and delivery | [DELIVERY.md](DELIVERY.md), subject to the newer owner-confirmed app-first install scope. |
| Skills and roles lookup | Router catalog is derived discovery; retain original source path and content hash. Indexed or selected guidance is not proof it was read or used. |
| Execution evidence | Actual router run ID, worker/model, artifact, caller-owned gate command and result. Caller reruns the check; acceptance is separate from dispatch. |
| History | Git history and explicit dated decisions. Historical trial measurements below do not describe current health. |
| Remote context | Approved business task packet, original task ID and constitution version/hash only. Private Vault, broad credential stores and unrelated session history stay private. Incoming results require local verification. |

Remote constitution adoption, per-run skill provenance, durable task claims and
the full client acceptance matrix remain **UNVERIFIED**. A healthy HTTP endpoint
or a successful mocked installer test does not establish those properties.
Normal installation acceptance is documented in [MAC_BOOTSTRAP.md](MAC_BOOTSTRAP.md).

## Restricted review packets (source candidate, 5 Dec 2026)

`run --read-only --reference-file <canonical-absolute-file> --worker pi:<provider>
--model <explicit-model>` is a data-only provider API request. It sends the caller's
instruction and bounded UTF-8 attachments (at most eight files, 64 KiB encoded total),
including each file's SHA-256. It does not launch a coding CLI or expose host tools,
load recalled/steering/skill content, run hooks, follow redirects, or retry/fall back.
Relative paths and symlink aliases are rejected. The run records `data_only_api` and
a hash of its actual input; an answer remains `unverified` for caller-owned review.
Gates/specs are rejected in packet mode; they are not executed against the host.

This changes attached-file semantics: local CLI workers such as Claude/Codex are
unsupported for packets and fail closed. Their global availability/auth settings
are unchanged. Ordinary coding runs retain their existing behaviour and are not
certified as private-context-safe by the packet tests. The caller must still approve
the destination and exact files; no secret scan or privacy classification is implied.
Source tests are separate from an installed app/provider acceptance run.

## Selection egress boundary (source candidate, 5 Dec 2026)

`brief`, `lb_brief` and HTTP brief selection stay local unless the caller explicitly
passes `--rerank` / `rerank=true` for approved inputs. That per-call option approves
sending the task and candidate names, descriptions, tags and other indexed metadata
to NVIDIA NIM. A saved `rerank_enabled=true` preference is not egress consent.
New and missing config values default to false. Lexical search and abstention work
without a provider key. The CLI regression uses a fake key and a loopback proxy to
require zero HTTP attempts without consent, including legacy enabled configs; an
explicit-request positive control proves the proxy observes the actual HTTP path.
This source boundary does not certify the installed app/daemon or ordinary workers.

## Foundation and product boundaries (owner steering, 5 Dec 2026)

Common policy, private memory, document ownership and task acceptance belong to the
owner's agent foundation; this application is a replaceable execution component.
A usable minimal foundation must not depend on every provider, hook or monitor.
Lingonberry's skills/prompts/commands, optional automation, durable execution,
supervision and app installation/update are product capabilities with their own
checks. Keep T-20261205-39 for foundation authority and the approved packet repair;
installation/update acceptance remains on T-20261205-36. This separation does not
waive the existing unpassed acceptance checks or approve new persistent jobs.

## Owner decisions
- Keep the whole menu bar app: providers, keys, jobs, orchestrations, state, sessions.
- Make skill selection and the tools used always visible, with steps, timings and uptime.
- Reuse existing tools. Learning stays on ECC `continuous-learning-v2`.

## Trial results (this Mac)
| Check | Result |
|---|---|
| AgentsView 0.49.1 first sync | 2703 sessions in 2 min 44 s, 1.7 GB in `~/.agentsview` |
| Agents indexed | claude 907, codex 559, pi 493, omp 268, opencode 176, kilo 137, others |
| Skill use, sessions with a skill, 30 days | claude 225/893, omp 61/268, pi 23/493, opencode 5/176, codex 0/184 |
| Per call data | tool name, skill name, file path, outcome fields in `tool_calls` |
| Possible secrets in transcripts | `secret_leak_count` totals 140; not reviewed |
| Skills Manager 1.44.0 | temp HOME: install, preset, dry run, deploy (symlink), undeploy left the folder empty |
| Skills Manager first run | moves `~/.agent-skills` into its own folder unless the library is set first |
| Safe setup (tested on a copy, applied 5 Dec) | `repo set-path ~/.agent-skills` as the very first command; 2333 files unchanged |
| Not tested | the Skills Manager window; importing the real skills; AgentsView API from the app |

Codex showing 0 may be missing tagging rather than no use (unverified).
Telemetry is off by default in AgentsView. It still checks for updates and fetches pricing.

## What the three unclear app cells mean
| Cell | Meaning | Problem | New form |
|---|---|---|---|
| `Running 0/6` | router workers running / allowed at once (lower under memory pressure) | no unit | `Workers: 0 running, max 6` |
| `5h Burst 0/45` | subscription CLI calls the router made in 5 h / a fixed 45 | ignores your own sessions; held in memory | remove, or show real quota (CodexBar is the reference) |
| `Sandbox seatbelt` | macOS sandbox: worker writes limited to worktree, temp and agent state; some credential paths unreadable | static label; network allowed; `--gate` runs outside it | per run: `Writes: worktree only`, and a warning on gates |

## Shape
- App: `ui/macos-swift`, unchanged as a shell. It references 39 API paths.
- New core: `core2/` in this repo, beside `core/`. Own port and own database while both exist.
- Sessions, steps, timings, tools, skills: read from AgentsView. Do not parse transcripts again.
- Core sets: Skills Manager presets on our library `~/.agent-skills`, previewed with `--dry-run`.
  - Library entries live in `~/.agent-skills/skills/`. Import copies, so replace the old folder
    with a link to the entry; otherwise there are two copies.
  - `undeploy` also removes a link that existed before the deploy. Record prior links to restore.
  - `core2` must check `repo status` before any other Skills Manager call.
- Learning: ECC observations and instincts as ranking evidence.
- Execution: `pi`, `omp`, Codex, Claude CLIs.
- Ours: selection, bundles, task runner (worktree, gate, receipt), keys and provider view.
- Size cap: 5k lines for `core2/`. Exceeding it needs an owner decision.

## Why the same repository
History, CI, release workflow, app and tests stay. A new repository would copy all of them.
`core/` is deleted only when the app works fully on `core2/`.

## Slices
| # | Slice | Done when |
|---|---|---|
| 1 | Route inventory: each of the 39 paths marked port, replace by tool, or drop with its control | table reviewed; nothing visible lost without owner yes |
| 2 | `core2` read-only: status, providers, keys (names only), sessions from AgentsView | app shows real sessions from `core2` |
| 3 | Timeline view: skill chosen, tools used, step times, uptime | one real session matches AgentsView |
| 4 | Selection eval from real sessions, then selector | beats current `brief` on the same set |
| 5 | Runner: delegate, gate, receipt; port the existing tests | five real gated tasks |
| 6 | Presets and auto-adapt with log and undo | owner approves first set; undo proven |
| 7 | Switch app to `core2`, delete `core/`, release | CI green, signed build installs and rolls back |

## Release
- Existing: `ci.yml`, `release.yml` (requires green main CI for the exact commit), DMG, Homebrew template.
- Missing (unverified beyond a text search): Apple notarisation.
- Add `core2` to CI in slice 2. Pin AgentsView and Skills Manager versions and check them in `doctor`.

## Open
- AgentsView as a required dependency or optional with reduced views.
- Apple Developer account for notarisation.
