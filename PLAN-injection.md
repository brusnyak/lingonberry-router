# Plan: Lingonberry as context broker first, router second (draft 2026-12-01, not implemented)

## Part 0: useful without delegation (build this first)

### Tested 2026-12-01 (6 queries, relevance judged by one reader)
- FTS table: 505 rows for 299 skills, so one skill repeats up to 3 times.
  Likely cause: `replace_skills_catalog` (core/src/storage.rs ~1182) inserts into FTS per entry,
  while the catalog uses INSERT OR REPLACE on duplicate ids.
- Relevant top hit for about 2 of 6 queries. fnox, lead-verification and CRM queries missed.
- 6-10 KB per search, about 270 ms. The Python router also misses fnox and lead verification.
- Existing Claude prompt hooks push skills each turn; many in this session were irrelevant.
- Router: a 2-task fanout hit a 100 s caller timeout (one run done, one failed); I found no stored
  output in the runs or receipts tables. A bolt rerun answered in 10 s with weak content.

### Features, in order
| # | Feature | Pass test |
|---|---|---|
| 0 | Dedupe FTS rows | rows = distinct ids; no repeated hit |
| 1 | Eval set: 30 real queries with expected answer or "nothing" | runs in one command; baseline for both routers |
| 2 | Recipes: short verified commands (fnox, IMAP, Twenty tunnel, ledger, tickets), each with a check | all recipe checks exit 0 |
| 3 | `brief(task)`: at most 1 skill, 1 recipe, 1 past failure; abstains below threshold | at most 1.5 KB; precision@1 at least 0.7 and beats baseline |
| 4 | Failure memory from runs_fts and lessons-never-repeat | known failure returned for 8 of 10 replayed tasks |
| 5 | One pusher: brief replaces existing skill-router hooks, never adds a third | hook output bytes per turn fall |
| 6 | Usage log: was the suggestion read or used | weekly count per client |

Thresholds are proposals. Kill: if under 30% of pushed briefs are used after 7 days, stop pushing
and keep pull only. Mid-task retrieval and abstaining matter: arXiv 2611.01701 reports a step-wise
retriever dropping below no-skill with a smaller executor (search snippet, paper not read).

# Part 1: routing and injection

## Observed
- `self-config` previews: MCP wired for Claude, Codex, OpenCode; 3 rule blocks show `ready`.
- It adds marker blocks. It does not remove conflicting rules (delegation.md, dispatch-routes.json).
- No Lingonberry hook is registered in ~/.claude/settings.json: nothing enforces use.
- `/v1/chat/completions` exists; no `/v1/messages` route found by grep.
- `fanout` returns the full cooked prompt (local paths, skill guide) with each answer.
- History: 62 runs, 41 done, 10 blocked, 4 failed, 7 other failures; 33 without a gate.

## Order of work (value before force)
1. Slim output: `fanout`/`run` return id, state, gate, answer only. `--verbose` for the rest.
   Check: two-task fanout response under 600 bytes plus answers.
2. Clean packet: no local paths or skill guides unless asked. Check: grep response and run row for /Users/.
3. One policy file owned by Lingonberry; `self-config --apply` writes its marker block and lists
   conflicting lines; `--replace` removes them with backups; `--remove` uninstalls cleanly.
   Check: apply, diff, remove leaves files byte-identical.
4. Hooks installed by self-config, log-only for 7 days:
   Claude PreToolUse on Agent/Task, SessionStart with pool status; Codex hooks.
   OpenCode, Gemini CLI hook support: unverified, instruction block only until checked.
5. Gateway: point OpenAI-compatible clients at the local endpoint. Claude stays direct.
6. `lingonberry stats`: calls per client, gated pass rate, bypasses. Deny mode only if
   pass rate on gated runs is at least 80% over 50 runs (proposed threshold).

## Policy (replaces the conflicting rules)
| Work | Who |
|---|---|
| 2+ independent public reviews, extraction, copy critique | fanout |
| Code changes | worktree run with a test gate |
| Web research | agy or Gemini grounded (NIM web search: unverified) |
| Secrets, sends, cron, CRM writes, final judgment | main agent |

## Worker critique accepted (pi:nim, 2026-12-01)
- `--apply` fails loudly if a hook cannot be written and verified per client.
- Policy replacement is all-or-nothing, with a byte-identical `--remove`.

## Delegation packets
A: steps 1-2 (core/src). B: step 3. C: step 4 after A and B. Gate each: `cargo test --locked`.

## Evidence limits
Hook capability claims come from one web search of third-party blogs. Read each vendor's docs first.
