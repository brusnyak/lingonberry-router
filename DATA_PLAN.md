# Lingonberry Router — Data Plan for Future Development (2026-12-01)

Source of truth: code + verified behavior. This doc captures what exists, what's decided, and what needs decisions — so a future session can continue cleanly.

---

## 1. Existing Data Layer (verified)

| Asset | Location | Format | Notes |
|-------|----------|--------|-------|
| SQLite DB | `~/.lingonberry/router.db` | WAL mode | Runs, receipts, overnight tickets, skills catalog + FTS5 |
| Config | `~/.lingonberry/config.json` | JSON | `lingonberry_home()` in `config.rs` |
| API Token | `~/.lingonberry/api.token` | 0600 text | Bearer token for loopback API |
| Proxy Token | `~/.lingonberry/proxy.token` | 0600 text | fnox proxy key slot name |
| Keychain | macOS Keychain | `service=lingonberry-router` | Slots `kc:<provider>:<label>`, values never read by code |
| Skills catalog | `skills_catalog` table | SQLite | id (PK), name, description, tags_json, vault_path, skill_path, est_tokens, sha256, source_kind, payload_json |
| Skills FTS | `skills_fts` virtual table | FTS5 | id, name, description, tags — **dedup fixed this session** |
| Runs | `runs` table | SQLite | created_at ISO-8601 TEXT, state, worker, key_slot, model, provider, pid, elapsed, gate |
| Receipts | `receipts` table | SQLite | Cryptographic routing audit trail |
| Overnight tickets | `overnight_tickets` table | SQLite | Unattended run tickets |
| Kiro specs | `kiro_specs` table | SQLite | Spec manifests |
| Worktrees | `~/.lingonberry/worktrees/wt-<run_id>/` | git worktree | Per-run isolation |
| Memory | `~/.lingonberry/memory/MEMORY.md` | Markdown | Appended by `channels::append_shared_memory_note` |
| Steering rules | `~/.lingonberry/steering/*.md` | Markdown | Project-scoped rules |
| Logs | `~/.lingonberry/logs/` | Text | Runtime logs |

### Tables not yet in code (research only)
- `vector_index_meta` — freshness tracking stub (Component C in DATA_HYGIENE_RESEARCH.md)
- `memory_hashes` — markdown content-hash dedup (Component D)

---

## 2. What's Decided (non-goals & constraints)

| Decision | Source | Rationale |
|----------|--------|-----------|
| Skill search = BM25 FTS5, metadata-only | FEATURE_DESIGN.md §Non-Goals | No embedding/vector search; bodies lazy-loaded via `skills read` |
| No new DB migrations | FEATURE_DESIGN.md §Non-Goals | Uses existing tables only |
| No agent auto-invocation | FEATURE_DESIGN.md §Non-Goals | Agents call tools explicitly |
| Output cap ≤1.5 KB, top 5 unique skills | FEATURE_DESIGN.md Feature 1 | Prevent context bloat |
| source_kind boosting: cold_vault 1.35×, global 1.15×, mini_harness 1.05× | `storage.rs::search_skills_fts` | Precise cold-vault skills rank above generic duplicates |
| Key values never printed/logged/returned | SPEC-PLAN.md §Security audit | Only key slot names exposed |

---

## 3. Open Decisions Needed

### A. Nothing-accuracy fix (blocks eval gate)
7 of 31 eval queries return wrong results for `expect_nothing=true`:

| Query | Got | Expected | Root cause | Options |
|-------|-----|----------|------------|---------|
| `read secrets safely with fnox` | mac-checkup | nothing | fnox skills not indexed | (a) add fnox vault to config, (b) min-score threshold, (c) both |
| `fnox project secret slot` | secure-review-constitution | nothing | fnox skills not indexed | same |
| `bearer token` | design-system | nothing | common-token FTS match | min-score threshold |
| `pi proxy` | plugins | nothing | common-token FTS match | min-score threshold |
| `wal lock` | database-optimizer | nothing | common-token FTS match | min-score threshold |

**Recommendation:** (b) add a minimum BM25 score threshold below which results return empty, plus (a) index fnox vault if it exists. Decide before Feature 1 gate pass.

### B. Response size trim (blocks eval gate)
Max response 2288 bytes vs ≤1500 required. Output currently includes `payload_json`, `sha256`, `est_tokens`, `tags`, `skill_path`, `vault_path`.

**Recommendation:** Trim `search_skills_fts` output to `id`, `name`, `description`, `score`, `source_kind` only. Full fields remain available via `skills read`. Approve?

### C. Capability-based routing (Part 1, not Part 0)
Research doc `core/CAPABILITY_ROUTING_RESEARCH.md` has full Rust sketches (Patterns 1-2) but nothing is implemented. Currently routes by hardcoded model ID + headroom + `preference_score()`.

**Decision:** Implement now (Part 0 stretch) or defer to Part 1? The eval gate doesn't require it, but it's the "right sort of system" for planning-vs-execution routing the user asked about.

### D. Hygiene cron (Part 1, research only)
`core/DATA_HYGIENE_RESEARCH.md` has full design: 30-day retention, 7-day worktree prune, markdown content-hash dedup, launchd LaunchAgent. Not implemented.

**Decision:** Defer to Part 1. Not needed for skill-search reliability.

---

## 4. Recommended Work Order

Per `PLAN-injection.md` Part 0:

```
Feature 0: Dedupe FTS rows        ✅ Done (this session)
Feature 1: Eval set gate pass     ⚠️ Baseline run, needs fixes A + B
Feature 2: Verified command recipes   ❌ Recipe enum variant exists; no handler
Feature 3: brief(task) output ≤1.5KB  ❌ Not implemented
Part 1: Routing + hook work         ❌ After Part 0 passes
```

Each feature gates on `cargo test --locked` plus `python3 core/scripts/run_eval.py`.

---

## 5. Verification Commands (this session, all passed unless noted)

```bash
# Build
cd core && cargo build --release --locked   # clean

# Tests
cargo test --locked --lib                    # 95 passed, 0 failed

# Eval baseline (FAILS — nothing accuracy + response size)
cd ~/Developer/lingonberry-router
python3 core/scripts/run_eval.py

# Dedup spot check
./core/target/release/lingonberry-core skills search "architecture" --limit 20 \
  | python3 -c "import json,sys; d=json.load(sys.stdin); ids=[r['id'] for r in d['results']]; print(f'{len(ids)} results, {len(set(ids))} unique IDs')"
# → 12 results, 12 unique IDs (0 dupes)

# Response size
./core/target/release/lingonberry-core skills search "tokio mutex" --limit 5 | wc -c
# → 583 bytes (well under 1500 for typical queries)
```

---

## 6. Uncommitted Changes (pre-existing, not mine)

Per `NEXT-SESSION.md` warning: `core/src/{agents, channels, config, discovery, mcp, server, storage}.rs` + Swift UI files have uncommitted changes not made by this session. My only change: `core/src/storage.rs` (FTS dedup).

**Do not push** — requires explicit owner yes per standing approvals.

---

## 7. Questions for the Owner

1. Commit strategy: commit my dedup fix separately, or fold with the 7 pre-existing files?
2. Eval fix preference: min-score threshold (b) only, or also add fnox vault (a)?
3. Response size trim: approve trimming search output to id/name/description/score/source_kind?
4. Capability routing: implement now or defer to Part 1?
5. Writer narrative for new session: start with eval baseline (above), then features 1→3 in order?
