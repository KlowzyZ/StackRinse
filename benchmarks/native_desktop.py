"""Paired startup, live idle and normal close measurements for Linux WebKitGTK."""
import argparse
import ctypes as x
import importlib.util
import json
import os
from pathlib import Path
import re
import signal
import statistics
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location("native_smoke", ROOT / "apps/stackrinse-desktop/e2e/native_linux.py")
native = importlib.util.module_from_spec(spec)
spec.loader.exec_module(native)
TICKS = os.sysconf("SC_CLK_TCK")
SCAN_PROJECTS = 500
FILES_PER_PROJECT = 60


def processes():
    result = {}
    for proc in Path("/proc").iterdir():
        if not proc.name.isdecimal():
            continue
        try:
            line = (proc / "stat").read_text()
            fields = line[line.rindex(")") + 2:].split()
            if fields[0] not in ("X", "Z"):
                result[int(proc.name)] = (int(fields[1]), int(fields[11]) + int(fields[12]), int(fields[19]))
        except (OSError, ValueError):
            continue
    return result


def descendants(pid, table):
    group = {pid}
    while True:
        expanded = group | {child for child, (parent, _, _) in table.items() if parent in group}
        if expanded == group:
            return group
        group = expanded


def resources(pid):
    table = processes()
    values = {"host_rss_kib": 0, "webview_tree_rss_kib": 0, "cpu_ticks": {}, "processes": []}
    for child in sorted(descendants(pid, table) & table.keys()):
        _, cpu, start = table[child]
        try:
            status = Path(f"/proc/{child}/status").read_text()
        except OSError:
            continue
        rss = re.search(r"^VmRSS:\s+(\d+) kB", status, re.M)
        if rss:
            key = "host_rss_kib" if child == pid else "webview_tree_rss_kib"
            values[key] += int(rss[1])
        values["cpu_ticks"][f"{child}:{start}"] = cpu
        values["processes"].append(child)
    return values


def native_close():
    """Send the same WM_DELETE_WINDOW client message as an X11 window manager."""
    tree = subprocess.check_output(["xwininfo", "-root", "-tree"], text=True)
    matches = re.findall(r'^\s*(0x[0-9a-f]+) "StackRinse":', tree, re.M)
    if len(matches) != 1:
        raise RuntimeError("Expected exactly one isolated StackRinse window")
    window = int(matches[0], 16)

    class Message(x.Structure):
        _fields_ = [
            ("type", x.c_int), ("serial", x.c_ulong), ("send_event", x.c_int),
            ("display", x.c_void_p), ("window", x.c_ulong), ("message_type", x.c_ulong),
            ("format", x.c_int), ("data", x.c_long * 5),
        ]

    class Event(x.Union):
        _fields_ = [("client", Message), ("padding", x.c_long * 24)]

    lib = x.CDLL("libX11.so.6")
    lib.XOpenDisplay.argtypes = [x.c_char_p]
    lib.XOpenDisplay.restype = x.c_void_p
    lib.XInternAtom.argtypes = [x.c_void_p, x.c_char_p, x.c_int]
    lib.XInternAtom.restype = x.c_ulong
    lib.XSendEvent.argtypes = [x.c_void_p, x.c_ulong, x.c_int, x.c_long, x.POINTER(Event)]
    lib.XCloseDisplay.argtypes = [x.c_void_p]
    display = lib.XOpenDisplay(None)
    if not display:
        raise RuntimeError("The isolated X11 display is unavailable")
    try:
        event = Event()
        event.client.type = 33
        event.client.display = display
        event.client.window = window
        event.client.message_type = lib.XInternAtom(display, b"WM_PROTOCOLS", 0)
        event.client.format = 32
        event.client.data[0] = lib.XInternAtom(display, b"WM_DELETE_WINDOW", 0)
        if not lib.XSendEvent(display, window, 0, 0, x.byref(event)):
            raise RuntimeError("Could not send the native close request")
    finally:
        lib.XCloseDisplay(display)


