"""Isolated transport and Tauri-signature qualification. The payload is never run."""
import base64
import contextlib
import hashlib
import http.client
import http.server
import json
import os
from pathlib import Path
import re
import subprocess
import threading
import time
import tempfile
import unittest

CLI = Path("apps/stackrinse-desktop/node_modules/.bin/tauri").resolve()
PACKAGE = b"non-executable StackRinse qualification payload\n" * 120
TARGET = "windows-x86_64"
PACKAGE_LIMIT = 8192
METADATA_LIMIT = 4096


class Refusal(Exception):
    pass


def run(command):
    # Ignore any signing-related settings inherited from the job.
    env = {name: value for name, value in os.environ.items()
           if not name.startswith(("TAURI_SIGNING_", "MINISIGN_"))}
    return subprocess.run(command, env=env, capture_output=True, timeout=15).returncode == 0


def version(value):
    match = re.fullmatch(
        r"(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(?:-([a-zA-Z0-9.-]+))?",
        value if isinstance(value, str) and len(value) <= 64 else "",
    )
    if not match:
        raise Refusal("invalid version")
    *numbers, prerelease = match.groups()
    identifiers = []
    if prerelease:
        for part in prerelease.split("."):
            if not part or (part.isdigit() and len(part) > 1 and part.startswith("0")):
                raise Refusal("invalid version")
            identifiers.append((0, int(part)) if part.isdigit() else (1, part))
    return *map(int, numbers), not bool(prerelease), tuple(identifiers)


def verify(folder, public, data, signature):
    payload = folder / "verify-data"
    detached = folder / "verify-signature"
    payload.write_bytes(data)
    try:
        text = base64.b64decode(signature.strip(), validate=True)
    except ValueError as error:
        raise Refusal("invalid signature encoding") from error
    detached.write_bytes(text)
    if not run(["minisign", "-V", "-q", "-P", public, "-m", str(payload), "-x", str(detached)]):
        raise Refusal("signature verification")
    lines = text.decode("ascii").splitlines()
    if len(lines) != 4 or not lines[2].startswith("trusted comment: "):
        raise Refusal("invalid trusted comment")
    bound = [field.removeprefix("version:") for field in lines[2].split("\t") if field.startswith("version:")]
    if len(bound) != 1:
        raise Refusal("missing signed version")
    return bound[0]


def download(port, route, limit, cancel=lambda: False, progress=lambda _: None):
    # This harness accepts only its own literal loopback address and predefined
    # route. The signed manifest cannot supply a host or path.
    deadline = time.monotonic() + 2
    connection = http.client.HTTPConnection("127.0.0.1", port, timeout=0.35)
    try:
        if cancel():
            raise Refusal("cancelled")
        connection.request("GET", route)
        with connection.getresponse() as response:
            if response.status != 200:
                raise Refusal("unexpected status")
            lengths = response.headers.get_all("Content-Length", [])
            if (len(lengths) != 1 or not lengths[0].isascii() or not lengths[0].isdigit()
                    or len(lengths[0]) > 10 or response.headers.get("Transfer-Encoding")):
                raise Refusal("invalid response length")
            length = int(lengths[0])
            if length > limit:
                raise Refusal("size limit")
            output = bytearray()
            while len(output) < length:
                if cancel():
                    raise Refusal("cancelled")
                if time.monotonic() >= deadline:
                    raise Refusal("download deadline")
                chunk = response.read1(min(1024, length - len(output)))
                if not chunk:
                    raise Refusal("interrupted")
                output.extend(chunk)
                progress(len(output))
            if cancel():
                raise Refusal("cancelled")
            return bytes(output)
    except TimeoutError as error:
        raise Refusal("timeout") from error
    finally:
        connection.close()


def checked_payload(folder, public, port, allow_preview=False, **options):
    metadata = download(port, "/manifest", METADATA_LIMIT)
    signature = download(port, "/manifest.sig", METADATA_LIMIT)
    signed_version = verify(folder, public, metadata, signature)
    try:
        manifest = json.loads(metadata)
    except ValueError as error:
        raise Refusal("invalid manifest") from error
    if not isinstance(manifest, dict) or set(manifest) != {"version", "channel", "target", "size", "sha256"}:
        raise Refusal("invalid manifest")
    candidate = version(manifest["version"])
    expected_channel = "stable" if candidate[3] else "prerelease"
    if signed_version != manifest["version"]:
        raise Refusal("version not bound by signature")
    if candidate <= version("0.2.0-alpha.1"):
        raise Refusal("downgrade or same version")
    if manifest["target"] != TARGET or manifest["channel"] != expected_channel or (
        expected_channel == "prerelease" and not allow_preview
    ):
        raise Refusal("target or channel")
    size = manifest["size"]
    if type(size) is not int or not 0 < size <= PACKAGE_LIMIT:
        raise Refusal("invalid package size")
    data = download(port, "/package", size, **options)
    package_signature = download(port, "/package.sig", METADATA_LIMIT)
    if verify(folder, public, data, package_signature) != signed_version:
        raise Refusal("package version not bound to manifest")
    if len(data) != size or hashlib.sha256(data).hexdigest() != manifest["sha256"]:
        raise Refusal("payload does not match manifest")
    return data


@contextlib.contextmanager
def server(responses):
    requests = []

    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            requests.append(self.path)
            status, content, extra, delay = responses.get(self.path, (404, b"", {}, 0))
            time.sleep(delay)
            self.send_response(status)
            self.send_header("Content-Length", str(extra.get("length", len(content))))
            if "location" in extra:
                self.send_header("Location", extra["location"])
            self.end_headers()
            with contextlib.suppress(BrokenPipeError, ConnectionResetError):
                self.wfile.write(content)

        def log_message(self, *args):
            pass

    with http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler) as httpd:
        worker = threading.Thread(target=httpd.serve_forever, kwargs={"poll_interval": 0.02})
        worker.start()
        try:
            yield httpd.server_port, requests
        finally:
            httpd.shutdown()
            worker.join()


