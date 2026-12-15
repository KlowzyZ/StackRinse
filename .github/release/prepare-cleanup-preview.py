"""Build and replay the disposable checked-hash fixture without importing it."""
import py_compile
import sys
import tempfile
from pathlib import Path

if sys.implementation.name != "cpython" or sys.version_info[:3] != (3, 12, 10):
    raise RuntimeError("The preview fixture requires CPython 3.12.10")

output = Path(sys.argv[1])
output.mkdir()
source = b'"""Disposable StackRinse cleanup example."""\n'
source += b'SAMPLE_DATA = "' + b"sample-record-000;" * 16_384 + b'"\n'
(output / "source.py").write_bytes(source)

def compile_fixture(root):
    snapshot = root / "input.py"
    snapshot.write_bytes(source)
    artifact = root / "fixture.pyc"
    py_compile.compile(
        snapshot.as_posix(), cfile=artifact.as_posix(), dfile="preview_sample.py",
        optimize=0, doraise=True, invalidation_mode=py_compile.PycInvalidationMode.CHECKED_HASH,
    )
    return artifact.read_bytes()

with tempfile.TemporaryDirectory() as a, tempfile.TemporaryDirectory() as b:
    bytecode = compile_fixture(Path(a))
    if bytecode != compile_fixture(Path(b)) or bytecode[4:8] != b"\x03\x00\x00\x00":
        raise RuntimeError("The checked-hash fixture did not reproduce byte for byte")
    (output / "fixture.pyc").write_bytes(bytecode)
