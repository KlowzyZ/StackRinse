"""Measure the release CLI over a disposable synthetic npm content cache (Linux)."""
import argparse
import errno
import json
import os
from pathlib import Path
import platform
import pty
import select
import signal
import statistics
import subprocess
import tempfile
import time


def measure(binary, env):
    with tempfile.TemporaryFile() as output:
        started = time.perf_counter()
        pid = os.posix_spawn(binary, [binary, "storage", "--measure", "npm-content", "--json"], env,
                            file_actions=[(os.POSIX_SPAWN_DUP2, output.fileno(), 1)])
        _, status, usage = os.wait4(pid, 0)
        seconds = time.perf_counter() - started
        assert os.waitstatus_to_exitcode(status) == 0, status
        output.seek(0)
        return seconds, usage.ru_maxrss, json.load(output)


def terminal_run(binary, env, cancel=False):
    master, terminal = pty.openpty()
    try:
        with tempfile.TemporaryFile() as output, subprocess.Popen(
            [binary, "storage", "--measure", "npm-content", "--verbose", "--json"],
            env=env, stdout=output, stderr=terminal,
        ) as child:
            os.close(terminal)
            terminal = None
            seen = b""
            deadline = time.monotonic() + 10
            while child.poll() is None:
                remaining = deadline - time.monotonic()
                if remaining <= 0 or not select.select([master], [], [], remaining)[0]:
                    child.kill()
                    raise RuntimeError("Measurement progress timed out")
                try:
                    seen += os.read(master, 8192)
                except OSError as error:
                    if error.errno != errno.EIO:
                        raise
                    break
                if cancel and b"Measuring" in seen:
                    started = time.perf_counter()
                    child.send_signal(signal.SIGINT)
                    assert child.wait(timeout=5) == 130
                    output.seek(0)
                    assert json.load(output)["cancelled"]
                    return time.perf_counter() - started
            assert child.wait(timeout=5) == 0 and not cancel
            return seen.count(b"Measuring")
    finally:
        os.close(master)
        if terminal is not None:
            os.close(terminal)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--runs", type=int, default=7)
    parser.add_argument("--files", type=int, default=32000)
    options = parser.parse_args()
    assert options.runs > 0 and options.files >= 10
    binary = str(options.binary.resolve(strict=True))
    with tempfile.TemporaryDirectory(prefix="stackrinse-storage-bench-") as directory:
        content = Path(directory) / "_cacache/content-v2/sha512"
        for number in range(options.files):
            shard = content / f"{number % 256:02x}"
            shard.mkdir(parents=True, exist_ok=True)
            file = shard / f"{number:08x}"
            file.write_bytes(b"S" * 1024)
            if number % 10 == 0:
                file.with_suffix(".alias").hardlink_to(file)

        env = dict(os.environ, npm_config_cache=directory)
        measure(binary, env)  # Warm the metadata cache.
        times, memory, reports = zip(*(measure(binary, env) for _ in range(options.runs)))
        report = reports[0]
        assert report["unique_logical_bytes"] == options.files * 1024
        row = report["observations"][0]
        assert row["duplicate_bytes"] == ((options.files + 9) // 10) * 1024
        assert all(item == report for item in reports)
        result = {
            "platform": platform.platform(),
            "fixture": "synthetic npm content objects plus hard-link aliases",
            "files": row["files"],
            "directories": row["directories"],
            "observed_logical_bytes": row["logical_bytes"],
            "duplicate_bytes": row["duplicate_bytes"],
            "unique_logical_bytes": report["unique_logical_bytes"],
            "warm_seconds": times,
            "median_seconds": statistics.median(times),
            "max_rss_kib": max(memory),
            "verbose_progress_events": terminal_run(binary, env),
            "cancellation_seconds": [terminal_run(binary, env, cancel=True) for _ in range(3)],
        }
        print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
