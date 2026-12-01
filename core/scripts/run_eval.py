#!/usr/bin/env python3
"""Lingonberry skill-search eval runner.

Re-runs eval_set.json against `lingonberry-core skills search` and reports
precision@1, duplicates, and max response size. Deterministic baseline.
"""
import json, subprocess, sys, os

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BIN = os.path.join(ROOT, "target", "release", "lingonberry-core")
EVAL = os.path.join(ROOT, "eval_set.json")

def run_query(q, limit=5):
    out = subprocess.run([BIN, "skills", "search", q, "--limit", str(limit)],
                         capture_output=True, text=True, cwd=ROOT)
    if out.returncode != 0:
        return {"error": out.stderr.strip() or f"exit {out.returncode}"}
    try:
        return json.loads(out.stdout)
    except Exception as e:
        return {"error": f"json parse: {e} | raw={out.stdout[:200]!r}"}

def main():
    data = json.load(open(EVAL))
    queries = data["queries"]
    total = len(queries)
    correct = 0
    nothing_correct = 0
    nothing_total = sum(1 for q in queries if q["expect_nothing"])
    max_bytes = 0
    dupes_found = 0
    details = []

    for q in queries:
        res = run_query(q["q"])
        max_bytes = max(max_bytes, len(json.dumps(res).encode()))
        expected_top = q["expect_top"]
        expect_nothing = q["expect_nothing"]
        results = res.get("results", []) if "results" in res else []
        ids = [r.get("id") for r in results]
        names = [r.get("name") for r in results]
        # dedup check
        if len(ids) != len(set(ids)):
            dupes_found += 1
        top_name = names[0] if names else None
        top_id = ids[0] if ids else None

        if expect_nothing:
            ok = (len(results) == 0)
            if ok: nothing_correct += 1
            status = "OK" if ok else f"FAIL (got {top_name})"
        else:
            ok = (top_id == expected_top) or (top_name == expected_top)
            if ok: correct += 1
            status = "OK" if ok else f"FAIL (top={top_name}, exp={expected_top})"
        details.append(f"  {status}  q={q['q']!r} top={top_name}")

    non_nothing = total - nothing_total
    p1 = correct / non_nothing if non_nothing else 0.0
    nothing_acc = nothing_correct / nothing_total if nothing_total else 0.0

    print(f"Queries: {total}  (non-nothing={non_nothing}, nothing={nothing_total})")
    print(f"Precision@1 (non-nothing): {correct}/{non_nothing} = {p1:.2f}")
    print(f"Nothing accuracy: {nothing_correct}/{nothing_total} = {nothing_acc:.2f}")
    print(f"Duplicate-id result sets: {dupes_found}/{total}")
    print(f"Max response bytes: {max_bytes}")
    print()
    for d in details:
        print(d)
    print()
    ok_all = (p1 >= 0.7) and (nothing_acc >= 0.7) and (dupes_found == 0) and (max_bytes <= 1500)
    print("PASS" if ok_all else "FAIL")
    sys.exit(0 if ok_all else 1)

if __name__ == "__main__":
    main()
