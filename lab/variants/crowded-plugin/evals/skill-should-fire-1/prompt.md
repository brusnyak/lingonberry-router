---
runs: 3
max_turns: 4
allowed_tools: [Read, Glob, Grep, Skill]
tags: [skill, trigger, positive]
---

Our SQLite test suite passes locally most of the time, then fails intermittently in CI with "database is locked" when multiple threads write at once. How should we diagnose and fix it?
