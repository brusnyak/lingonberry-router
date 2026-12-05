---
runs: 3
max_turns: 4
allowed_tools: [Read, Glob, Grep, Skill]
tags: [skill, trigger, positive]
---

I have a flaky Python sqlite3 concurrency test that intermittently drops counter updates and throws OperationalError under load. Help me track down the root cause and stabilize it.
