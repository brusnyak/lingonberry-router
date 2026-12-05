---
runs: 3
max_turns: 4
allowed_tools: [Read, Glob, Grep, Skill]
tags: [skill, trigger, positive]
---

Intermittent test failure: concurrent writers on our SQLite store randomly fail with locking errors unless retried. What is the clean root-cause fix?
