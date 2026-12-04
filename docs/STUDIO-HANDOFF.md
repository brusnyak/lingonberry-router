# Handoff: make delegation reliable

Task for the builder: fix delegation before adding features.

## Observed (local router database, 7 days to 4 Dec 2026)
- 473 runs: 344 done, 71 failed, 53 blocked, 5 escalated.
- Only 11 done runs have a passed gate.
- 53 errors: "destructive prompt requires owner approval" (likely the blocked runs).
- 14: pi exit 1, "mapping values are not allowed in this context" (YAML parse).
- 12: stall_timeout 120s without gate or output.
- 6: codex exit 1 (PATH alias warning, not permitted). 4: empty content at max_tokens=8192.
- 3: sandbox_apply not permitted. 2: 401 missing bearer token. 2: provider 502/404.
- Earlier report: MCP fanout ignored worker=pi:nim; 4/4 failed (google 401, groq 404).
- /health and doctor report ok throughout.

## CI
- main run 47142547027: only the macOS SwiftUI job failed, because no hosted runner picked it up. Rerun before treating as a code fault.

## Acceptance
1. Each failure class above has a failing test first, then a fix.
2. done requires a gate result; ungated output is reported as unverified.
3. An explicit worker or model is honoured by CLI, MCP run and MCP fanout, or rejected.
4. Destructive-word guard does not block read-only prompts that merely mention such words.
5. doctor reports 24h success rate per worker and fails when a configured worker cannot answer.
6. 50 consecutive mixed smoke runs: at least 48 succeed; every failure has a classified reason.

## Context goal (after 1-6)
- Brief under 1.5 KB; skills and commands loaded on demand.
- Measure client start-up tokens with and without the router.

## Rules
- No new features, schedulers or providers until acceptance passes.
- cargo test --locked must pass. Never print key values.

## Product goals (owner, 4 Dec 2026)
1. Delegation: one clean path to every worker and skill; the caller sees who ran, which model, and the gate result.
2. No lost drafts: each write task ends as applied (branch, test, diff), rejected with a reason, or queued for one decision. A draft file alone is not an outcome.
3. Context: follow https://www.anthropic.com/engineering/effective-context-engineering-for-ai-agents
   - minimal, non-overlapping tool set; lightweight identifiers, loaded just in time
   - structured notes outside the context window; clear old tool results
   - workers get a small packet and return a short summary
4. One memory shared by all agents: plain files in git. Do not depend on one vendor's memory.
5. After 1-3 work: reduce what clients load at start, including natively loaded skills and agents (move them out of native folders and serve them through the router).

## Unmerged work needing a decision
- Branch wip/agent-ladder-tray: context-aware destructive check, agent ladder and tray changes.
  It fails `reference_data_never_bypasses_destructive_instruction_guard`, because destructive
  prompts on free workers no longer need approval. Do not merge until the policy is explicit
  and the test matches it.
