# Minimal Feature Set: Make Agents Use Lingonberry for Non-Delegation Needs

**Context**: 299 skills indexed via BM25 (name/description/tags). Problems: duplicate results, irrelevant hits for "fnox secrets", 6–10 KB/search, Python embedding router misses 2/6 queries, no push hooks, run/fanout echoes large wrapped prompts.

---

## 1. Deduped & Scored Skill Search (Fixes: duplicates, relevance, size)

**Trigger**: `lingonberry_skills_search` or `lingonberry-core skills search` with any query  
**Output limit**: ≤ 1.5 KB (top 5 unique skills: id, name, 1-line description, score, source_kind)  
**Pass/Fail test**:
```bash
# Duplicates eliminated
lingonberry-core skills search "architecture" --limit 10 | jq '.results | length == (unique_by(.id) | length)'

# "fnox secrets" returns relevant skill in top 3
lingonberry-core skills search "read secrets safely with fnox" --limit 5 | jq '.results[0:3] | map(.name) | index("fnox") or index("secret") or index("keychain")'

# Response size
lingonberry-core skills search "tokio mutex" --limit 5 | wc -c  # ≤ 1500 bytes
```

**Implementation**: In `storage.rs::search_skills_fts`, dedupe by `id` before return; add `source_kind` boost (cold_vault > global > mini_harness); truncate description to 120 chars; return only `{id, name, description, score, source_kind}`.

---

## 2. Instant Fact/Command Lookup (Fixes: no hooks, large prompt echoes)

**Trigger**: `lingonberry-core fact "<query>"` or MCP `lingonberry_fact`  
**Output limit**: ≤ 500 bytes (single fact: command, flag, secret path, or one-liner)  
**Pass/Fail test**:
```bash
# Returns exact flag for pi proxy config
lingonberry-core fact "pi proxy bearer token flag" | jq -r '.fact' | grep -q "ROUTER_CALLER\|--caller\|lingonberry-core serve"

# Returns fnox secret slot pattern
lingonberry-core fact "fnox project secret slot format" | jq -r '.fact' | grep -q "fnox_proj:\|env_proj:"

# Size check
lingonberry-core fact "wal lock timeout guardrail" | wc -c  # ≤ 500 bytes
```

**Implementation**: New `fact` subcommand + MCP tool. Queries `routing_priors` + `runs_fts` + steering files for exact matches. Returns one structured fact: `{type: "flag|slot|guardrail|command", value: "...", source: "prior|steering|run_fts"}`. No prompt wrapping.

---

## 3. Proactive Steering Push via MCP Resource Subscriptions (Fixes: no push hooks)

**Trigger**: Agent subscribes to `lingonberry://steering/{task_class}` or `lingonberry://guardrails`  
**Output limit**: ≤ 2 KB per push (max 3 active rules)  
**Pass/Fail test**:
```bash
# Agent receives guardrail within 500ms of run start
# Simulated: subscribe, trigger run, verify push arrives
lingonberry-core serve & sleep 1
curl -s -H "Authorization: Bearer $TOKEN" \
  -X POST http://127.0.0.1:8799/mcp/subscribe \
  -d '{"resource": "lingonberry://guardrails", "filter": {"task_class": "debug_fix"}}' | jq '.ok == true'

# Push payload size
# (verify in daemon logs: push payload ≤ 2048 bytes)
```

**Implementation**: Add MCP resource subscriptions in `server.rs`. On `route`/`run` start, if active subscriptions match `task_class` or `error_signature`, push steering/guardrail diffs (from `skill_patch_proposals` + `steering/` files) via MCP `notifications/resources/updated`. Agent gets relevant rule *before* it acts.

---

## 4. Compact Receipt Mode for run/fanout (Fixes: large wrapped prompt echoes)

**Trigger**: `lingonberry-core run --compact` or MCP `lingonberry_run` with `compact: true`  
**Output limit**: ≤ 2 KB (receipt only: worker, gate result, artifact paths, tokens; no cooked prompt)  
**Pass/Fail test**:
```bash
# Compact output omits cooked_prompt, retrieval_sources, skill_block
lingonberry-core run "cargo test" --worker pi:nim --gate test --compact | jq 'has("cooked") | not and has("who") and has("artifacts")'

# Size check
lingonberry-core run "echo hello" --compact | wc -c  # ≤ 2048 bytes

# Full mode still works
lingonberry-core run "echo hello" | jq '.cooked != null'
```

**Implementation**: In `agents.rs::route_prompt_with_context` and `server.rs::dispatch_run_async`, add `compact` flag. When set: omit `cooked` from receipt, truncate `steering_rules` to 0, return only `{receipt_id, who, what.prompt_hash, what.task_class, why.routing_decision, artifacts, tokens_in, tokens_out, cognitive_mode}`.

