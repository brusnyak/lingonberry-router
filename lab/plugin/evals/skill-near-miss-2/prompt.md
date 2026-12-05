---
runs: 3
max_turns: 4
allowed_tools: [Read, Glob, Grep, Skill]
tags: [skill, trigger, near-miss]
---

My Python unit test for an HTTP webhook handler fails deterministically every single time because requests.post is not mocked. How should I mock it with unittest.mock?
