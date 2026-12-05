"""Linux WebKitGTK smoke test for embedded inventory, history and dry-run review."""
import argparse
import base64
from contextlib import contextmanager
import errno
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import tempfile
import time
from urllib.error import HTTPError, URLError
from urllib.request import Request, urlopen


def webdriver(method, endpoint, payload=None):
    data = None if payload is None else json.dumps(payload).encode()
    request = Request(
        "http://127.0.0.1:4444" + endpoint, data=data, method=method,
        headers={"Content-Type": "application/json"},
    )
    try:
        with urlopen(request, timeout=30) as response:
            return json.load(response)["value"]
    except HTTPError as exc:
        raise RuntimeError(exc.read().decode()) from exc


def wait_for(condition, description):
    deadline = time.monotonic() + 30
    while time.monotonic() < deadline:
        if condition():
            return
        time.sleep(0.2)
    raise TimeoutError(description)


def driver_ready():
    try:
        return webdriver("GET", "/status")["ready"]
    except URLError:
        return False


@contextmanager
def disposable_workspace():
    fixture = Path(tempfile.mkdtemp(prefix="stackrinse-native-"))
    try:
        yield fixture
    finally:
        # WebKit may finish writing its own profile as the last child exits.
        # Retry only a concurrent directory entry in this disposable fixture.
        for attempt in range(5):
            try:
                shutil.rmtree(fixture)
                break
            except OSError as error:
                if error.errno != errno.ENOTEMPTY or attempt == 4:
                    raise
                time.sleep(0.15)


