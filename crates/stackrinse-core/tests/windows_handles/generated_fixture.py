"""Emit two checked-hash bytecode files from a test-owned source without importing it."""
import py_compile
import sys

assert sys.implementation.name == "cpython"
assert sys.version_info[:2] == (3, 12)
source, artifact, witness = sys.argv[1:]
for destination in (artifact, witness):
    py_compile.compile(
        source,
        cfile=destination,
        dfile="fixture.py",
        doraise=True,
        optimize=0,
        invalidation_mode=py_compile.PycInvalidationMode.CHECKED_HASH,
    )
print(f"CPython {sys.version.split()[0]}")
