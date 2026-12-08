"""Read fixture journals and final artifact evidence from the disposable NTFS VHD."""
import hashlib
import json
import sqlite3
import sys
from pathlib import Path

directory = Path(sys.argv[1]) / "stackrinse-stage11"
mode = sys.argv[2]


def read_rows():
    enrollment = json.loads((directory / "enrollment.json").read_text())
    rows = []
    for index, name in enumerate(("sample-a", "sample-b")):
        root = directory / name
        journal = root / "recovery-operations.sqlite3"
        with sqlite3.connect(journal.as_uri() + "?mode=ro", uri=True, timeout=0.2) as db:
            assert db.execute("PRAGMA quick_check").fetchone() == ("ok",)
            events = db.execute("SELECT state, detail FROM event ORDER BY seq").fetchall()
            removal = db.execute("SELECT state, detail FROM disposition ORDER BY seq").fetchall()
            observations = [
                {"action": action, "freeBefore": before, "freeAfter": after}
                for action, before, after in db.execute(
                    "SELECT action, before_bytes, after_bytes FROM observation ORDER BY seq"
                )
            ]
        record = enrollment["members"][index][0]
        rows.append({
            "id": index,
            "state": (removal or events or [("available", "")])[-1][0],
            "original": str(root / "project/__pycache__/fixture.cpython-312.pyc"),
            "vault": str(directory / "managed-vault" / name / "fixture.cpython-312.pyc"),
            "logicalBytes": record["artifact"]["size"],
            "allocatedBytes": record["allocation_at_registration"],
            "identity": record["artifact"]["id"],
            "sha256": record["artifact"]["digest"],
            "events": events,
            "disposition": removal,
            "observations": observations,
        })
    return rows


if mode == "probe":
    try:
        if [row["state"] for row in read_rows()] == sys.argv[3:5]:
            print("observed")
    except (OSError, sqlite3.Error):
        # A live writer might briefly hold the rollback journal.
        pass
elif mode == "verify":
    rows = read_rows()
    assert [row["state"] for row in rows] == ["restored", "removed"]
    restored, removed = rows
    assert hashlib.sha256(Path(restored["original"]).read_bytes()).hexdigest() == restored["sha256"]
    assert not Path(restored["vault"]).exists()
    assert not Path(removed["original"]).exists() and not Path(removed["vault"]).exists()
    assert all(any(state == "move_intent" for state, _ in row["events"]) for row in rows)
    assert any(state == "restore_intent" for state, _ in restored["events"])
    assert [state for state, _ in removed["disposition"]] == ["remove_intent", "removed"]
    for row in rows:
        quarantine = next(item for item in row["observations"] if item["action"] == "quarantine")
        assert abs(quarantine["freeAfter"] - quarantine["freeBefore"]) < 64 * 1024
    removal = next(item for item in removed["observations"] if item["action"] == "remove")
    assert removed["logicalBytes"] > 4_000_000 and removed["allocatedBytes"] >= removed["logicalBytes"]
    with (Path(sys.argv[3]) / "operation-records.json").open("x") as output:
        json.dump(rows, output, indent=2)
        output.write("\n")
    print(json.dumps(rows))
    assert removal["freeAfter"] > removal["freeBefore"], "No observed free-space gain after permanent removal."
else:
    raise ValueError("unknown evidence mode")
