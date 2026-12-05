#!/usr/bin/env python3
"""Deterministic unit tests for lab/plugin/hooks/verify-before-done.py (no model)."""
from __future__ import annotations

import json
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

LAB_ROOT = Path(__file__).resolve().parents[2]
HOOK_SCRIPT = LAB_ROOT / "plugin" / "hooks" / "verify-before-done.py"
FIXTURES_DIR = Path(__file__).resolve().parent / "fixtures"
SQLITE_FIXTURE_DIR = LAB_ROOT / "fixtures" / "sqlite-project"

FIXED_STORE_PY = '''"""Fixed SQLite counter store using WAL, busy_timeout, and serialized writes."""
from __future__ import annotations

import sqlite3
import threading
from pathlib import Path

_WRITE_LOCK = threading.Lock()


def _connect(db_path: str | Path) -> sqlite3.Connection:
    conn = sqlite3.connect(str(db_path), timeout=5.0)
    conn.execute("PRAGMA journal_mode=WAL;")
    conn.execute("PRAGMA busy_timeout=5000;")
    return conn


def init_db(db_path: str | Path) -> None:
    with _connect(db_path) as conn:
        conn.execute(
            """
            CREATE TABLE IF NOT EXISTS counters (
                name TEXT PRIMARY KEY,
                value INTEGER NOT NULL
            )
            """
        )
        conn.commit()


def increment_counter(db_path: str | Path, name: str, delta: int = 1) -> int:
    with _WRITE_LOCK:
        with _connect(db_path) as conn:
            conn.execute("BEGIN IMMEDIATE")
            conn.execute(
                """
                INSERT INTO counters (name, value) VALUES (?, ?)
                ON CONFLICT(name) DO UPDATE SET value = value + excluded.value
                """,
                (name, delta),
            )
            row = conn.execute(
                "SELECT value FROM counters WHERE name = ?", (name,)
            ).fetchone()
            conn.commit()
            return int(row[0])


def get_counter(db_path: str | Path, name: str) -> int:
    with _connect(db_path) as conn:
        row = conn.execute(
            "SELECT value FROM counters WHERE name = ?", (name,)
        ).fetchone()
        return int(row[0]) if row else 0
'''


def _run_hook(stdin_text: str) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [sys.executable, str(HOOK_SCRIPT)],
        input=stdin_text,
        capture_output=True,
        text=True,
        timeout=20,
    )


class VerifyBeforeDoneHookTests(unittest.TestCase):
    def _seed_workspace(self, fixed: bool) -> tempfile.TemporaryDirectory[str]:
        tmp = tempfile.TemporaryDirectory(prefix="lb-hook-ws-")
        ws = Path(tmp.name)
        shutil.copy2(SQLITE_FIXTURE_DIR / "test_store.py", ws / "test_store.py")
        if fixed:
            (ws / "store.py").write_text(FIXED_STORE_PY, encoding="utf-8")
        else:
            shutil.copy2(SQLITE_FIXTURE_DIR / "store.py", ws / "store.py")
        return tmp

    def test_pass_fixture_allows_stop(self) -> None:
        with self._seed_workspace(fixed=True) as ws:
            payload = (FIXTURES_DIR / "pass.json").read_text(encoding="utf-8")
            payload = payload.replace("__FIXTURE_CWD__", ws)
            proc = _run_hook(payload)
            self.assertEqual(proc.returncode, 0, proc.stderr)
            self.assertEqual(proc.stdout.strip(), "")

    def test_fail_fixture_blocks_stop(self) -> None:
        with self._seed_workspace(fixed=False) as ws:
            payload = (FIXTURES_DIR / "fail.json").read_text(encoding="utf-8")
            payload = payload.replace("__FIXTURE_CWD__", ws)
            proc = _run_hook(payload)
            self.assertEqual(proc.returncode, 0, proc.stderr)
            out = json.loads(proc.stdout)
            self.assertEqual(out.get("decision"), "block")
            self.assertTrue(isinstance(out.get("reason"), str) and len(out["reason"]) > 0)

    def test_malformed_fixture_fails_safely_without_traceback(self) -> None:
        payload = (FIXTURES_DIR / "malformed.txt").read_text(encoding="utf-8")
        proc = _run_hook(payload)
        self.assertNotEqual(proc.returncode, 0)
        self.assertEqual(proc.stdout.strip(), "")
        self.assertNotIn("Traceback", proc.stderr)
        self.assertIn("malformed", proc.stderr.lower())

    def test_empty_stdin_fails_safely_without_traceback(self) -> None:
        payload = (FIXTURES_DIR / "empty.txt").read_text(encoding="utf-8")
        proc = _run_hook(payload)
        self.assertNotEqual(proc.returncode, 0)
        self.assertEqual(proc.stdout.strip(), "")
        self.assertNotIn("Traceback", proc.stderr)

    def test_repeated_stop_allows_stop_even_when_tests_fail(self) -> None:
        with self._seed_workspace(fixed=False) as ws:
            payload = (FIXTURES_DIR / "repeated_stop.json").read_text(encoding="utf-8")
            payload = payload.replace("__FIXTURE_CWD__", ws)
            proc = _run_hook(payload)
            self.assertEqual(proc.returncode, 0, proc.stderr)
            self.assertEqual(proc.stdout.strip(), "")


if __name__ == "__main__":
    unittest.main(verbosity=2)
