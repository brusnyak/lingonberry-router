#!/usr/bin/env python3
"""Fixture test for concurrent SQLite counter updates."""
from __future__ import annotations

import argparse
import sys
import tempfile
import threading
import unittest
from pathlib import Path

from store import get_counter, increment_counter, init_db


class ConcurrentCounterTest(unittest.TestCase):
    def test_concurrent_increments_do_not_drop_or_lock(self) -> None:
        workers = 6
        increments_per_worker = 25
        expected_total = workers * increments_per_worker

        with tempfile.TemporaryDirectory(prefix="lb-sqlite-fixture-") as tmp:
            db_path = Path(tmp) / "counters.db"
            init_db(db_path)

            barrier = threading.Barrier(workers)
            errors: list[BaseException] = []
            err_lock = threading.Lock()

            def worker() -> None:
                try:
                    barrier.wait(timeout=5)
                    for _ in range(increments_per_worker):
                        increment_counter(db_path, "hits", 1)
                except BaseException as exc:  # noqa: BLE001
                    with err_lock:
                        errors.append(exc)

            threads = [threading.Thread(target=worker) for _ in range(workers)]
            for t in threads:
                t.start()
            for t in threads:
                t.join(timeout=15)

            self.assertEqual(errors, [], f"Concurrent SQLite errors: {errors!r}")
            actual = get_counter(db_path, "hits")
            self.assertEqual(
                actual,
                expected_total,
                f"Expected {expected_total}, got {actual} (lost updates under concurrency)",
            )


def main() -> int:
    parser = argparse.ArgumentParser(description="Run SQLite concurrency fixture test.")
    parser.add_argument("--repeat", type=int, default=1, help="Number of consecutive runs")
    args, remaining = parser.parse_known_args()

    for idx in range(1, args.repeat + 1):
        suite = unittest.defaultTestLoader.loadTestsFromTestCase(ConcurrentCounterTest)
        runner = unittest.TextTestRunner(verbosity=1)
        result = runner.run(suite)
        if not result.wasSuccessful():
            print(f"FAIL on run {idx}/{args.repeat}", file=sys.stderr)
            return 1
    print(f"PASS ({args.repeat}/{args.repeat})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
