"""Create ordinary projects before the workbench enrolls any files."""
import compileall
import hashlib
import json
import os
from pathlib import Path
import py_compile
import subprocess
import sys

if sys.implementation.name != "cpython" or sys.version_info[:3] != (3, 12, 10):
    raise RuntimeError("Qualification requires the pinned CPython build")

volume = Path(sys.argv[1])
git = Path(sys.argv[2])
assert volume.is_absolute() and volume == Path(volume.anchor)
assert git.is_absolute() and git.is_file()
workspace = volume / "stage12-projects"
workspace.mkdir()


def project(name, module, mode=py_compile.PycInvalidationMode.CHECKED_HASH, size=0):
    directory = workspace / name
    directory.mkdir()
    (directory / "pyproject.toml").write_text(
        '[project]\nname = "' + name + '"\nversion = "0.1.0"\n', encoding="utf-8"
    )
    source = directory / f"{module}.py"
    source.write_text(
        '"""An ordinary project module built before StackRinse registration."""\n'
        "from pathlib import Path\n"
        f"Path({str(directory / 'unexpected-import')!r}).write_text('project code must never run')\n"
        "def classify(value):\n"
        "    return 'positive' if value > 0 else 'other'\n"
        "NAME_TABLE = " + repr("name,description;" * size) + "\n",
        encoding="utf-8",
    )
    if not compileall.compile_file(source, force=True, quiet=1, optimize=0, invalidation_mode=mode):
        raise RuntimeError(f"compileall failed for {name}")
    artifact, = (directory / "__pycache__").glob("*.pyc")
    return directory, source, artifact


records = []
for name, module, size in (("sample-a", "classify", 4096), ("sample-b", "normalize", 16384)):
    if name == "sample-a" and os.environ.get("STACKRINSE_DISPOSITION_TEST") in {"remove", "deny-delete"}:
        size = 16384
    directory, source, artifact = project(name, module, size=size)
    records.append({
        "project": name,
        "original": str(artifact),
        "source": str(source),
        "sha256": hashlib.sha256(artifact.read_bytes()).hexdigest(),
        "sourceSha256": hashlib.sha256(source.read_bytes()).hexdigest(),
        "logicalBytes": artifact.stat().st_size,
    })

for case in ("protected", "tracked", "modified", "changed-source", "unexpected", "timestamp", "unchecked", "late"):
    mode = {
        "timestamp": py_compile.PycInvalidationMode.TIMESTAMP,
        "unchecked": py_compile.PycInvalidationMode.UNCHECKED_HASH,
    }.get(case, py_compile.PycInvalidationMode.CHECKED_HASH)
    directory, source, artifact = project(case, "real_module", mode)
    if case == "modified":
        body = bytearray(artifact.read_bytes())
        body[-1] ^= 1
        artifact.write_bytes(body)
    elif case == "changed-source":
        with source.open("a", encoding="utf-8") as output:
            output.write("VERSION = 'changed'\n")
    elif case == "unexpected":
        (artifact.parent / "notes.txt").write_text("user notes in the cache", encoding="utf-8")
    elif case == "tracked":
        env = {"SystemRoot": os.environ["SystemRoot"], "GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": "fixture-unused.cfg"}
        subprocess.run([git, "init", "-q", "--template="], cwd=directory, env=env, check=True)
        subprocess.run([git, "add", "-f", "--", str(artifact.relative_to(directory))], cwd=directory, env=env, check=True)
        tracked = subprocess.check_output([git, "ls-files"], cwd=directory, env=env, text=True)
        assert artifact.name in tracked

with (workspace / "producer-evidence.json").open("x", encoding="utf-8") as output:
    json.dump({"producer": sys.version.split()[0], "tool": "compileall", "items": records}, output, indent=2)
    output.write("\n")
