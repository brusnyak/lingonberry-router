phase: marking
progress: true

# ISA — Slice B: Capability-based routing

## Ideal State

L3: The router always picks the cheapest worker capable of satisfying the task's required capabilities, never a hardcoded model ID.

L2: Declarative `~/.lingonberry/capabilities.json` defines per-worker capabilities and cost tiers; routing hard-filters by required capabilities, applies a cost-tier ceiling, and tie-breaks on score — verified by a vision-prompt routing test that never routes to a non-vision worker.

L1:
- A `capabilities.json` schema covers pi:nim models (ultra, super-vl, bolt, lightning), groq, google, openrouter and local CLI workers, each mapped to capabilities {reasoning, vision, coding, fast, cheap, orchestrator} and a cost tier {local, free, metered}.
- Routing replaces `preference_score()` as the primary driver: workers lacking any required capability are excluded outright (hard filter), workers above the configured cost-tier ceiling are excluded, and among remaining workers the existing score (preference + capabilities + headroom + prior) tie-breaks.
- Task-class capability policy comes from `capabilities.json` (task → required + preferred), falling back to the existing `derive_task_capabilities` defaults.
- Vision gate: a prompt containing vision keywords routes to a vision-capable worker and never to a worker lacking vision, regardless of score or prior preference.
- A `/capabilities` admin endpoint (or existing matrix endpoint) exposes the resolved worker→capability matrix for verification.
- `cargo test --locked` passes on the core; `lingonberry-core skills lint` passes; the vision routing assert passes.

## Anti-criteria

- Never route a vision-required task to a non-vision worker even if that worker has the highest preference score.
- Never hardcode a worker ID (e.g. always `pi:nim`) as the routing decision; capability fit and cost decide.
- Never send a metered/paid worker a request when `--approve` was not passed and paid keys require approval.
- Capabilities must not require per-provider hardcoded routing tables beyond model-id heuristics already present.

## Test Strategy

| Criterion | Falsifier / probe |
|---|---|
| capabilities.json schema loaded | `lingonberry-core run` read-only parses the file without error |
| Hard filter by required caps | vision prompt excluded workers lacking vision |
| Cost-tier ceiling | metered worker excluded when approval not granted |
| Tie-break on score | two capable workers, cheaper/higher-scored wins |
| Vision gate assert | unit test: vision prompt → vision-capable selection |
| cargo test --locked | full core test suite green |
| skills lint | `lingonberry-core skills lint` passes |

## Out of Scope

- Graph orchestration (Slice C), per-client adoption evals (Slice D), doc sync (Slice E).
- Per-worker RPM budgets, human checkpoints, nested graphs.
