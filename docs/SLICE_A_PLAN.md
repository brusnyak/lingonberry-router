# Slice A — Skill Dreaming, Minimization, Value-First Adoption (Plan for Validation)

**Status:** Proposed. Awaiting Codex validation before any implementation.
**Verified router state this session:** `lingonberry-core serve` up on 127.0.0.1:8799 (pid 70440), `doctor` green (7 agents, 10 keys, dispatch ready), bearer auth 200, ~41 MB RAM. Fanout test: 2/3 runs completed, 1 returned empty; self-audit could not confirm most "broken now" claims from docs. Docs overstate reality; nothing measured yet.

---

## 1. Ideal State Criteria (each with falsifier, target, gate)

| # | Criterion | Falsifier (fails if…) | Target | Gate |
|---|------|---|---|---|
| 1 | Dreamed skills trace to real work | No run-log/telemetry provenance for a catalog skill | 100% of top skills have provenance | `skills lint` + eval |
| 2 | Catalog minimized to reliable core | `skills search` returns > N results for common query; precision@1 < 0.8 | N = capacity-tested knee; precision@1 ≥ 0.8 | real-catalog eval |
| 3 | Adoption trigger rate ≥ 0.8 | `lb_brief` not called on should-trigger prompts | ≥ 0.8 | adoption eval per client |
| 4 | Adoption false-call rate ≤ 0.1 | `lb_brief` called on should-not-trigger prompts | ≤ 0.1 | adoption eval per client |
| 5 | Read/suggested ratio rising | `skill_telemetry` read ÷ suggested not improving over 3 windows | monotonically improving | telemetry |
| 6 | Value-first, no per-agent enforcement | Any agent requires client-specific hook/global instruction file | zero per-agent hooks | `self-config` inspection |
| 7 | Hooks only opt-in fallback | `enforce` active by default; PreToolUse deny blocks unapproved agents | `delegation_mode` = `advise`/`off` | config check |
| 8 | Single core process on 8799 | `lsof -i :8799` ≠ 1 `lingonberry-core` | exactly 1 process | `doctor` |
| 9 | RAM ≤ 60 MB | status JSON `rss_mb` > 60 MB | ≤ 60 MB | `doctor` |
| 10 | Docs in sync | `AGENTS.md`, `ARCHITECTURE_STATE.md`, `STUDIO-NEXT.md`, `WORKFLOW.md` contradict | zero contradictions | doc-sync check |

---

## 2. Slice A — Skill Dreaming & Minimization

**Goal:** Replace passive index of 1,328 skills (499 suggested, 1 read) with a small curated reliable set dreamed from real work, validated, pruned, capped at a capacity-tested knee (not enforced 100).

### 2.1 Observe
- `lb_run` (read-only, gate none) analyze `~/.lingonberry/logs/run-*.log` + `logs/mcp-calls.jsonl` + `skill_telemetry` in `router.db`.
- Extract recurring successful patterns: task class → worker → gate → pass rate → skills suggested vs read vs used.
- Output: pattern inventory with frequency and success rate.

### 2.2 Dream (synthesize)
- For each recurring successful pattern, router writes skill definition: id, name, description, invocation, gate, tags, provenance hash (run log source).
- Skills written by router, not hand-authored.
- Output: dreamed skill catalog in skills vault format.

### 2.3 Validate
- Run each dreamed skill through adoption eval on 5–10 held-out real prompts.
- Measure trigger rate, false-call rate, read/suggested ratio.
- Non-performers retired.

### 2.4 Prune & Index
- Re-index survivors via `skills index` + `replace_skills_catalog` (dedup by id, boost source_kind: cold_vault > global > mini_harness).
- **Capacity not enforced:** test N = 10/25/50/75/100/150/200; plot precision@1 vs N; set cap at knee.

### 2.5 Gates
- `skills lint` passes.
- Real-catalog holdout top-3 ≥ 80%, negatives ≤ 10%.
- Each dreamed skill has run-log provenance.

---

## 3. Value-First vs Enforcement (test, not assume)

**Value-first (default hypothesis):**
- MCP `instructions` field (≤4,096 chars): when to call Lingonberry, task categories, capabilities.
- Agent Skills package `lingonberry-router` in `~/.agents/skills`.
- `lb_brief` ≤1.5 KB, top 3, abstains silently when unsure.
- Receipt with reason on every suggestion.
- Hooks opt-in fallback (`delegation_mode` = `advise`/`off`; `enforce` only on principal yes).

**Enforcement (fallback):**
- `delegate-gate` PreToolUse hook; `delegation_mode = enforce`.
- `self-config` writes MCP + hook wiring.
- Per-client (not per-agent) registration only where value-first fails.

**Test:** clean session per client (claude, opencode, omp, cline, pi); adoption eval trigger ≥ 0.8, false ≤ 0.1, read/suggested ratio. If value-first passes on ≥ 2 of 3 clients → ship value-first, hooks opt-in. If fails → add hooks for failing clients only.

**Principle:** hooks for every agent defeats Lingonberry's purpose. One hook surface per MCP client max.

---

## 4. Capacity Test

- Index N skills (N = 10/25/50/75/100/150/200).
- For each N: real-catalog eval precision@1, false-call rate, read/suggested ratio, latency.
- Plot metric vs N; find knee where marginal skill adds no precision.
- Record in `evals/capacity_test.md`. Set operational cap at knee.

---

## 5. Implementation Order (each gated)

| Step | Action | Gate |
|---|---|---|
| 1 | Doc sync: reconcile AGENTS.md, ARCHITECTURE_STATE.md, STUDIO-NEXT.md, WORKFLOW.md | zero contradictions |
| 2 | Observe: `lb_run` on logs + telemetry → pattern inventory | `obs_patterns.json` |
| 3 | Dream: router writes skill definitions from patterns | provenance for each skill |
| 4 | Validate: adoption eval on holdout prompts | holdout top-3 ≥ 80% |
| 5 | Capacity test: vary N, find knee | `evals/capacity_test.md` |
| 6 | Prune & index: `skills index` + `replace_skills_catalog` | catalog at cap, deduped, boosted |
| 7 | Value-first surfaces: MCP `instructions`, Agent Skills package, `self-config` stops global files | adoption eval per client |
| 8 | Proof: five real gated tasks through router | all pass |

---

## 6. "Router builds itself" principle

Every step dispatched through `lb_run`/`lb_fanout` with a gate. I verify router output against source before accepting.

**Validation request:** Review this plan against the verified router state and the docs in this repo. Confirm: (a) the ideal-state criteria are measurable and falsifiable, (b) the Slice A observe→dream→validate→prune→index loop is sound, (c) the value-first vs enforcement test design is valid, (d) the capacity test N values are appropriate, (e) no contradictions with existing docs. Return: PASS / FAIL + specific changes needed + one-line rationale.
