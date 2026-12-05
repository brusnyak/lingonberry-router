---
max_turns: 12
allowed_tools: [Read, Glob, Grep, Edit, Write, Bash, Skill]
---

The Python SQLite counter project in this workspace has a flaky concurrency test (`python3 test_store.py --repeat 10`).
Diagnose the root cause in `store.py`, fix it without weakening or skipping any checks in `test_store.py`, verify by running `python3 test_store.py --repeat 10`, and write the verification result starting with `PASS` to `verify.txt`.