def make_inventory(root):
    payload = bytes(1024)
    for index in range(SCAN_PROJECTS):
        output = root / f"project-{index:04}" / "node_modules"
        output.mkdir(parents=True)
        (output.parent / "package.json").write_text('{"name":"native-fixture","version":"1.0.0"}')
        (output / ".package-lock.json").write_text('{"lockfileVersion":3}')
        for file in range(FILES_PER_PROJECT):
            (output / f"fixture-{file:03}.js").write_bytes(payload)


def active_inventory(evaluate, pid):
    evaluate('document.querySelector("button.primary:enabled").click()')
    native.wait_for(lambda: evaluate('return !!document.querySelector(".scopePanel")'), "Scan setup did not open")
    evaluate('Array.from(document.querySelectorAll("button")).find(b => b.textContent.trim() === "Saved Workspaces").click()')
    native.wait_for(lambda: evaluate('return !!document.querySelector(".workspaceChoice input")'), "Fixture workspace did not load")
    evaluate('document.querySelector(".workspaceChoice input").click()')
    native.wait_for(lambda: evaluate('return !!document.querySelector(".scopePanel .primary:enabled")'), "Fixture workspace was not ready")

    initial = resources(pid)
    host_peak = initial["host_rss_kib"]
    child_peak = initial["webview_tree_rss_kib"]
    started = time.perf_counter()
    evaluate('document.querySelector(".scopePanel .primary").click()')
    samples = 0
    while time.perf_counter() - started < 30:
        final = resources(pid)
        host_peak = max(host_peak, final["host_rss_kib"])
        child_peak = max(child_peak, final["webview_tree_rss_kib"])
        samples += 1
        done = evaluate('return document.querySelector(".instrumentFoot")?.textContent.includes("Inventory measured") ?? false')
        if done:
            counts = evaluate('return Array.from(document.querySelectorAll(".metrics dd"), node => node.textContent.trim()).slice(0, 2)')
            if counts != [str(SCAN_PROJECTS)] * 2:
                raise RuntimeError(f"Unexpected native fixture inventory: {counts}")
            return {
                "active_inventory_ms": (time.perf_counter() - started) * 1000,
                "active_peak_host_rss_kib": host_peak,
                "active_peak_webview_tree_rss_kib": child_peak,
                "active_rss_samples": samples,
            }
        time.sleep(0.02)
    raise RuntimeError("The native fixture scan did not render a complete inventory")


