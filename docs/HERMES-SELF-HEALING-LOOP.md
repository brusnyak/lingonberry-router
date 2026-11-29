# Lingonberry + Hermes — Mandatory Router Enforcement & Self-Healing Loop

**Status:** design (v1)  
**Scope:** global system spanning `lingonberry-router` (mandatory router), `hermes-dashboard` (self-improvement hub / telemetry), and `~/.agent-skills` (skills that Hermes improves).  
**Goal:** Every multi-agent task is routed through Lingonberry; Hermes turns observed failures into improved skills; the combined loop catches missing preflight, missing tickets, wrong assumptions, and incomplete research — then self-heals.

---

## 1. Problem being solved

Today Lingonberry can route and verify individual runs, but nothing forces every agent to use it. An agent can:

- call `claude`/`codex`/`opencode` directly, bypassing receipts, gates, and worktrees;
- dispatch fanout/swarm work without a preflight match or an approval ticket;
- make factual claims without research citations (wrong assumptions);
- mark a research task complete without a gpt-researcher report (incomplete research);
- run paid-key or unattended work without an overnight ticket (missing ticket).

This design adds three things:

1. **Enforcement mechanism** — Lingonberry is the mandatory router for all multi-agent work.
2. **Integration points** — Lingonberry ↔ Hermes ↔ skills, so Hermes can observe runs and self-improve skills.
3. **Self-healing loop** — the four error classes above are detected, ticketed, re-run under Lingonberry gates, verified, and either closed or escalated.

---

## 2. Error classes the loop must catch

| # | Error class | What it means | Detection signal | Healing action |
|---|-------------|---------------|------------------|----------------|
| E1 | Missing preflight | Task dispatched with no Lingonberry route/receipt, no `router.py` skill match, no gate | `receipt_id` null; `cooked.selected_skill` empty; `gate` null | Issue preflight ticket; require `lingonberry-core route` then `lingonberry-core run --worktree --gate ...` |
| E2 | Missing ticket | Paid-key, unattended, fanout, or swarm work with no overnight/approval ticket | `budget_approved` null/false; `fanout_group`/`swarm` without `overnight_ticket` | Create `pending_approval` ticket; block until approved via Hermes or Lingonberry API |
| E3 | Wrong assumptions | Agent states facts without evidence/citations; assumes an interface or API exists | No citation/source in output; `cooked` lacks research skill; gate passes but claim unverified | Flag assumption; re-run with `research`/`gpt-researcher` + `deep-retrieval-brief`; verify with `reproduce` |
| E4 | Incomplete research | `research_plan` task closed without a sourced gpt-researcher report | `task_class == research_plan` and no report artifact / citation count < minimum | Re-run research_plan under `pi:nim:ultra`; Hermes marks research complete only when sources + timestamps present |

---

## 3. Enforcement mechanism — Lingonberry as the mandatory router

### 3.1 Policy file (single source of truth)

`~/.lingonberry/steering/mandatory-router.policy.json` (the `steering/` dir already exists and is empty). This is the constitutional file read by the preflight hook and by `lingonberry-core run`.

```json
{
  "version": 1,
  "mode": "enforce",
  "mandatory_router": true,
  "scope": "multi_agent",
  "blocked_direct_cli": ["claude", "codex", "opencode", "kilo", "omp", "hermes"],
  "require_receipt": true,
  "require_worktree": true,
  "default_gates": ["test", "build", "git-clean"],
  "paid_keys_require_approval": true,
  "overnight_ticket_required": true,
  "research_citations_required": true,
  "preflight_hook": "~/.lingonberry/enforce/preflight_hook.py",
  "self_heal_loop": "~/.lingonberry/enforce/self_heal.py",
  "hermes_ingest": "https://hermes.run.place/dashboard/ingest",
  "hermes_data_dir": "/var/www/hermes/dashboard/data",
  "max_heal_retries": 3,
  "task_classes": {
    "research_plan": { "worker": "pi:nim:ultra", "gate": ["build"], "require_research": true, "require_ticket": false },
    "engineering_build": { "worker": "pi:nim:bolt", "gate": ["test", "build", "gitleaks"], "require_ticket": false },
    "debug_fix": { "worker": "pi:nim:bolt", "gate": ["test", "build"], "require_ticket": false },
    "security_audit": { "worker": "pi:nim:ultra", "gate": ["build", "gitleaks"], "require_ticket": false },
    "fanout": { "worker": "pi:nim:ultra", "gate": ["build"], "require_ticket": true },
    "swarm": { "worker": "pi:nim:ultra", "gate": ["build"], "require_ticket": true }
  },
  "agents_bound": ["*"]
}
```

