"""Resolve native Linux memory by process and separate scan and navigation phases."""
import argparse
import json
import os
from pathlib import Path
import re
import signal
import statistics
import subprocess
import tempfile
import time

import native_desktop as desktop


def memory(pid, evaluate):
    rows = []
    for child in desktop.resources(pid)["processes"]:
        proc = Path(f"/proc/{child}")
        try:
            executable = (proc / "exe").resolve(strict=True).name
            fields = dict(re.findall(r"^(Pss|Pss_Anon|Pss_File|Pss_Shmem|Private_Clean|Private_Dirty|Private_Hugetlb):\s+(\d+) kB",
                                     (proc / "smaps_rollup").read_text(), re.M))
            rows.append({
                "role": "host" if child == pid else executable,
                "pss_kib": int(fields["Pss"]),
                "anon_kib": int(fields["Pss_Anon"]),
                "file_kib": int(fields["Pss_File"]),
                "shmem_kib": int(fields["Pss_Shmem"]),
                "private_kib": int(fields["Private_Clean"]) + int(fields["Private_Dirty"]) + int(fields.get("Private_Hugetlb", 0)),
            })
        except (KeyError, OSError) as error:
            raise RuntimeError("A process in the native measurement could not be read") from error
    open_history_files = 0
    for candidate in Path(f"/proc/{pid}/fd").iterdir():
        try:
            target = Path(os.readlink(candidate)).name
        except FileNotFoundError:
            continue
        open_history_files += target.startswith("scan-history.sqlite3")
    heap = evaluate("return performance.memory?.usedJSHeapSize ?? null")
    return {"processes": rows, "open_history_files": open_history_files, "webview_js_heap_bytes": heap}


def measure(binary, root, profile, reverse):
    settings = profile / "config/dev.klowzy.stackrinse/settings.json"
    settings.parent.mkdir(parents=True)
    settings.write_text(json.dumps({"roots": [str(root)]}))
    env = dict(os.environ, XDG_CONFIG_HOME=str(profile / "config"),
               XDG_DATA_HOME=str(profile / "data"), XDG_CACHE_HOME=str(profile / "cache"),
               TAURI_WEBVIEW_AUTOMATION="true", GDK_BACKEND="x11")
    driver = subprocess.Popen(["WebKitWebDriver", "--host=127.0.0.1", "--port=4444"],
                              env=env, start_new_session=True)
    try:
        desktop.native.wait_for(desktop.native.driver_ready, "WebKitWebDriver did not start")
        session = desktop.native.webdriver("POST", "/session", {"capabilities": {"alwaysMatch": {
            "webkitgtk:browserOptions": {"binary": str(binary)},
        }}})
        endpoint = "/session/" + session["sessionId"]

        def evaluate(script):
            return desktop.native.webdriver("POST", endpoint + "/execute/sync", {"script": script, "args": []})

        desktop.native.wait_for(lambda: evaluate("""
            return document.fonts.status === 'loaded' && !!document.querySelector('button.primary:enabled');
        """), "Native controls did not become ready")
        apps = [pid for pid in desktop.descendants(driver.pid, desktop.processes())
                if Path(f"/proc/{pid}/exe").resolve() == binary]
        assert len(apps) == 1, apps
        pid = apps[0]
        phases = {}

        def sample(label, delay=2):
            time.sleep(delay)
            phases[label] = memory(pid, evaluate)

        def routes():
            for _ in range(8):
                for title in ["Projects", "Overview"]:
                    evaluate(f"""document.querySelector('nav button[title="{title}"]').click()""")
                    desktop.native.wait_for(lambda: evaluate(f"""
                        return document.querySelector('nav button[title="{title}"]')?.getAttribute('aria-current') === 'page';
                    """), f"{title} did not open")

        def scans():
            for _ in range(8):
                desktop.active_inventory(evaluate, pid)

        sample("ready_without_inventory")
        desktop.active_inventory(evaluate, pid)
        sample("first_inventory")
        order = [("routes", routes), ("scans", scans)]
        if reverse:
            order.reverse()
        for label, work in order:
            work()
            sample(label)
        sample("settled", 15)

        # This last, unmeasured scan samples the UTF-8 size of the result through
        # IPC without retaining it or affecting the process memory phases.
        request = {"roots": [str(root)], "kind": {"mode": "folders"}, "remember": False}
        result = desktop.native.webdriver("POST", endpoint + "/execute/async", {
            "script": """
                const [request, done] = arguments;
                window.__TAURI_INTERNALS__.invoke("scan", {request}).then(report => {
                    done({ projects: report.projects.length,
                           serialized: new TextEncoder().encode(JSON.stringify(report)).length });
                }, error => done({error: String(error)}));
            """,
            "args": [request],
        })
        assert result.get("projects") == desktop.SCAN_PROJECTS, result
        observed = set(desktop.resources(pid)["processes"])
        desktop.native_close()
        desktop.native.wait_for(lambda: not observed.intersection(desktop.processes()), "Application did not exit")
        return {"order": [label for label, _ in order], "phases": phases, "ipc_utf8_bytes": result["serialized"]}
    finally:
        try:
            os.killpg(driver.pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
        driver.wait(timeout=15)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", type=Path, required=True)
    parser.add_argument("--current", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    binaries = {"baseline": args.baseline.resolve(strict=True), "current": args.current.resolve(strict=True)}
    measurements = {name: [] for name in binaries}
    with tempfile.TemporaryDirectory(prefix="stackrinse-memory-fixture-") as temp:
        root = Path(temp) / "projects"
        desktop.make_inventory(root)
        for repeat in range(4):
            names = list(binaries)
            if repeat % 2:
                names.reverse()
            for name in names:
                result = measure(binaries[name], root, Path(temp) / f"{name}-{repeat}", repeat % 2 != 0)
                measurements[name].append(result)
                print(name, repeat, result["order"], {
                    phase: sum(row["pss_kib"] for row in sample["processes"])
                    for phase, sample in result["phases"].items()
                }, flush=True)
    report = {"projects": desktop.SCAN_PROJECTS, "files_per_project": desktop.FILES_PER_PROJECT, "samples": measurements}
    args.output.write_text(json.dumps(report, indent=2) + "\n")
    for build, samples in measurements.items():
        print(build, "median IPC payload bytes", statistics.median(sample["ipc_utf8_bytes"] for sample in samples))


if __name__ == "__main__":
    main()
