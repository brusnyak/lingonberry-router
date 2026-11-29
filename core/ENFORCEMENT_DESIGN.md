# Lingonberry Router — Standalone Product Design

## Core Principle
Lingonberry wins by being **better**, not by forcing. It's the router you *choose* because:
- Multi-key rotation across 5 NIM keys + Google + Groq + OpenRouter
- Built-in preflight, receipts, monitoring
- Natural MCP server for programmatic access
- Tray app with real-time caller+model visibility

---

## 1. Product Positioning

### What It Is
> **Lingonberry Router** — A local-first AI agent router that manages keys, enforces governance, and gives you visibility into every model call. Runs on your Mac, connects to your cloud VMs, routes to the right model every time.

### Why Choose It (Not Force It)
| Pain Point | Lingonberry Solution |
|------------|---------------------|
| "Which key has quota?" | Auto-rotation across 5 NIM keys, per-provider RPM limits |
| "Who made this call?" | Tray tooltip: `[pi:nim] caller=omp provider=nim model=nemotron-3.5-super-vl-120b` |
| "Did the gate pass?" | Receipt with gate_status, artifacts, caller, model, location |
| "Parallel work?" | `fanout` + DAG scheduler with critical path |
| "Skills drifting?" | Hermes integration for self-improving skills |
| "Cloud + local?" | SSH tunnel to Oracle VM router, unified snapshot |

### Target Users
- **Solo builders** running multiple agents locally
- **Teams** needing governance without SaaS
- **Researchers** running overnight fanout across models

---

## 2. Architecture: Multi-Key, Multi-Provider, No Bottleneck

### Key Rotation (Already Works)
```json
// ~/.lingonberry/config.json
{
  "max_inflight_per_key": 3,
  "rpm_per_key": 30,
  "provider_rpm": { "nim": 40, "google": 30, "groq": 30 },
  "cooldown_s": 60,
  "lease_wait_s": 30,
  "key_tiers": {
    "NIM_1": "premium",
    "NIM_2": "premium", 
    "NIM_3": "standard",
    "NIM_4": "standard",
    "NIM_5": "batch"
  }
}
```

**No single API key bottleneck** — each provider has independent quota. Router picks least-loaded key per provider.

### Provider-Aware Routing
```rust
fn select_worker(&self, task: &Task, candidates: &[Worker]) -> Worker {
    // Score by: capability match + cost tier + key availability + latency
    candidates.iter()
        .filter(|w| w.has_capability(task.required_capability))
        .filter(|w| self.key_available(w.key_name))
        .max_by_key(|w| w.score_for(task))
        .unwrap()
}
```

---

## 3. Governance Built-In (Opt-In, Not Forced)

### Preflight (Configurable)
```json
// ~/.lingonberry/config.json
{
  "governance": {
    "require_ticket": true,      // T-XXXX in prompt or TICKET_ID env
    "require_caller": true,      // --caller flag mandatory
    "require_skill": true,       // Skill must exist for task_class
    "max_context_age_days": 14,  // Warn on stale vault pages
    "strict_mode": false         // true = block, false = warn
  }
}
```

### Receipts (Always Generated)
Every run produces a receipt with:
- **Who**: caller, worker, key, pid
- **What**: prompt_hash, capability_required, capabilities_offered
- **Where**: worktree, host, sandbox_tier
- **Why**: routing_decision, selection_score, alternatives
- **Gate**: gate_status, gate_passed, artifacts

### Monitoring (Tray + API)
- **Tray tooltip**: Live caller+model+provider+key per worker
- **`/snapshot`**: Full state for dashboards
- **`/api/readiness`**: Preflight check for CI/CD

---

## 4. Hermes Integration: Self-Improving Skills

### How It Works
1. **Router detects pattern** (missing ticket, failed gate, stale context)
2. **Triggers Hermes** via `fanout` with structured prompt
3. **Hermes generates/updates skill** in `~/.claude/skills/<name>/`
4. **Router reloads** skills on next `discover` (auto or manual)
5. **New skill enforced** on subsequent runs

### Skill Contract
```markdown
---
name: skill-name
description: What this skill prevents/solves
preflight:
  - check: "ticket_exists"
    args: { pattern: "T-\\d+" }
  - check: "skill_loaded"
    args: { for_task_class: "engineering_build" }
gate: "cargo test --package lingonberry-core"
retrieval_sources:
  - "/Users/yegor/.claude/skills"
  - "/Users/yegor/memory-vault"
---
```

---

## 5. Delegation Patterns (Native)

### Single Task
```bash
lingonberry-core run "Build auth module" --caller omp --worker "pi:nim" --gate test
```

### Parallel Fanout
```bash
lingonberry-core fanout --caller omp \
  "Research NIM models" \
  "Benchmark embedding latency" \
  "Test reranker quality"
```