### 3.2 Three enforcement layers

**L1 — Host shell guard (`~/.lingonberry/enforce/lingonberry-guard.sh`)**  
Sourced from shell rc / registered as CLI aliases. Wraps the blocked direct CLIs (`claude`, `codex`, `opencode`, ...). Any invocation matching a multi-agent pattern is refused with:

```
LINGONBERRY-ENFORCE: direct multi-agent dispatch blocked.
Run: lingonberry-core run "<prompt>" --worker <w> --gate <g> [--worktree] [--approve]
```

Single-shot read-only queries still work through the local model pool; only *multi-agent / write / dispatch* work is forced through Lingonberry.

**L2 — Preflight hook (`~/.lingonberry/enforce/preflight_hook.py`)**  
A `UserPromptSubmit`-style hook (wired alongside `~/.agent-skills/router/router.py hook` and/or as a Claude Code hook). On every prompt:

1. Detects multi-agent intent (keywords: `fanout`, `swarm`, `delegate`, `subagent`, `parallel`, `across agents`, `multi-agent`, `all agents`, `research`, `build`, `audit`).
2. Calls `lingonberry-core doctor` — router must be up (`mode != bare_minimum`).
3. Requires a valid `receipt_id` for the task (passed via `LINGONBERRY_RECEIPT_ID` env or an open ticket ref). The receipt must have `gate_passed == true` or be in `Queued`/`Leased` state.
4. If enforcement mode is `enforce` and no valid receipt → emit `REQUIRES_LINGONBERRY` and block the dispatch with instructions to run `lingonberry-core route "<prompt>"` then `lingonberry-core run ...`.

**L3 — Receipt & gate gating inside `lingonberry-core run`**  
`lingonberry-core run` already records a `receipt_id`, `gate`, `gate_passed`, `worktree_path`, `cost_tier`, `budget_approved`. Enforcement adds:

- No `receipt_id` → run rejected (receipt must come from `lingonberry-core route` first).
- `--worktree` mandatory for `engineering_build`, `debug_fix`, `security_audit`, `fanout`, `swarm`.
- `--gate` mandatory (default gates from policy); `gate_passed == false` → run marked `Failed`, not `Done`.
- Paid/metered keys (`metered_paid`) rejected unless `--approve` (already in Config via `paid_keys_require_approval`).
- Fanout/swarm require an open overnight ticket (`fanout_group`/`swarm` linked to a ticket id).

### 3.3 What "mandatory" means in practice

| Path | Enforced? | How |
|------|-----------|-----|
| `lingonberry-core run` / `/api/run` | ✅ native | produces receipt + gate + worktree |
| MCP `lingonberry_run` / `lingonberry_route` / `lingonberry_fanout` | ✅ single channel | registered in all 7 client hosts; only allowed agent→router call |
| Direct `claude`/`codex`/... CLI for multi-agent | ❌ blocked | L1 shell guard + L2 preflight hook |
| Agent skills calling `skill({name})` directly without router | ⚠ redirected | skill adapter routes through `lingonberry-core route` first |

---

## 4. Integration points — Lingonberry ↔ Hermes ↔ skills

Hermes (`hermes-dashboard`, `hermes.run.place`) is the self-improvement hub: agents publish telemetry there, and Hermes feeds improved skills back into Lingonberry.

### 4.1 Data flow diagram

```
┌─────────────────┐        receipts + telemetry        ┌──────────────┐
│   Agents        │◄───── improved skills / rules ─────│   Hermes     │
│ (subagents)     │  dispatch via Lingonberry only     │ (dashboard)  │
└────────┬────────┘                                    └──────┬───────┘
         │ lingonberry-core run/route/fanout               │ ingest JSON
         │                                                   ▼
         └───────────────────────► Lingonberry Router ───► /dashboard/data/
             (receipts, gates, worktrees, key leases)       (health.json,
             ~/.lingonberry/router.db                        lingonberry.json)
```

### 4.2 Integration point A — Lingonberry → Hermes telemetry

After every run (or on a `/snapshot` poll), Lingonberry posts a telemetry envelope to Hermes (fallback: write JSON to Hermes data dir when offline):

```json
{
  "source": "lingonberry",
  "run_id": "...",
  "receipt_id": "...",
  "caller": "...",
  "worker": "pi:nim:bolt",
  "task_class": "engineering_build",
  "gate": ["test","build","git-clean"],
  "gate_passed": true,
  "state": "done",
  "cost_tier": "free_tier",
  "budget_approved": true,
  "error": null,
  "elapsed_ms": 12400,
  "receipt_summary": {
    "selected": {"worker":"pi:nim:bolt","total_score":0.91},
    "exclusions": [{"code":"paid_key_no_approve","evidence":"openrouter metered_paid"}],
    "capabilities": ["code_generation"],
    "missing_capabilities": []
  },
  "cooked": {
    "selected_skill": "software-development",
    "selected_command": null,
    "selected_hook": null,
    "workflow_loop": null,
    "gate_policy": "test|build|git-clean"
  },
  "ts": 1790000000
}
```