class SignedUpdateQualification(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory(prefix="stackrinse-update-fixture-")
        self.addCleanup(scratch.cleanup)
        self.folder = Path(scratch.name)
        self.key = self.folder / "disposable-key"
        self.assertTrue(run([str(CLI), "signer", "generate", "--ci", "--password", "",
                             "--write-keys", str(self.key)]), "disposable Tauri signer setup failed")
        self.public = base64.b64decode(self.key.with_suffix(".pub").read_bytes()).splitlines()[1].decode()

    def sign(self, filename, data, app_version):
        path = self.folder / filename
        path.write_bytes(data)
        self.assertTrue(run([str(CLI), "signer", "sign", "--app-version", app_version,
                             "--password", "", "--private-key-path", str(self.key), str(path)]))
        return path.with_suffix(".sig").read_bytes()

    def fixture(self, app_version="0.3.0", *, manifest_version=None, target=TARGET, channel="stable",
                package_version=None):
        manifest = json.dumps({"version": manifest_version or app_version, "target": target, "channel": channel,
                               "size": len(PACKAGE), "sha256": hashlib.sha256(PACKAGE).hexdigest()}).encode()
        signature = self.sign("manifest", manifest, app_version)
        package = self.sign("package", PACKAGE, package_version or app_version)
        return {name: (200, body, {}, 0) for name, body in [
            ("/manifest", manifest), ("/manifest.sig", signature), ("/package", PACKAGE), ("/package.sig", package),
        ]}

    def refuses(self, responses, message, **options):
        with server(responses) as (port, requests):
            with self.assertRaisesRegex(Refusal, message):
                checked_payload(self.folder, self.public, port, **options)
        return requests

    def test_authenticates_manifest_and_payload_with_tauri_signatures(self):
        with server(self.fixture()) as (port, _):
            self.assertEqual(checked_payload(self.folder, self.public, port), PACKAGE)
        preview = self.fixture("0.3.0-beta.2", channel="prerelease")
        self.assertNotIn("/package", self.refuses(preview, "target or channel"))
        with server(preview) as (port, _):
            self.assertEqual(checked_payload(self.folder, self.public, port, allow_preview=True), PACKAGE)

    def test_rejects_modified_unsigned_wrong_key_or_wrong_version_bytes(self):
        responses = self.fixture()
        original = responses["/manifest"]
        responses["/manifest"] = (200, original[1] + b" ", {}, 0)
        self.assertNotIn("/package", self.refuses(responses, "signature verification"))
        responses["/manifest"] = original
        responses["/package"] = (200, b"X" + PACKAGE[1:], {}, 0)
        self.refuses(responses, "signature verification")
        responses["/package.sig"] = (404, b"", {}, 0)
        self.refuses(responses, "unexpected status")
        encoded = base64.b64decode(self.fixture()["/package.sig"][1]).splitlines()
        encoded[2] += b" changed"
        responses["/package"] = (200, PACKAGE, {}, 0)
        responses["/package.sig"] = (200, base64.b64encode(b"\n".join(encoded) + b"\n"), {}, 0)
        self.refuses(responses, "signature verification")
        self.refuses(self.fixture(package_version="0.2.0"), "package version not bound")
        self.assertNotIn("/package", self.refuses(self.fixture(manifest_version="1.0.0"), "version not bound"))
        response = self.fixture()
        rogue_key = self.folder / "untrusted-key"
        self.assertTrue(run([str(CLI), "signer", "generate", "--ci", "--password", "",
                             "--write-keys", str(rogue_key)]))
        self.key = rogue_key
        response["/manifest.sig"] = (200, self.sign("rogue", response["/manifest"][1], "0.3.0"), {}, 0)
        self.assertNotIn("/package", self.refuses(response, "signature verification"))

    def test_rejects_incompatible_downgrade_and_redirect(self):
        self.assertNotIn("/package", self.refuses(self.fixture("0.1.0"), "downgrade"))
        self.assertNotIn("/package", self.refuses(self.fixture(target="windows-arm64"), "target or channel"))
        with self.assertRaisesRegex(Refusal, "invalid version"):
            version("0.3.0-01")
        for route in ["/manifest", "/package"]:
            responses = self.fixture()
            responses[route] = (302, b"", {"location": "/unexpected"}, 0)
            self.assertNotIn("/unexpected", self.refuses(responses, "unexpected status"))

    def test_bounded_download_timeout_cancellation_and_interruption(self):
        responses = self.fixture()
        responses["/manifest"] = (200, b"", {"length": METADATA_LIMIT + 1}, 0)
        self.refuses(responses, "size limit")
        responses = self.fixture()
        responses["/package"] = (200, b"", {"length": PACKAGE_LIMIT + 1}, 0)
        self.refuses(responses, "size limit")
        responses["/package"] = (200, PACKAGE[:100], {"length": len(PACKAGE)}, 0)
        self.refuses(responses, "interrupted")
        responses["/package"] = (200, PACKAGE, {}, 0.6)
        self.refuses(responses, "timeout")
        cancelled = threading.Event()
        self.refuses(self.fixture(), "cancelled", cancel=cancelled.is_set, progress=lambda _: cancelled.set())


if __name__ == "__main__":
    unittest.main(verbosity=2)
