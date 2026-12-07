"""Seed and verify a version-one application history in a disposable package-test profile."""
import argparse
import sqlite3

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("database")
parser.add_argument("action", choices=["seed", "legacy", "migrated"])
args = parser.parse_args()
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
    else:
        expected = 1 if args.action == "legacy" else 2
        assert db.execute("PRAGMA user_version").fetchone() == (expected,), "unexpected packaged application history schema"
        assert db.execute("SELECT retention FROM preferences WHERE id = 1").fetchone() == (12,)
        assert db.execute("PRAGMA integrity_check").fetchone() == ("ok",)