def smoke(binary, screenshot):
    with disposable_workspace() as tmp:
        root = Path(tmp) / "workspace"
        project = root / "sample-crate"
        output = project / "target"
        output.mkdir(parents=True)
        (project / "Cargo.toml").write_text('[package]\nname = "sample-crate"\n')
        marker = output / ".rustc_info.json"
        marker.write_bytes(b"{}")
        config = Path(tmp) / "config"
        settings = config / "dev.klowzy.stackrinse" / "settings.json"
        settings.parent.mkdir(parents=True)
        settings.write_text(json.dumps({"roots": [str(root)]}))
        cache = Path(tmp) / "npm"
        content = cache / "_cacache/content-v2/sha512"
        content.mkdir(parents=True)
        (content / "fixture").write_bytes(b"A" * 1048576)
        env = dict(os.environ, npm_config_cache=str(cache), XDG_CONFIG_HOME=str(config), XDG_DATA_HOME=str(Path(tmp) / "data"),
                   TAURI_WEBVIEW_AUTOMATION="true")
        driver = subprocess.Popen(["WebKitWebDriver", "--host=127.0.0.1", "--port=4444"],
                                  env=env, start_new_session=True)
        try:
            wait_for(driver_ready, "WebKitWebDriver did not become ready")
            capabilities = {"webkitgtk:browserOptions": {"binary": str(binary.resolve())}}
            def open_session():
                session = webdriver("POST", "/session", {"capabilities": {"alwaysMatch": capabilities}})
                return "/session/" + session["sessionId"]

            endpoint = open_session()

            def js(script):
                return webdriver("POST", endpoint + "/execute/sync", {"script": script, "args": []})

            def command(command, arguments, expect_error=False):
                script = """
                    const [command, args, done] = arguments;
                    window.__TAURI_INTERNALS__.invoke(command, args)
                        .then(result => done({result}), error => done({error: String(error)}));
                """
                response = webdriver("POST", endpoint + "/execute/async", {
                    "script": script, "args": [command, arguments],
                })
                if expect_error:
                    return response["error"]
                assert "error" not in response, response
                return response.get("result")

            try:
                wait_for(lambda: js('return !!document.querySelector(\'nav button[title="Recovery Center"]\')'),
                         "Desktop recovery navigation did not mount")
                js('document.querySelector(\'nav button[title="Recovery Center"]\').click()')
                wait_for(lambda: js('return document.body.innerText.includes("No recovery operations")'),
                         "Native Recovery Center did not read empty journal state")
                assert not (Path(tmp) / "data/dev.klowzy.stackrinse/recovery-operations.sqlite3").exists()
                assert command("recovery_journal", {}) == {
                    "items": [], "totalItems": 0, "quarantinedBytes": 0, "restoredBytes": 0, "attention": 0
                }
                js('document.querySelector(\'nav button[title="Settings"]\').click()')
                wait_for(lambda: js('return document.body.innerText.includes("About StackRinse")'),
                         "Native About view did not appear")
                js('Array.from(document.querySelectorAll("button")).find(b => b.textContent.trim() === "Preview diagnostics").click()')
                wait_for(lambda: js('return !!document.querySelector(\'pre[aria-label="Diagnostic report preview"]\')'),
                         "Native diagnostic preview did not render")
                preview = command("diagnostics_preview", {})
                assert js('return document.querySelector(\'pre[aria-label="Diagnostic report preview"]\').textContent') == preview
                assert str(tmp) not in preview and "sample-crate" not in preview
                assert json.loads(preview)["webview_family"] == "WebKitGTK"
                assert command("check_for_updates", {})["status"] == "unsupported"
                js("""Array.from(document.querySelectorAll("button"))
                   .find(b => b.textContent.trim() === "Save JSON…").scrollIntoView({block: "end", behavior: "instant"})""")
                wait_for(lambda: js("""const report = document.querySelector('[aria-label="Diagnostic report preview"]');
                    const {top, bottom} = report.getBoundingClientRect();
                    return top > 0 && bottom < window.innerHeight - 30;"""),
                         "Native diagnostic preview did not scroll into view")
                screenshot.with_name("native-diagnostics.png").write_bytes(
                    base64.b64decode(webdriver("GET", endpoint + "/screenshot")))
                if shutil.which("xdotool"):
                    js('Array.from(document.querySelectorAll("button")).find(b => b.textContent.trim() === "Save JSON…").click()')
                    def save_dialog():
                        return subprocess.run(
                            ["xdotool", "search", "--onlyvisible", "--name", "^Save StackRinse diagnostics$"],
                            text=True, capture_output=True, timeout=3,
                        ).stdout.split()
                    wait_for(save_dialog, "Native diagnostics Save dialog did not open")
                    subprocess.run(["xdotool", "windowfocus", save_dialog()[0], "key", "Escape"],
                                   check=True, timeout=3)
                    wait_for(lambda: js('return document.body.innerText.includes("Save cancelled.")'),
                             "Native diagnostics Save did not acknowledge cancellation")
                    assert not list(Path(tmp).rglob("stackrinse-diagnostics.json"))
                js('document.querySelector(\'nav button[title="Overview"]\').click()')
                wait_for(lambda: js('return !!document.querySelector("button.primary:enabled")'),
                         "Desktop scan control did not appear")
                js('document.querySelector("button.primary").click()')
                js('Array.from(document.querySelectorAll("button")).find(b => b.textContent.trim() === "Saved Workspaces").click()')
                js('document.querySelector(".workspaceChoice input").click()')
                wait_for(lambda: js('return !!document.querySelector(".scopePanel .primary:enabled")'),
                         "Migrated workspace did not validate")
                js('document.querySelector(".scopePanel .primary").click()')
                request = {"request": {"roots": [], "kind": {"mode": "workspaces", "ids": [1]}}}
                wait_for(lambda: js('return document.body.innerText.includes("Inventory measured")'),
                         "Native scan did not complete")
                assert js('return document.querySelector(".bigNumber").textContent.trim()') == "2 B"
                screenshot.write_bytes(base64.b64decode(webdriver("GET", endpoint + "/screenshot")))
                js("""document.querySelector('nav button[title="Storage Insights"]').click()""")
                wait_for(lambda: js('return !!document.querySelector(".insightInvestigate button")'),
                         "Native project insights did not render from the measured inventory")
                assert js('return document.querySelector(".insightInvestigate button").textContent.includes("sample-crate")')
                screenshot.with_name("native-storage-insights.png").write_bytes(
                    base64.b64decode(webdriver("GET", endpoint + "/screenshot")))
                js("""document.querySelector('nav button[title="Overview"]').click()""")
                js('document.querySelector(".projectRow").click()')
                js('document.querySelector(".candidateBottom button").click()')
                js('document.querySelector(".sectionHead .linkBtn").click()')
                wait_for(lambda: js('return document.querySelector(".planTotal strong")?.textContent === "2 B"'),
                         "Native dry run did not return the selected directory")
                assert js('return document.querySelector(".reviewActions button").textContent.includes("Remove from review")')
                js('document.querySelector(".reviewActions button").click()')
                wait_for(lambda: js('return document.body.innerText.includes("Your review is empty")'),
                         "Removing a preview entry did not clear the selection")
                assert marker.read_bytes() == b"{}"
                assert js('return document.querySelector(".reviewFoot .reviewUnavailable")?.textContent.includes("Cleanup unavailable")')
                assert js('return document.querySelectorAll(".reviewFoot button").length') == 1

                assert len(command("history_list", {})["entries"]) == 1
                markers = (Path(__file__).resolve().parents[3] /
                           "crates/stackrinse-core/tests/fixtures/ecosystem-markers")
                dart_project = root / "pub-client"
                dart_tool = dart_project / ".dart_tool"
                dart_tool.mkdir(parents=True)
                (dart_project / "pubspec.yaml").write_text("name: storage_sample\n")
                dart_bytes = 0
                for name in ["package_config.json", "package_graph.json"]:
                    dart_bytes += (dart_tool / name).write_bytes((markers / name).read_bytes())
                (output / "compiled").write_bytes(b"A" * 1048576)
                report = command("scan", request)
                assert report["totals"]["logical_bytes"] == 1048578 + dart_bytes
                dart = next(p for p in report["projects"] if p["name"] == "pub-client")
                candidate = dart["candidates"][0]
                assert candidate["ecosystem"] == "Dart" and candidate["classification"] == "review_required"
                (output / "compiled").write_bytes(b"A" * 524288)
                assert command("scan", request)["totals"]["logical_bytes"] == 524290 + dart_bytes
                entries = command("history_list", {})["entries"]
                assert len(entries) == 3 and all(entry["complete"] for entry in entries)
                assert all(entry["discovery_rule_version"] == report["discovery_rule_version"] for entry in entries)
                detail = command("history_detail", {"id": entries[0]["id"]})
                assert detail["ecosystems"]["Dart"] == dart_bytes
                result = command("history_compare", {"beforeId": entries[1]["id"], "afterId": entries[0]["id"]})
                assert result["logical_bytes_delta"] == -524288
                js('document.querySelector(\'nav button[title="History"]\').click()')
                wait_for(lambda: js('return document.body.innerText.includes("3 comparable scans")'),
                         "Native storage trend did not render")
                wait_for(lambda: js('return document.querySelector(".comparisonTotal strong")?.textContent === "−512 KiB"'),
                         "Native comparison did not render")
                screenshot.with_name("native-history.png").write_bytes(
                    base64.b64decode(webdriver("GET", endpoint + "/screenshot")))

                temporary = command("scan", {"request": {
                    "roots": [str(root)], "kind": {"mode": "folders"}, "remember": False
                }})
                assert temporary["totals"]["logical_bytes"] == 524290 + dart_bytes
                assert len(command("history_list", {})["entries"]) == 3
                assert all(item["kind"]["mode"] != "folders" for item in temporary["recentScans"])

                # Keep settings and selection identical, then make the replacement scan fail.
                moved = root.rename(root.with_name("moved"))
                assert "Cannot scan" in command("scan", request, expect_error=True)
                assert "Scan a folder first" in command("dry_run", {"paths": [str(output)]}, expect_error=True)
                moved.rename(root)
                assert len(command("history_list", {})["entries"]) == 3
                command("history_set_retention", {"count": 10})
            finally:
                webdriver("DELETE", endpoint)

            endpoint = open_session()
            try:
                wait_for(lambda: js('return document.body.innerText.includes("Latest saved scan")'),
                         "Saved history did not appear after restarting the native application")
                assert js('return document.body.innerText.includes("Awaiting first scan")')
                history = command("history_list", {})
                assert history["retention"] == 10 and len(history["entries"]) == 3
                assert "Scan a folder first" in command("dry_run", {"paths": [str(output)]}, expect_error=True)
                command("history_remove", {"id": history["entries"][0]["id"]})
                assert len(command("history_list", {})["entries"]) == 2
                js("""document.querySelector('nav button[title="Developer Storage"]').click()""")
                wait_for(lambda: js('return document.body.innerText.includes("npm · Content cache")'),
                         "Native developer storage locations did not render")
                js("""Array.from(document.querySelectorAll(".developerLocation label"))
                   .find(label => label.textContent.includes("npm ·")).querySelector("input").click();
                   document.querySelector(".developerStorage .rememberScope input").click();
                   document.querySelector(".developerStorage .scopePanel .primary").click();""")
                wait_for(lambda: js('return document.querySelector(".storageMeasurement strong")?.textContent === "1 MiB"'),
                         "Native developer storage measurement did not render")
                screenshot.with_name("native-developer-storage.png").write_bytes(
                    base64.b64decode(webdriver("GET", endpoint + "/screenshot")))
                history = command("history_list", {})["entries"]
                storage = next(entry for entry in history if entry["domain"] == "developer_storage")
                assert storage["storage_count"] == 1 and storage["candidate_count"] == 0
                project_entry = next(entry for entry in history if entry["domain"] == "projects")
                command("history_compare", {"beforeId": project_entry["id"], "afterId": storage["id"]},
                        expect_error=True)
                detail = command("history_detail", {"id": storage["id"]})
                assert detail["storage"][0]["logical_bytes"] == 1048576
                container_fixture = os.environ.get("STACKRINSE_CONTAINER_REPORT")
                if container_fixture:
                    expect = json.loads(Path(container_fixture).read_text())
                    js("""Array.from(document.querySelectorAll("button"))
                          .find(button => button.textContent.includes("Measure local Docker")).click()""")
                    wait_for(lambda: js('return !!document.querySelector(".containerMetrics strong")'),
                             "Native container inventory did not return")
                    result = command("measure_containers", {})
                    assert result["image_count"] == expect["image_count"]
                    assert result["running_count"] == expect["running_count"]
                    assert result["volume_count"] == expect["volume_count"]
                    js('document.querySelector(".containerStorage").scrollIntoView({behavior:"instant",block:"start"})')
                    wait_for(lambda: js('return document.querySelector(".containerStorage").getBoundingClientRect().top < 350'),
                             "Native container results did not scroll into view")
                    screenshot.with_name("native-container-storage.png").write_bytes(
                        base64.b64decode(webdriver("GET", endpoint + "/screenshot")))
                assert "Scan a folder first" in command("dry_run", {"paths": [str(output)]}, expect_error=True)
                js("""document.querySelector('nav button[title="Storage Insights"]').click()""")
                wait_for(lambda: js('return !!document.querySelector(".insights .scanModes button")'),
                         "Native storage domain controls did not mount")
                js("""Array.from(document.querySelectorAll(".insights button"))
                    .find(button => button.textContent.includes("Shared developer storage")).click()""")
                wait_for(lambda: js('return document.querySelector("[aria-labelledby=insight-tools]")?.textContent.includes("npm")'),
                         "Native shared storage insights did not show the measured cache")
                command("history_clear", {})
                assert not command("history_list", {})["entries"]
                scope = {"kind": "folders", "roots": [str(root.resolve())]}
                assert not command("automation_state", {})["profiles"]
                preview = command("automation_preview", {"scope": scope})
                record = command("automation_edit", {"edit": {
                    "action": "save", "id": None, "name": "Fixture monitoring", "scope": scope,
                    "remember": True, "preview": preview,
                    "schedule": {"cadence": "daily", "enabled": True, "allowDriveSchedule": False},
                }})
                profile_id = record["profiles"][0]["id"]
                assert record["profiles"][0]["schedule"]["nextAtMs"] > time.time_ns() // 1_000_000
                record = command("automation_run", {"profileId": profile_id})
                assert record["events"][0]["status"] == "complete" and not record["events"][0]["scheduled"]
                assert record["events"][0]["historyId"] is not None
                command("automation_edit", {"edit": {"action": "alerts", "preferences": {
                    "projectGrowth": 32, "failures": True,
                }}})
                (output / "compiled").write_bytes(b"A" * 524400)
                # Move the due timestamp in this disposable settings fixture.
                # Reopening the view reads it and dispatches the normal UI clock path.
                saved = json.loads(settings.read_text())
                saved["automation"]["profiles"][0]["schedule"]["nextAtMs"] = time.time_ns() // 1_000_000 - 5
                staged = settings.with_suffix(".next")
                staged.write_text(json.dumps(saved))
                staged.replace(settings)
                js("""document.querySelector('nav button[title="Automation"]').click()""")
                wait_for(lambda: js('return document.body.innerText.includes("Project artifact growth")'),
                         "A due profile did not record native growth evidence")
                record = command("automation_state", {})
                assert record["events"][0]["scheduled"]
                assert record["events"][0]["status"] == "complete"
                assert len(record["alerts"]) == 1 and record["alerts"][0]["value"] == 112
                assert len(command("history_list", {})["entries"]) == 2
                assert "Scan a folder first" in command("dry_run", {"paths": [str(output)]}, expect_error=True)
                js('document.querySelector("#main-content").scrollTop = 0')
                screenshot.with_name("native-automation.png").write_bytes(
                    base64.b64decode(webdriver("GET", endpoint + "/screenshot")))
                moved = root.rename(root.with_name("profile-moved"))
                result = command("automation_run", {"profileId": profile_id})
                assert result["events"][0]["status"] == "unavailable"
                moved.rename(root)
                command("automation_edit", {"edit": {"action": "remove", "id": profile_id}})
                assert len(command("history_list", {})["entries"]) == 2
                assert marker.read_bytes() == b"{}"
            finally:
                webdriver("DELETE", endpoint)
        finally:
            try:
                os.killpg(driver.pid, signal.SIGTERM)
            except ProcessLookupError:
                pass
            driver.wait(timeout=10)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("screenshot", type=Path)
    args = parser.parse_args()
    smoke(args.binary, args.screenshot)
