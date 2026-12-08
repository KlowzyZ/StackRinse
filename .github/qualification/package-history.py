"""Seed and verify a version-one application history in a disposable package-test profile."""
import argparse
import json
from pathlib import Path
import sqlite3

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("database")
parser.add_argument("action", choices=["seed", "legacy", "migrated"])
args = parser.parse_args()

root = str(Path(args.database).parent / "legacy-fixture")
summary = {
    "completed_at_ms": 1760000000000,
    "duration_ms": 15,
    "scope_key": "7" * 64,
    "discovery_rule_version": 1,
    "root_hint": "legacy-fixture",
    "root_count": 1,
    "project_count": 1,
    "candidate_count": 1,
    "warning_count": 0,
    "incomplete_candidate_count": 0,
    "directories": 3,
    "complete": True,
    "totals": {"logical_bytes": 128, "reviewable_bytes": 128, "protected_bytes": 0},
}
inventory = {
    "roots": [root],
    "exclusions": [],
    "warnings": [],
    "ecosystems": {"Node.js": 128},
    "categories": {"Dependencies": 128},
    "projects": [{"path": root, "ecosystems": ["Node.js"], "logical_bytes": 128, "candidate_count": 1}],
}

with sqlite3.connect(args.database) as db:
    if args.action == "seed":
        db.executescript("""
            PRAGMA page_size = 4096;
            PRAGMA auto_vacuum = FULL;
            PRAGMA application_id = 1397901646;
            PRAGMA user_version = 1;
            CREATE TABLE preferences (id INTEGER PRIMARY KEY CHECK (id = 1), retention INTEGER NOT NULL);
            INSERT INTO preferences VALUES (1, 12);
            CREATE TABLE scans (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                completed_at_ms INTEGER NOT NULL,
                summary BLOB NOT NULL,
                inventory BLOB NOT NULL
            );
            CREATE INDEX scans_recency ON scans (completed_at_ms DESC, id DESC);
        """)
        db.execute(
            "INSERT INTO scans (completed_at_ms, summary, inventory) VALUES (?, ?, ?)",
            (summary["completed_at_ms"], json.dumps(summary).encode(), json.dumps(inventory).encode()),
        )
    else:
        expected = 1 if args.action == "legacy" else 2
        assert db.execute("PRAGMA user_version").fetchone() == (expected,), "unexpected packaged application history schema"
        assert db.execute("SELECT retention FROM preferences WHERE id = 1").fetchone() == (12,)
        assert db.execute("PRAGMA integrity_check").fetchone() == ("ok",)
        assert db.execute("SELECT id, completed_at_ms, summary, inventory FROM scans").fetchall() == [
            (1, summary["completed_at_ms"], json.dumps(summary).encode(), json.dumps(inventory).encode()),
        ], "the legacy inventory did not survive byte-for-byte"
