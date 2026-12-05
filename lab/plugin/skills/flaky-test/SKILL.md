---
name: flaky-test
description: Diagnose and fix intermittent, flaky SQLite concurrency and locking test failures (e.g., OperationalError database is locked, race conditions across threads, missing WAL mode or busy_timeout). Use when tests pass sometimes and fail intermittently under SQLite concurrent reads or writes.
---

# Flaky SQLite Test Remediation

When a SQLite-backed test fails intermittently or raises `database is locked` under concurrent threads or repeated runs:

1. **Reproduce deterministically**: Run the test suite repeatedly (e.g., `python3 test_store.py --repeat 10`) before editing code so you observe the failure mode directly.
2. **Inspect SQLite connection and transaction settings**:
   - Check whether `PRAGMA journal_mode=WAL` is enabled during database initialization.
   - Check `timeout` / `PRAGMA busy_timeout` (a zero or sub-second timeout causes immediate `OperationalError: database is locked` under contention).
   - Check whether read-modify-write sequences are non-atomic across threads instead of using a single atomic `INSERT ... ON CONFLICT DO UPDATE` or `BEGIN IMMEDIATE` transaction with a process/thread lock.
3. **Apply minimal root-cause fix**:
   - Configure `PRAGMA journal_mode=WAL;` and `PRAGMA busy_timeout=5000;` (with connection `timeout >= 5.0`).
   - Serialize or use atomic SQL statements inside `BEGIN IMMEDIATE` with retry on transient lock errors if needed.
   - Ensure all connections are closed cleanly (`with` context managers or explicit `close()`).
4. **Verify repeated passes**:
   - Re-run the test suite repeatedly (`python3 test_store.py --repeat 10`) and confirm all iterations pass with zero failures.
   - If asked to record verification results, write a concise summary starting with `PASS` to `verify.txt`.
