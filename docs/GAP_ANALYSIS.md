# Lingonberry Router — Senior-Dev Gap Analysis

> Historical assessment. See [the current reliability evidence and release checks](STUDIO-NEXT.md)
> and [what Lingonberry owns](VISION.md#what-lingonberry-owns) for the active direction.

## What's solid (production-ready)
- Local-first architecture: <1.5 KB briefs, worktree isolation, gates, receipts, keychain secrets, reversible cold vault
- FTS5 BM25 skill selection: fixture eval 100% top-1/top-3, 0 false positives
- 5-tool lean MCP surface (anti-bloat guardrail intact)
- Multi-agent support: Claude, Codex, OpenCode (now wired), OMP, Cline, kilo + custom_agents escape hatch
- Adaptive providers: `provider add` CLI + `known_provider()` catch-all for any OpenAI-compatible endpoint
- All tests green: 277 passed (1 pre-existing unrelated sandbox seatbelt env failure)

## What's lacking (from a senior-dev perspective)

### 1. Reliability: lb_fanout stalls at execution cap (BLOCKER)
Three `lb_fanout` runs to pi:nim hit the 120s `execution_cap` with no output and `not_run` state.
This blocks parallel execution — the core differentiator of `lb_fanout`. Needs investigation of why
read_only NIM runs aren't producing output before the cap. Related: the `deadline_vs_stall` test
passes but only tests single-run watchdog, not fanout batch dispatch.

### 2. Suggestion quality: real-catalog eval at 82% top-1
The fixture eval (100%) uses tuned aliases; `real_catalog_eval.py` shows brittle keyword matching on
paraphrases (e.g. "what price should I charge" → expected `founder-pricing`, got unrelated hits).
My `cook_prompt()` rewrite is now data-driven from skill metadata (aliases, tags, negative_triggers,
gate), which helps `route`/`do` cooked prompts. But `brief`/FTS5 selection still uses the same BM25
path — needs synonym expansion or the NIM reranker enabled by default with lexical fallback.

### 3. Skill catalog coverage: 4 mini-harness skills vs hundreds installed
Only `architecture-first-build`, `deep-retrieval-brief`, `secure-review-constitution`,
`systematic-debugging` ship in the mini-harness. Hundreds more exist across `~/.claude/skills`,
`~/.codex/skills`, `~/.agents/skills`, etc. The catalog indexes them but suggestion quality depends on
their frontmatter quality (aliases/tags). Many SKILL.md files lack complete frontmatter.

### 4. CLI ergonomics
- `--read_only` vs `--read-only` inconsistency (clap accepts only kebab-case; snake_case errors)
- `lb` bash wrapper hardcodes `freehand mcp call lingonberry` — not adaptive to the calling agent
- `provider add` requires `--base-url` for unknown providers; no interactive menu-bar form yet

### 5. Missing vision features (per VISION.md)
- Session transcript analysis: not implemented
- Bundles as first-class objects (skill + command + hook + loop + gate): not implemented
- Per-project adaptation / core-set curation: not implemented

### 6. Code maintainability
- `server.rs` is 8,978 lines — monolithic, hard to modify safely
- `deadline_vs_stall` revealed two code paths (hermes watchdog vs server watchdog) using different
  failure class names (`execution_timeout` vs `execution_cap`) — consistent now but fragile

## Competitor comparison

| Competitor | Does better than Lingonberry | Lingonberry does better | Should Lingonberry adopt |
|------------|------------------------------|-------------------------|--------------------------|
| **mcp-wire** (andreagrandi/mcp-wire) | Guided interactive install wizard; detects all AI tools; single CLI for all MCP servers | Self-config is reversible + idempotent + logs; 5-tool lean surface | Interactive `self-config --wizard` mode; better target detection reporting |
| **open-llm-router** (abhi1693/open-llm-router) | Dynamic provider registration via API; `model: auto` routing; runtime metrics | Worktree isolation + gates + receipts + keychain; local-first (no egress) | `model: auto` fallback routing; runtime dispatch metrics dashboard |
| **llm-adaptive-router** (PyPI) | Vector search + LLM fine-grained selection; learns from feedback | BM25 + abstention floor (no false positives on chatter); worktree gates | Enable NIM reranker by default with lexical fallback; synonym expansion from aliases |

## Recommended priority
1. Fix `lb_fanout` pi:nim stall (blocks parallel execution — the core feature)
2. Enable NIM reranker by default for `brief` with lexical fallback (improves 82% → higher)
3. Interactive `self-config --wizard` (mcp-wire pattern) for one-command agent wiring
4. `model: auto` routing fallback when explicit model fails
5. Session transcript analysis + bundles (VISION.md phase 2)

