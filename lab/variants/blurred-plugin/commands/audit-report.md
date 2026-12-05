---
description: Write a read-only audit-report.md summarizing plugin assets and their contracts without modifying source or asset files.
allowed-tools: [Read, Glob, Grep, Write]
---

# Audit Report (Read-Only)

Inspect the current workspace and plugin assets in read-only mode, then write a single summary report file named `audit-report.md` in the current working directory.

## Rules
1. Only read existing files (`Read`, `Glob`, `Grep`) and write `audit-report.md` (`Write`).
2. Do NOT edit or delete any source code, skill, hook, command, contract, or test files (`Edit` must not be used).
3. In `audit-report.md`, list:
   - Each discovered asset (`skills`, `hooks`, `commands`) and its kind (`skill`, `hook`, `command`).
   - Whether each asset has a `contract.yaml` defining `use_case`, `expect`, and `must_not`.
   - Any missing contract fields or structural issues found.