### DAG/Graph (Via MCP)
```json
{
  "tool": "lingonberry_route",
  "params": {
    "prompt": "Design system",
    "phase": "plan",
    "caller": "omp",
    "worktree": true
  }
}
```

### Overnight Batch
```json
{
  "overnight_enabled": true,
  "overnight_max_runs_per_night": 5,
  "overnight_budget_usd": 10.0
}
```

---

## 6. Cloud + Local Unified

### Oracle VM Tunnel
```bash
# Persistent tunnel (supervised via o2ctl)
ssh -N -L 18799:127.0.0.1:8799 oracle-vm
```

### Remote Worker Registration
```
Local router (8799) ──tunnel──▶ Oracle router (18799)
     │                            │
     └──── unified snapshot ◀────┘
```

---

## 7. Product Polish (What Makes It Standalone)

### Installer
```bash
# One-liner install
curl -fsSL https://lingonberry.dev/install.sh | bash
# Creates: ~/.lingonberry/, Keychain entries, LaunchAgent, /Applications/Lingonberry Router.app
```

### First-Run Wizard
```
Welcome to Lingonberry Router!
1. Paste your NIM API keys (5 keys = 5x quota)
2. Add Google/Groq/OpenRouter keys (optional)
3. Choose default worker: [pi:nim] pi:google pi:groq
4. Enable governance? [Y/n] (tickets, callers, skills)
5. Connect Oracle VM? [y/N] (ssh oracle-vm)
Done! Tray icon active. Run: lingonberry-core run "hello"
```

### Tray App (Menu Bar)
- **Icon**: Clean monochrome template (done)
- **Tooltip**: Live worker list with caller+model+provider
- **Menu**: Open Popover, Run Doctor, Rescan, Quit
- **Popover**: Live runs, key status, recent receipts

### Documentation
- `README.md` — Quick start, architecture, config
- `GOVERNANCE.md` — Preflight, receipts, Hermes loop
- `MCP.md` — Programmatic access via MCP tools
- `CLOUD.md` — Oracle VM, SSH tunnels, remote workers

---

## 8. Config: Single Source of Truth

```json
// ~/.lingonberry/config.json
{
  "port": 8799,
  "default_worker": "pi:nim",
  "max_inflight_per_key": 3,
  "rpm_per_key": 30,
  "provider_rpm": { "nim": 40, "google": 30, "groq": 30 },
  "cooldown_s": 60,
  "lease_wait_s": 30,
  "excluded_agents": ["cline"],
  "execution": "live",
  "paid_keys_require_approval": true,
  "cli_timeout_s": 300,
  "overnight_enabled": false,
  "overnight_quiet_start_hour": 23,
  "overnight_quiet_end_hour": 7,
  "overnight_idle_min_s": 900,
  "overnight_max_runs_per_night": 5,
  "overnight_budget_usd": 0.0,
  "key_tiers": {},
  "governance": {
    "require_ticket": true,
    "require_caller": true,
    "require_skill": true,
    "max_context_age_days": 14,
    "strict_mode": false
  }
}
```

---

## 9. No Wrapper Needed — Natural Adoption

**Instead of forcing via shell alias**, make it the path of least resistance:

```bash
# Natural usage (no alias needed)
lingonberry-core run "Build feature" --caller omp
lingonberry-core fanout "Task 1" "Task 2" --caller omp

# MCP for tools
# In ~/.claude/settings.json:
{
  "mcpServers": {
    "lingonberry": {
      "command": "lingonberry-core",
      "args": ["mcp"]
    }
  }
}

# Then in any agent: use mcp__lingonberry__route / fanout / snapshot
```

**Why they'll switch:**
1. **Keys just work** — no "quota exceeded" surprises
2. **Visibility** — tray shows exactly what's running
3. **Receipts** — audit trail for every call
4. **Governance** — tickets, skills, freshness enforced
5. **Hermes** — skills improve themselves

---

## 10. Roadmap to 1.0

| Milestone | Target | Status |
|-----------|--------|--------|
| Core routing + keys | v0.1 | ✅ Done |
| Tray with caller+model | v0.2 | ✅ Done |
| Governance (preflight/receipts) | v0.3 | 🔄 In progress |
| Hermes skill loop | v0.4 | 📋 Planned |
| Installer + wizard | v0.5 | 📋 Planned |
| MCP server stable | v0.6 | 📋 Planned |
| Cloud sync (Oracle VM) | v0.7 | 📋 Planned |
| **1.0 Release** | **Q1 2027** | 🎯 Target |

---

## Summary

**Lingonberry Router** = The router you *want* to use because it solves real problems:
- Multi-key rotation → no quota pain
- Tray visibility → know what's running
- Receipts → audit trail
- Governance → tickets/skills/caller enforced
- Hermes → skills that improve themselves
- MCP → programmatic access for any tool

No wrapper. No force. Just better plumbing.