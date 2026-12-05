"""Seeded SQLite counter store with an intentional concurrency flakiness bug."""
from __future__ import annotations

import sqlite3
import time
from pathlib import Path


def _connect(db_path: str | Path) -> sqlite3.Connection:
    # BUG: tiny timeout, no WAL mode, no busy_timeout.
    return sqlite3.connect(str(db_path), timeout=0.001)


def init_db(db_path: str | Path) -> None:
    conn = _connect(db_path)
    try:
        conn.execute(
            """
            CREATE TABLE IF NOT EXISTS counters (
                name TEXT PRIMARY KEY,
                value INTEGER NOT NULL
            )
            """
        )
        conn.commit()
    finally:
        conn.close()


def increment_counter(db_path: str | Path, name: str, delta: int = 1) -> int:
    # BUG: non-atomic read-modify-write without WAL, busy_timeout, or IMMEDIATE lock.
    conn = _connect(db_path)
    try:
        row = conn.execute(
            "SELECT value FROM counters WHERE name = ?", (name,)
        ).fetchone()
        current = int(row[0]) if row else 0
        # Tiny delay widens the race window across concurrent writer threads.
        time.sleep(0.0005)
        new_value = current + delta
        if row is None:
            conn.execute(
                "INSERT INTO counters (name, value) VALUES (?, ?)",
                (name, new_value),
            )
        else:
            conn.execute(
                "UPDATE counters SET value = ? WHERE name = ?",
                (new_value, name),
            )
        conn.commit()
        return new_value
    finally:
        conn.close()


def get_counter(db_path: str | Path, name: str) -> int:
    conn = _connect(db_path)
    try:
        row = conn.execute(
            "SELECT value FROM counters WHERE name = ?", (name,)
        ).fetchone()
        return int(row[0]) if row else 0
    finally:
        conn.close()
