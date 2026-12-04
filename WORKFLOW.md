# Lingonberry Router — Workflow & Invocation Guide (2026-12-01)

Companion to `ARCHITECTURE_STATE.md`. Concrete commands for planning, execution, and skill lookup.

---

## 1. Mental Model

Lingonberry is **constraint-first routing**, not "pick the fastest model." The flow:

```
prompt → classify task → filter workers (capability + cost + approval) → score → dispatch → verify gate → record receipt
```

You invoke through `lingonberry-core` (the static Rust binary), never by calling a worker's internal subagent directly. Lingonberry enforces key isolation, gates, receipts, and escalation.

---

## 2. Prerequisites (one-time)

```bash
cd ~/Developer/lingonberry-router/core
cargo build --release --locked          # produces target/release/lingonberry-core
./target/release/lingonberry-core init --yes   # config, token, mini-harness, pi proxy
./target/release/lingonberry-core doctor       # read-only health check
```

Config lives at `~/.lingonberry/config.json`; token at `~/.lingonberry/api.token` (0600).

---

## 3. Planning Workflow (orchestrator)

Use for decomposition, spec verification, and deciding *what* to build before dispatching execution.

### Step A — Dry-run routing receipt (no model call, no execution)
```bash
./target/release/lingonberry-core route "Refactor the auth middleware" \
    --worker claude \
    --phase plan \
    --gate test
```
Output: a JSON routing receipt with selected worker, model, exclusions, alternatives, and abstention reason. Review before executing.

### Step B — Execute (orchestrator picks worker)
```bash
./target/release/lingonberry-core run "Plan the Q1 refactor" \
    --worker claude \
    --gate build \
    --approve
```

### Step C — Fanout across workers (parallel, all keys)
```bash
./target/release/lingonberry-core fanout \
    "Review this PR for security" \
    "Review this PR for performance" \
    "Review this PR for correctness" \
    --worker pi:deepseek \
    --model deepseek-chat \
    --gate test
```

---

## 4. Execution Workflow (fast/cheap executor)

For parallel fanout / DAG branches with disjoint `path_globs` + gate checks.

| Executor | Model | Best for |
|----------|-------|----------|
| `pi:deepseek` | `deepseek-chat` | Coding, fast turns |
| `pi:nim` | `nvidia/nemotron-3.5-bolt-e4b` | Coding, low latency |
| `pi:nim` | `nvidia/nemotron-3.5-super-vl-120b-a12b` | Vision + reasoning |
| `pi:groq` | `llama-3.3-70b-versatile` | General, cheap |

```bash
# Single task to a specific worker
./target/release/lingonberry-core run "Fix the timeout bug" \
    --worker pi:deepseek \
    --model deepseek-chat \
    --gate test

# Same prompt to N workers in parallel (NIM pool rotates keys)
./target/release/lingonberry-core fanout "Summarize this doc" "Summarize this doc" \
    --worker pi:nim \
    --model nvidia/nemotron-3.5-bolt-e4b
```

---

## 5. Skill Lookup (pre-delegation context)

Before delegating, check what skills exist and pick the right one.

```bash
# Search skills (top 5 unique, ≤1.5 KB target)
./target/release/lingonberry-core skills search "architecture" --limit 5

# Read one skill body on demand (lazy, no context bloat)
./target/release/lingonberry-core skills read architecture-designer --max-bytes 800

# Index skill vaults (refresh catalog)
./target/release/lingonberry-core skills index
```

Output fields: `id`, `name`, `description` (truncated to 120 chars), `score`, `source_kind`, `sha256`, `skill_path`, `vault_path`, `est_tokens`, `tags`.

---

## 6. Task Class → Skill → Gate Mapping

| Task class | Skill | Gate | Example invocation |
|------------|-------|------|-------------------|
| `engineering_build` | architecture-first-build | build | `run "..." --gate build` |
| `debug_fix` | systematic-debugging | test | `run "..." --gate test` |
| `security_audit` | secure-review-constitution | gitleaks | `run "..." --gate gitleaks` |
| `research_plan` | deep-retrieval-brief | none | `run "..."` (no gate) |
| Default | general_synthesis | — | `run "..."` |

The router auto-detects task class via `cook_prompt()` (BM25 keyword matching). You can override with `--worker` / `--gate`.

---

## 7. MCP Invocation (agent-native)

Add to your MCP client config:
```json
{
  "mcpServers": {
    "lingonberry-router": {
      "command": "lingonberry-core",
      "args": ["mcp"]
    }
  }
}
```

Exposed tools: `lingonberry_route`, `lingonberry_discover`, `lingonberry_snapshot`, `lingonberry_self_config`.

Example (agent calls tool explicitly):
```
lingonberry_route({ prompt: "Refactor auth", worker: "claude", gate: "test" })
```

---

## 8. Worktree Isolation (per run)

```bash
./target/release/lingonberry-core run "..." --worktree
```
Creates a git worktree under `~/.lingonberry/worktrees/wt-<run_id>/`. Dispatch prepares the worktree, prints the diff, waits for approval (`--approve`), then applies. No writes without a visible patch.

---

## 9. What NOT to Do

- **Don't** invoke a worker's internal subagent directly. Use `lingonberry-core run|fanout|route`.
- **Don't** expect embedding/vector search — not implemented; skill search is BM25 FTS5 only.
- **Don't** expect agent auto-invocation — agents call tools explicitly.
- **Don't** print or log key *values* — only key slot names (e.g., `NIM_1`).

---

## 10. Quick Reference Card

```
# Health
lingonberry-core doctor

# What can it do?
lingonberry-core discover

# Plan (dry run)
lingonberry-core route "<prompt>" --worker claude --gate test

# Execute
lingonberry-core run "<prompt>" --worker pi:deepseek --gate test --approve

# Fanout
lingonberry-core fanout "<p1>" "<p2>" --worker pi:nim

# Skill context
lingonberry-core skills search "<query>" --limit 5
lingonberry-core skills read <skill> --max-bytes 800

# MCP bridge
lingonberry-core mcp
```