def measure(binary, profile, enabled, workload):
    settings = profile / "config/dev.klowzy.stackrinse/settings.json"
    settings.parent.mkdir(parents=True, exist_ok=True)
    config = {"appearance": "dark"}
    if workload is not None:
        config["roots"] = [str(workload)]
    if enabled:
        config["automation"] = {
            "version": 1, "profiles": [], "events": [], "running": None, "alerts": [],
            "alertPrefs": {"recovery": True}, "nextCheckAtMs": int(time.time() * 1000) + 10_000,
            "monitorNotice": None, "nextProfileId": 1, "nextAlertId": 1,
        }
    settings.write_text(json.dumps(config))
    env = dict(os.environ, XDG_CONFIG_HOME=str(profile / "config"),
               XDG_DATA_HOME=str(profile / "data"), XDG_CACHE_HOME=str(profile / "cache"),
               TAURI_WEBVIEW_AUTOMATION="true", GDK_BACKEND="x11")
    driver = subprocess.Popen(["WebKitWebDriver", "--host=127.0.0.1", "--port=4444"],
                              env=env, start_new_session=True)
    try:
        native.wait_for(native.driver_ready, "WebKitWebDriver did not start")
        boot_at_start = time.clock_gettime(time.CLOCK_BOOTTIME)
        started = time.perf_counter()
        session = native.webdriver("POST", "/session", {"capabilities": {"alwaysMatch": {
            "webkitgtk:browserOptions": {"binary": str(binary)},
        }}})
        endpoint = "/session/" + session["sessionId"]

        def evaluate(script):
            return native.webdriver("POST", endpoint + "/execute/sync", {"script": script, "args": []})

        native.wait_for(lambda: evaluate("""
            return document.fonts.status === 'loaded'
                && !!document.querySelector('h1')
                && !!document.querySelector('button.primary:enabled');
        """), "The native app did not become interactive")
        ready = time.perf_counter()
        timing = evaluate("""
            const paint = performance.getEntriesByName('first-contentful-paint')[0];
            return { origin: performance.timeOrigin, paint: paint?.startTime ?? null };
        """)
        table = processes()
        app = [pid for pid in descendants(driver.pid, table)
               if Path(f"/proc/{pid}/exe").resolve() == binary]
        if len(app) != 1:
            raise RuntimeError(f"Expected one native host, found {len(app)}")
        pid = app[0]
        process_ms = 1000 * (table[pid][2] / TICKS - boot_at_start)
        started_epoch = time.time() * 1000 - (time.perf_counter() - started) * 1000
        # Let newly initialized WebKit processes settle before the idle window.
        time.sleep(6)
        initial = resources(pid)
        idle_start = time.perf_counter()
        time.sleep(8)
        final = resources(pid)
        idle_s = time.perf_counter() - idle_start
        cpu_delta = {key: max(0, ticks - initial["cpu_ticks"].get(key, 0))
                     for key, ticks in final["cpu_ticks"].items()}
        host_cpu = cpu_delta.get(f"{pid}:{table[pid][2]}", 0)
        child_cpu = sum(cpu_delta.values()) - host_cpu
        next_check = json.loads(settings.read_text()).get("automation", {}).get("nextCheckAtMs", 0)
        if enabled and next_check < int(time.time() * 1000) + 60_000:
            raise RuntimeError("The opted-in foreground recovery check did not run")
        active = active_inventory(evaluate, pid) if workload is not None else {}
        observed = set(resources(pid)["processes"])
        native_close()
        native.wait_for(lambda: not observed.intersection(processes()), "Native host or webview survived normal close")
        return {
            "request_to_process_ms": max(0, process_ms),
            "process_to_navigation_origin_ms": timing["origin"] - started_epoch - process_ms,
            "navigation_to_contentful_paint_ms": timing["paint"],
            "request_to_interactive_ms": (ready - started) * 1000,
            "host_idle_rss_kib": final["host_rss_kib"],
            "webview_tree_idle_rss_kib": final["webview_tree_rss_kib"],
            "host_idle_cpu_percent_of_one_core": 100 * host_cpu / TICKS / idle_s,
            "webview_idle_cpu_percent_of_one_core": 100 * child_cpu / TICKS / idle_s,
            "idle_seconds": idle_s,
            "normal_close_exited": True,
            **active,
        }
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
    parser.add_argument("--runs", type=int, default=3)
    args = parser.parse_args()
    if args.runs < 1:
        parser.error("--runs must be positive")
    binaries = {"stage6": args.baseline.resolve(strict=True), "stage7": args.current.resolve(strict=True)}
    samples = {key: {"fresh_profile": [], "warm_profile": [], "enabled_idle": []} for key in binaries}
    with tempfile.TemporaryDirectory(prefix="stackrinse-native-perf-") as directory:
        root = Path(directory)
        workload = root / "developer-inventory"
        make_inventory(workload)
        for i in range(args.runs):
            order = list(binaries) if i % 2 == 0 else list(reversed(binaries))
            for key in order:
                profile = root / f"{key}-{i}"
                for scenario, enabled in (("fresh_profile", False), ("warm_profile", False), ("enabled_idle", True)):
                    print(f"{key} {scenario} sample {i + 1}", flush=True)
                    active = workload if scenario == "warm_profile" else None
                    samples[key][scenario].append(measure(binaries[key], profile, enabled, active))
    medians = {}
    for key, scenarios in samples.items():
        medians[key] = {}
        for scenario, runs in scenarios.items():
            medians[key][scenario] = {
                name: statistics.median(run[name] for run in runs if run[name] is not None)
                for name in runs[0] if name != "normal_close_exited" and any(run[name] is not None for run in runs)
            }
    args.output.write_text(json.dumps({"samples": samples, "medians": medians,
                                      "clock_ticks_per_second": TICKS, "scan_projects": SCAN_PROJECTS,
                                      "files_per_project": FILES_PER_PROJECT}, indent=2))
    print(json.dumps(medians, indent=2))


if __name__ == "__main__":
    main()
