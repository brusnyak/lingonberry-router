# Studio Handoff: Make Lingonberry Router Reliable & Senior-Dev Ready (7 Dec 2026)

Read [VISION.md](./VISION.md), then "Build plan v3" in [DELIVERY.md](./DELIVERY.md).
Superseded historical proposals and old specs live in [archive/](./archive/). This file is the active engineering roadmap and local continuation handoff.

## Product Contract (Locked 7 Dec 2026)

1. **CLI-First Control Plane (`lingonberry` / `lingonberry-core`):** Owns 100% of setup, MCP/hook wiring, Keychain/key slots, context hygiene (`check`), asset lookup (`brief` / `skills` / `prompts`), gated execution (`run` / `fanout`), and debugging (`doctor` / `inspect` / `kill`).
2. **Menu Bar (`LingonberryBar`) = Pure Oversight + Minimal Analytics:** Oversees live orchestration (`Caller -> Router -> Worker`), session state & execution (gate verdict, worktree diff, kill/apply), **full selection & load** (**skill, command, hook, loop, prompt** — what was matched, loaded/read, used, or abstained), and minimal analytics (24h worker pass rate, selection funnel, key headroom). Setup wizards, Kiro specs, overnight tickets, and Hermes proposal clutter are out of scope.
3. **Parent Objective (GitHub Issue #16):** Dry-run `lb_plan` task compiler remains the structural target once the core selection, MCP adoption, and delegation loops below pass their gates. No dispatch from plans (`lb_run` and `lb_fanout` stay separate).

---

## State (7 Dec 2026, branch `agent/studio-compile`, local only)

Built, tested with `cargo test`, and installed on the owner's Mac:
- `smart_select` (opt-in, `core/src/smart.rs`): word search + NIM embeddings shortlist, one model call
  says whether a playbook is needed, one picks. 4 s limit, word search on any failure.
- `lingonberry-core do "<task>"`: worker `pi:nim`, worktree, `test` gate, playbook. The destructive
  guard judges the task only; the playbook is appended after policy checks.
- Configured `.off` roots are indexed; translated docs and `backups/` are not (catalog ~1,330).
- Fixed: runs marked `stall_dead_pid` while their gate was still running.
- Berry theme for the menu bar and terminal `brief`. Neither has been checked on screen.

### Measured selection (`evals/real_cases.json`, release build)
| | Top-3 | Unseen phrasings | False alarms | Latency |
|---|---|---|---|---|
| Before | 21/28 | 9/18 | 4/16 | 0.4 s |
| `smart_select` | 26/28 | 12/18 | 5/16 | p50 1.6 s, p95 4.2 s |
| Target | >= 26/28 | report only | <= 3/16 | |

- Research scripts reached 15/18 unseen; the Rust version has not matched that. Cause not found.
- Skill bodies added nothing over descriptions. The NIM reranker changed no count.
- Gate wordings were tried on these same cases, so false-alarm numbers are optimistic.
- `evals/llm_pick_eval.py` records the earlier lexical-shortlist experiment only.

## Next (in order)
1. Run ten varied real write tasks through `do`; record failures. One has passed (127 s).
2. Close the 15/18 vs 12/18 gap: compare the Rust shortlist with the script's, case by case.
3. False alarms: collect more real "nothing needed" prompts before tuning. A fine-tuned gate
   (see github.com/SahilBachu/skill-issue) is the researched option, untested here.
4. Embed assets added by the automatic catalog refresh (only `skills index` embeds today).
5. Check the worker report that sandboxed `cargo` builds need `TMPDIR=/tmp`.
6. Check both themes on screen; decode `Snapshot.selection_summary` in the menu bar.
7. Then `lb_plan` (issue #16). Quarantine of experimental modules is still open.

## Working rules
- Studio has no cargo or Swift: it pushes a branch and opens a PR; CI is its compiler. Never `main`.
- `real_catalog_eval.py` and client adoption can only be measured on the owner's Mac.
- When blocked: do not reroute to the same effect; report it, propose a narrower rule, keep working.
- The repo is public: no push, release or merge without the owner's yes.
- `swift test` needs Xcode (CI covers it). Never tune on holdout cases.
