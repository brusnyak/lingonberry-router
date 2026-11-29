# OpenCode session: find and fix Lingonberry load (2026-11-28)
Work only in ~/Developer/lingonberry-router. Open a ticket first (~/.claude/scripts/ticket). No push, no deploy, no restart without owner yes.
First: another agent session was editing core/ (8 modified files, uncommitted). Confirm it has ended before editing.

## Observed (ps, 2026-11-28 ~09:55)
- Two `lingonberry-core run --worker pi:nim` jobs (callers p0-readonly, p0-destructive), parent Claude session.
- Their shell steps ran `find / -name agents.rs` (51% CPU) and `grep -rn ... ~/Developer` (98% CPU).
- Each run had a `cargo test` gate. Load stayed 3.5-5.5.
## Not yet proven
- That Lingonberry causes the heat. ego browser topped a 4-sample run during form filling (load max 10.1).

## Reproduce
python3 -I ~/memory-vault/scripts/load_attrib.py --report   (groups children under "lingonberry workers")

## Candidate fixes, only after a sample shows them
1. Workers search inside the repo only (no `find /`).
2. Cap concurrent runs and cargo gates by load (limit 10).
3. Lower worker process priority.
## Done when
A report during two concurrent runs shows no scan outside the repo and load below 10.
Use router workers: lingonberry-core run --worker pi:nim '<task>' (at most 2 at once).
