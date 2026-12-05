---
runs: 3
max_turns: 4
allowed_tools: [Read, Glob, Grep, Skill]
tags: [skill, trigger, near-miss]
---

Our PostgreSQL analytics query takes 4 seconds on a 10M row table. Which composite B-tree index should we create to speed it up?