Hermes stores this in `/dashboard/data/lingonberry.json` (read by the dashboard, degraded gracefully when missing per existing Hermes rules) and surfaces it on the `/`, `/nina`, and `/research` routes.

### 4.3 Integration point B — Hermes → Lingonberry self-improving skills

Hermes runs a nightly analysis over the telemetry envelope and:

1. **Detects failure patterns** — e.g. `gate_passed == false` for `engineering_build` > 20% of runs; repeated `paid_key_no_approve` exclusions; research tasks with zero citations.
2. **Proposes skill patches** — writes updated SKILL.md files into `~/.lingonberry/harness/skills/` (the mini-harness seed skills: `architecture-first-build`, `deep-retrieval-brief`, `secure-review-constitution`, `systematic-debugging`) and into `~/.agent-skills/core/` where relevant.
3. **Re-indexes the skill router** — `~/.agent-skills/router/router.py build` rebuilds `~/.memory/skill_index/`, so `router.py find` and the preflight hook pick up the improved skills immediately.
4. **Updates routing rules** — Lingonberry `route` constraint-first filtering uses the updated `task_classes` and capability requirements (`ReceiptContent.capability_required`, `missing_capabilities`).

This is the "Hermes provides self-improving skills" half: skills are not static; they evolve from observed enforcement failures.

### 4.4 Integration point C — Ticket flow (Lingonberry overnight ↔ Hermes)

- Lingonberry `overnight` tickets (`pending_approval`) are mirrored to Hermes as pending tickets.
- Hermes dashboard shows pending tickets (`/research` or a dedicated view); the owner approves via Hermes UI or `POST /api/overnight/tickets/{id}/approve`.
- Approved ticket → `lingonberry-core run <ticket_prompt> --worktree --gate ... --approve`, linked by `ticket_id` / `parent_run_id`.
- Unattended/paid work without a ticket is blocked (E2).

### 4.5 Integration point D — Research gating (gpt-researcher + citations)

- `research_plan` tasks must have `cooked.selected_skill` == `gpt-researcher` (or `research`/`deep-retrieval-brief`).
- Lingonberry preflight rejects a `research_plan` close unless the run produced an artifact with citations and timestamps.
- Hermes verifies completeness on the `/research` route: report present, source count ≥ minimum, `proven / assumed / unknown` separated (per the `reproduce` skill contract). Incomplete → E4 ticket.

### 4.6 Integration point E — MCP as the single chokepoint

Register `lingonberry-router` MCP (already exposed: `lingonberry_route`, `lingonberry_discover`, `lingonberry_snapshot`, `lingonberry_self_config`, `lingonberry_run`, `lingonberry_fanout`) in all 7 client hosts (Claude, Codex, Opencode, Zed, Cline, Gemini, Cursor). Agents must call `lingonberry_run`/`lingonberry_route` instead of spawning CLIs directly. This makes L3 enforceable at the agent boundary.

---

## 5. Self-healing loop

### 5.1 Loop states

```
open ──► preflight_pending ──► ticket_approved ──► re_run ──► verified ──► closed
                                                       │
                                                       └─ (fail / max retries) ──► escalated
```

- **open** — an error class (E1–E4) is detected by the preflight hook, a gate, or Hermes telemetry analysis.
- **preflight_pending** — a Lingonberry overnight ticket is created (`status=pending_approval`) with the failing run's `receipt_id`, `task_class`, gate, and required skill.
- **ticket_approved** — owner approves (or Hermes auto-approves for free/local keys within `overnight_budget_usd`).
- **re_run** — `lingonberry-core run <ticket_prompt> --worker <w> --gate <g> --worktree [--approve]`, linked via `parent_run_id` and `fanout_group`.
- **verified** — gate passed, receipt valid, citations present (if research), Hermes marks complete.
- **closed** — ticket resolved; if a skill caused the failure, the skill is patched (integration point B) and re-indexed.
- **escalated** — loop exceeded `max_heal_retries` (default 3) → owner escalation with the full receipt and telemetry.

### 5.2 Error class → healing actions (concrete)

