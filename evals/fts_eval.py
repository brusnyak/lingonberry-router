#!/usr/bin/env python3
"""
Lingonberry Selection Evaluator
Measures the compiled `lingonberry-core brief` binary against an isolated fixture
catalog built from `catalog_fixture.json` and `queries.json`.
"""
from __future__ import annotations

import json
import shutil
import sys
import time
from pathlib import Path

from lingonberry_cli_provider import (
    CATALOG_PATH,
    ROOT,
    call_api,
    prepare_fixture_home,
    resolve_binary,
    run_brief,
)

QUERIES_PATH = ROOT / "queries.json"


def run_benchmark(use_rerank: bool = False, json_out: bool = False) -> int:
    bin_path = resolve_binary()
    catalog = json.loads(CATALOG_PATH.read_text(encoding="utf-8"))
    queries = json.loads(QUERIES_PATH.read_text(encoding="utf-8"))

    pos = [q for q in queries if q["expected"]]
    neg = [q for q in queries if not q["expected"]]

    root_dir, home_dir, lb_home = prepare_fixture_home(
        CATALOG_PATH, use_rerank=use_rerank, bin_path=bin_path
    )
    try:
        t0 = time.perf_counter()
        top1 = 0
        top3 = 0
        max_bytes = 0
        pos_misses = []
        for q in pos:
            raw, res = run_brief(bin_path, q["query"], home_dir, lb_home, use_rerank=use_rerank)
            raw_bytes = len(raw.encode("utf-8"))
            max_bytes = max(max_bytes, raw_bytes)
            names = [h["name"] for h in res.get("hits", [])]
            exp = set(q["expected"])
            if names and names[0] in exp:
                top1 += 1
            if any(n in exp for n in names):
                top3 += 1
            else:
                pos_misses.append((q["id"], q["query"], q["expected"], names))

        false_pos = []
        for q in neg:
            raw, res = run_brief(bin_path, q["query"], home_dir, lb_home, use_rerank=use_rerank)
            raw_bytes = len(raw.encode("utf-8"))
            max_bytes = max(max_bytes, raw_bytes)
            hits = res.get("hits", [])
            if hits:
                false_pos.append(
                    (q["id"], q["query"], [(h["name"], h.get("score"), h.get("why")) for h in hits])
                )

        elapsed_ms = (time.perf_counter() - t0) * 1000.0
    finally:
        shutil.rmtree(root_dir, ignore_errors=True)

    pos_rate = (top3 / len(pos)) * 100.0 if pos else 0.0
    top1_rate = (top1 / len(pos)) * 100.0 if pos else 0.0

    result = {
        "binary": str(bin_path),
        "catalog_items": len(catalog),
        "positive_queries": len(pos),
        "top1": top1,
        "top1_rate": round(top1_rate, 1),
        "top3": top3,
        "top3_rate": round(pos_rate, 1),
        "negative_queries": len(neg),
        "false_positives": len(false_pos),
        "max_brief_payload_bytes": max_bytes,
        "elapsed_ms": round(elapsed_ms, 2),
        "pos_misses": pos_misses,
        "false_pos": false_pos,
    }
    ok = pos_rate >= 90.0 and len(false_pos) <= 2 and max_bytes <= 1500
    result["gate"] = "PASS" if ok else "FAIL"

    if json_out:
        print(json.dumps(result))
    else:
        print(f"Binary: {bin_path}")
        print(f"Catalog items: {len(catalog)} (skills/commands/hooks/loops/agents)")
        print(
            f"Positive queries: {len(pos)} | Top-1: {top1}/{len(pos)} ({top1_rate:.1f}%) | Top-3: {top3}/{len(pos)} ({pos_rate:.1f}%)"
        )
        print(f"No-skill queries: {len(neg)} | False positives: {len(false_pos)}/{len(neg)}")
        print(f"Max brief payload: {max_bytes} bytes (<1500 target) | Total time: {elapsed_ms:.2f} ms")
        if pos_misses:
            print("Positive misses:", pos_misses)
        if false_pos:
            print("False positives:", false_pos)
        print("GATE:", "PASS" if ok else "FAIL")

    return 0 if ok else 1


if __name__ == "__main__":
    rerank_flag = "--rerank" in sys.argv
    json_flag = "--json" in sys.argv
    sys.exit(run_benchmark(use_rerank=rerank_flag, json_out=json_flag))
