"""Regenerate a bytecode witness from a private snapshot. Never import the source."""
import py_compile
import sys

if sys.implementation.name != "cpython" or sys.version_info[:3] != (3, 12, 10):
    raise RuntimeError("This qualification requires CPython 3.12.10")

source, witness, filename = sys.argv[1:]
py_compile.compile(
    source,
    cfile=witness,
    dfile=filename,
    doraise=True,
    optimize=0,
    invalidation_mode=py_compile.PycInvalidationMode.CHECKED_HASH,
)
