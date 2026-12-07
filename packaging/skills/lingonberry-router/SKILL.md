---
name: lingonberry-router
description: "Use when starting debugging, refactoring, code review, security audits, planning, research, design, testing or deployment work, or a large read-only sweep, and before spawning a generic subagent. Looks up the owner's installed skill, command, hook, loop or agent that fits and can hand bounded work to a cheaper worker with a verification gate. Skip for chat, questions and one-line edits."
---

# Lingonberry Router

Two MCP tools from the `lingonberry-router` server do the work.

1. Call `lb_brief` once with the task in your own words. It returns at most 3 matches under 1.5 KB, or nothing. If it names a skill, load it via `lb_skill` (do not use raw file `Read` on `SKILL.md`) and follow it. If it returns nothing, continue normally.
2. For bounded, read-only or bulk subtasks, call `lb_run` with a gate command (a test, a build, or your own check). The worker runs in an isolated git worktree. Without a gate the result is only `unverified`, so re-run the gate yourself before reporting done.

Use `lb_fanout` for two or more independent subtasks and `lb_status` to see workers and key headroom. Keep judgement and edits in your own session.

## Delegating and being blocked
- Delegate with `lingonberry-core do "<task>"`; add `--read-only` for work that only reads.
- A block is an answer, not an obstacle: do not rephrase or reroute to get the same effect.
- Say what fired, give the exact command, propose a narrower rule, and continue independent work.