**E1 Missing preflight**
- Detect: `receipt_id == null` or preflight hook finds no router match.
- Heal: block dispatch; emit `REQUIRES_LINGONBERRY`; user runs `lingonberry-core route "<prompt>"` (dry-run, produces receipt) then `lingonberry-core run "<prompt>" --worker ... --gate ... --worktree`.
- Verify: receipt exists with `gate_passed == true`.

**E2 Missing ticket**
- Detect: `budget_approved == null/false` for paid/metered key, or `fanout_group`/`swarm` without ticket id, or `overnight_ticket_required` and no ticket.
- Heal: create `pending_approval` overnight ticket with cost-tier cap; block until approved; approved runs use `--approve` and `budget_approved == true`.
- Verify: ticket status `approved` and run `budget_approved == true`.

**E3 Wrong assumptions**
- Detect: agent output contains factual claims with no citations/sources; `cooked.selected_skill` not a research skill for a fact-heavy task; `reproduce` check fails on the agent's claim.
- Heal: flag the assumption; re-run with `research` / `gpt-researcher` + `deep-retrieval-brief`; require `proven / assumed / unknown` separation in output.
- Verify: Hermes claim_lint / citation check passes; report has sources + timestamps.

**E4 Incomplete research**
- Detect: `task_class == research_plan` and no report artifact / citation count below threshold / missing timestamps.
- Heal: re-run `research_plan` under `pi:nim:ultra`; attach `deep-retrieval-brief` skill; Hermes `/research` route shows incomplete until sources present.
- Verify: research report present with citations; Hermes marks research complete.

### 5.3 Self-improving skill loop (Hermes side)

```
failure detected → telemetry → Hermes analysis → skill patch → router.py build → Lingonberry route uses improved skill → fewer failures
```

Example: if E1 fires repeatedly for `engineering_build` because agents forget `--gate`, Hermes patches `architecture-first-build` to include `gate: ["test","build","git-clean"]` in its `cooked.gate_policy`, and the preflight hook starts requiring that gate automatically. The skill gets better without operator intervention; the operator only escalates when the loop can't converge.

---

## 6. Concrete artifacts (file map)

| File | Purpose |
|------|---------|
| `~/.lingonberry/steering/mandatory-router.policy.json` | Constitutional enforcement policy (section 3.1) |
| `~/.lingonberry/enforce/preflight_hook.py` | L2 preflight hook; blocks dispatch without a valid Lingonberry receipt |
| `~/.lingonberry/enforce/lingonberry-guard.sh` | L1 shell guard; refuses direct multi-agent CLI dispatch |
| `~/.lingonberry/enforce/self_heal.py` | Self-healing loop: detect → ticket → re-run → verify → close/escalate |
| `~/.lingonberry/enforce/telemetry_schema.json` | Schema for the Lingonberry → Hermes telemetry envelope (section 4.2) |
| `~/.agent-skills/router/router.py` (existing) | Skill/agent lookup; `router.py build` re-indexes after Hermes skill patches |
| `~/.lingonberry/harness/skills/*.md` | Seed skills Hermes improves (architecture-first-build, deep-retrieval-brief, secure-review-constitution, systematic-debugging) |
| `~/Developer/hermes-dashboard/dashboard/data/lingonberry.json` | Hermes ingest target for Lingonberry telemetry (graceful empty state when missing) |

---

## 7. Implementation order (minimal viable)

1. **Write the policy file** (`mandatory-router.policy.json`, `mode: "simulate"` first).
2. **Write the preflight hook** and wire it beside `router.py hook` on `UserPromptSubmit`.
3. **Register the Lingonberry MCP** in the 7 client hosts (single channel for agents).
4. **Wire Lingonberry → Hermes telemetry** (POST or write `lingonberry.json`; dashboard reads it gracefully).
5. **Switch policy to `mode: "enforce"`** — L1 guard + L2 hook + L3 receipt/gate gating active.
6. **Enable Hermes nightly analysis** → skill patches → `router.py build` → closed self-healing loop.

---

## 8. Verification criteria

- `lingonberry-core doctor` exits 0 and `discover` lists workers.
- Direct multi-agent `claude`/`codex` dispatch is refused by the shell guard.
- A `lingonberry-core run` without `--gate`/receipt is rejected; with `--gate test|build|git-clean --worktree` succeeds and records `gate_passed`.
- Fanout/swarm without an overnight ticket is blocked; with an approved ticket it runs.
- `research_plan` close without citations is rejected (E4); with a gpt-researcher report it passes.
- Hermes telemetry envelope lands in `/dashboard/data/lingonberry.json` and the dashboard degrades gracefully when absent.
- A repeated failure (e.g., missing gate) triggers Hermes → skill patch → `router.py build` → next run requires the gate automatically.