---

## 5. Secret/Key Recipe Card (Fixes: "fnox secrets" missed, no hooks for recipes)

**Trigger**: `lingonberry-core recipe "<secret_task>"` or MCP `lingonberry_recipe`  
**Output limit**: ≤ 800 bytes (step-by-step: slot format, CLI command, trust requirement)  
**Pass/Fail test**:
```bash
# Returns exact fnox project secret pattern
lingonberry-core recipe "read project fnox secret in trusted workspace" | jq -r '.steps[]' | grep -q "fnox_proj:\|trust_workspace_dir\|--profile"

# Returns keychain slot format
lingonberry-core recipe "store NIM key in keychain" | jq -r '.steps[]' | grep -q "kc:nim:"

# Size check
lingonberry-core recipe "rotate groq key" | wc -c  # ≤ 800 bytes
```

**Implementation**: New `recipe` subcommand + MCP tool. Built-in recipes for: fnox project secrets, keychain slots, env_proj, store: slots, proxy token. Returns `{task: "...", steps: ["..."], prerequisites: ["trusted workspace", "fnox profile"], example: "lingonberry-core run ... --profile myproj"}`.

---

## 6. Past Failure One-Liner Recall (Fixes: Hermes recalls verbose, no push)

**Trigger**: `lingonberry-core recall "<error_or_task>" --oneline` or MCP `lingonberry_recall`  
**Output limit**: ≤ 300 bytes (single line: error_signature → pivot → worker)  
**Pass/Fail test**:
```bash
# Returns actionable one-liner for wal lock timeout
lingonberry-core recall "wal lock timeout" --oneline | jq -r '.recall' | grep -q "gather.*diagnostics.*gate.*test.*pi:nim"

# Size check
lingonberry-core recall "cargo test failed" --oneline | wc -c  # ≤ 300 bytes

# Empty when no relevant history
lingonberry-core recall "nonexistent error xyz" --oneline | jq '.recall == ""'
```

**Implementation**: In `hermes.rs::recall_similar_runs`, add `oneline` mode: return top 1 match formatted as `"{error_sig} → {pivot} → {worker} ({mode})"`. Truncate to 280 chars. MCP tool exposes same.

---

## Priority Ranking

| Rank | Feature | Solves | Effort |
|------|---------|--------|--------|
| 1 | Deduped & Scored Skill Search | Duplicates, relevance, size | Low (storage.rs change) |
| 2 | Compact Receipt Mode | Large prompt echoes | Low (flag + conditional serialization) |
| 3 | Instant Fact/Command Lookup | No hooks, need exact facts | Medium (new CLI + MCP tool) |
| 4 | Secret/Key Recipe Card | fnox/keychain missed, no recipes | Medium (new CLI + MCP tool) |
| 5 | Past Failure One-Liner Recall | Verbose Hermes, no push | Low (hermes.rs mode + MCP) |
| 6 | Proactive Steering Push | No push hooks | High (MCP subscriptions + daemon) |

---

## Acceptance Criteria (All Must Pass)

```bash
# 1. Search deduped & relevant
lingonberry-core skills search "architecture" --limit 10 | jq '.results | unique_by(.id) | length == .length'
lingonberry-core skills search "read secrets safely with fnox" --limit 5 | jq '.results[0].name | test("fnox|secret|keychain"; "i")'

# 2. Compact receipt ≤ 2KB
lingonberry-core run "cargo test" --worker pi:nim --gate test --compact | wc -c | awk '{exit ($1 > 2048)}'

# 3. Fact lookup ≤ 500B, exact
lingonberry-core fact "pi proxy bearer token" | wc -c | awk '{exit ($1 > 500)}'
lingonberry-core fact "fnox project secret" | jq -r '.fact' | grep -q "fnox_proj:"

# 4. Recipe ≤ 800B, actionable
lingonberry-core recipe "read project fnox secret" | wc -c | awk '{exit ($1 > 800)}'
lingonberry-core recipe "read project fnox secret" | jq -r '.steps[]' | grep -q "trust_workspace_dir"

# 5. Recall one-liner ≤ 300B
lingonberry-core recall "wal lock timeout" --oneline | wc -c | awk '{exit ($1 > 300)}'
lingonberry-core recall "wal lock timeout" --oneline | jq -r '.recall' | grep -q "gather.*test.*pi:nim"

# 6. Push subscription works (manual verify)
# Daemon logs show: "push to lingonberry://guardrails: 3 rules, 1.2KB"
```

---

## Non-Goals (Explicitly Excluded)

- Embedding/vector search (Python router already exists, not fixing here)
- Full skill body loading (stays lazy via `skills read`)
- Agent auto-invocation (agents must call tools explicitly)
- Dashboard/UI changes
- New database migrations (uses existing tables)