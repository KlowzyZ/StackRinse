"""Read fixture journals and final artifact evidence from the disposable NTFS VHD."""
import hashlib
import json
import os
import sqlite3
import sys
from pathlib import Path

volume = Path(sys.argv[1])
practical = os.environ.get("STACKRINSE_STAGE12_PRACTICAL") == "1"
shell = os.environ.get("VITE_STACKRINSE_MANAGED_SHELL") == "1"
directory = volume / ("stackrinse-stage13" if shell else "stackrinse-stage12" if practical else "stackrinse-stage11")
mode = sys.argv[2]


def read_rows():
    enrollment = json.loads((directory / "enrollment.json").read_text())
    rows = []
    for index, name in enumerate(("sample-a",) if shell else ("sample-a", "sample-b")):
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
        if practical:
            module = ("classify", "normalize")[index]
            assert record["module"] == module
            project = volume / "stage12-projects" / name
            original = project / "__pycache__" / f"{module}.cpython-312.pyc"
            vault = directory / ".stackrinse-quarantine" / name / "artifact.stackrinse-held"
        else:
            original = root / "project/__pycache__/fixture.cpython-312.pyc"
            vault = directory / "managed-vault" / name / "fixture.cpython-312.pyc"
        rows.append({
            "id": index,
            "state": (removal or events or [("available", "")])[-1][0],
            "original": str(original),
            "vault": str(vault),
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
    assert removed["logicalBytes"] > (128_000 if practical else 4_000_000)
    assert removed["allocatedBytes"] >= removed["logicalBytes"]
    if practical:
        evidence = json.loads((volume / "stage12-projects/producer-evidence.json").read_text())
        for index, (row, original) in enumerate(zip(rows, evidence["items"], strict=True)):
            assert row["original"] == original["original"] and row["sha256"] == original["sha256"]
            name, module = (("sample-a", "classify"), ("sample-b", "normalize"))[index]
            source = volume / "stage12-projects" / name / f"{module}.py"
            assert str(source) == original["source"]
            assert hashlib.sha256(source.read_bytes()).hexdigest() == original["sourceSha256"]
            assert not (source.parent / "unexpected-import").exists()
    with (Path(sys.argv[3]) / "operation-records.json").open("x") as output:
        json.dump(rows, output, indent=2)
        output.write("\n")
    print(json.dumps(rows))
    assert removal["freeAfter"] > removal["freeBefore"], "No observed free-space gain after permanent removal."
elif mode == "verify-shell":
    row, = read_rows()
    assert row["state"] == "restored" and not row["disposition"]
    assert row["events"] and [state for state, _ in row["events"]] == [
        "authorized", "move_intent", "quarantined", "restore_intent", "restored"
    ]
    assert [event["action"] for event in row["observations"]] == ["quarantine", "restore"]
    producer, other = json.loads((volume / "stage12-projects/producer-evidence.json").read_text())["items"]
    assert row["original"] == producer["original"] and row["sha256"] == producer["sha256"]
    assert not Path(row["vault"]).exists()
    for original, name, module in [(producer, "sample-a", "classify"), (other, "sample-b", "normalize")]:
        project = volume / "stage12-projects" / name
        artifact = project / "__pycache__" / f"{module}.cpython-312.pyc"
        source = project / f"{module}.py"
        assert str(artifact) == original["original"] and str(source) == original["source"]
        assert hashlib.sha256(artifact.read_bytes()).hexdigest() == original["sha256"]
        assert hashlib.sha256(source.read_bytes()).hexdigest() == original["sourceSha256"]
        assert not (source.parent / "unexpected-import").exists()
    with (Path(sys.argv[3]) / "operation-records.json").open("x") as output:
        json.dump([row], output, indent=2)
        output.write("\n")
    print(json.dumps(row))
elif mode == "verify-disposition":
    operation = sys.argv[4]
    assert shell and operation in {"remove", "deny-delete"}
    row, = read_rows()
    producer, other = json.loads((volume / "stage12-projects/producer-evidence.json").read_text())["items"]
    assert row["original"] == producer["original"] and row["sha256"] == producer["sha256"]
    for record, name, module in [(producer, "sample-a", "classify"), (other, "sample-b", "normalize")]:
        project = volume / "stage12-projects" / name
        source = project / f"{module}.py"
        assert str(source) == record["source"] and not (project / "unexpected-import").exists()
        assert hashlib.sha256(source.read_bytes()).hexdigest() == record["sourceSha256"]
    original = volume / "stage12-projects/sample-a/__pycache__/classify.cpython-312.pyc"
    untouched = volume / "stage12-projects/sample-b/__pycache__/normalize.cpython-312.pyc"
    assert hashlib.sha256(untouched.read_bytes()).hexdigest() == other["sha256"]
    vault = directory / ".stackrinse-quarantine/sample-a/artifact.stackrinse-held"
    assert not original.exists()
    journal = directory / "sample-a/recovery-operations.sqlite3"
    with sqlite3.connect(journal.as_uri() + "?mode=ro", uri=True) as db:
        held_at, = db.execute("SELECT recorded_ms FROM quarantine_clock").fetchone()
        requested_at, = db.execute("SELECT recorded_ms FROM disposition ORDER BY seq LIMIT 1").fetchone()
    assert requested_at - held_at >= 30_000
    quarantine, removal = row["observations"]
    assert quarantine["action"] == "quarantine" and removal["action"] == "remove"
    assert abs(quarantine["freeAfter"] - quarantine["freeBefore"]) < 64 * 1024
    if operation == "remove":
        assert [state for state, _ in row["disposition"]] == ["remove_intent", "removed"]
        assert not vault.exists() and removal["freeAfter"] > removal["freeBefore"]
    else:
        assert [state for state, _ in row["disposition"]] == ["remove_refused"]
        assert "(os error 5)" in row["disposition"][0][1]
        assert hashlib.sha256(vault.read_bytes()).hexdigest() == row["sha256"]
        assert removal["freeAfter"] == removal["freeBefore"]
    row["observedRetentionMs"] = requested_at - held_at
    with (Path(sys.argv[3]) / "operation-records.json").open("x") as output:
        json.dump([row], output, indent=2)
        output.write("\n")
    print(json.dumps(row))
else:
    raise ValueError("unknown evidence mode")
