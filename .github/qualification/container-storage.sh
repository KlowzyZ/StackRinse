#!/usr/bin/env bash
# Creates disposable data only on the isolated Cloud or GitHub runner daemon.
set -euo pipefail
case "${1:-}" in
    --cloud-fixture|--ci-fixture) ;;
    *) echo "An isolated runner is required" >&2; exit 2 ;;
esac
if [[ "$1" == --ci-fixture && "${GITHUB_ACTIONS:-}" != true ]]; then
    exit 2
fi
if [[ "$1" == --cloud-fixture && "$(readlink -f /var/run/docker.sock)" != /run/codex-docker/docker.sock ]]; then
    echo "Cloud fixture requires the isolated managed daemon" >&2
    exit 2
fi
sandbox=$(mktemp -d)
prefix="stackrinse-fixture-$(basename "$sandbox" | tr '[:upper:].' '[:lower:]-')"
trap 'find "$sandbox" -depth -delete' EXIT
unset DOCKER_HOST DOCKER_CONTEXT DOCKER_TLS DOCKER_TLS_VERIFY DOCKER_CERT_PATH BUILDX_BUILDER
export DOCKER_BUILDKIT=1
docker_local=(docker --host unix:///var/run/docker.sock)
"${docker_local[@]}" version --format '{{.Server.Version}} API {{.Server.APIVersion}}'
# Record endpoint metadata without a request to the daemon.
python3 - <<'PY'
import pathlib, socket, struct
path = pathlib.Path("/var/run/docker.sock").resolve(strict=True)
with socket.socket(socket.AF_UNIX) as stream:
    stream.connect(path.as_posix())
    pid, uid, _ = struct.unpack("3i", stream.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12))
    process = pathlib.Path(f"/proc/{pid}/comm").read_text().strip()
    print(f"Local socket {path}, owner {path.stat().st_uid}, peer UID {uid}, process {process} (PID {pid})")
PY
baseline=0
if [[ -n "${STACKRINSE_CONTAINER_REPORT:-}" ]]; then
    cargo run --locked --quiet -p stackrinse-cli -- containers --json > "$sandbox/before.json"
    baseline=$(python3 -c 'import json,sys; print(json.load(sys.stdin)["image_layers_bytes"] or 0)' < "$sandbox/before.json")
fi
cat > "$sandbox/fixture.c" <<'SRC'
#include <unistd.h>
int main(void) {
    for (;;) {
        sleep(1);
    }
}
SRC
cc -static -Os -s "$sandbox/fixture.c" -o "$sandbox/fixture"
dd if=/dev/zero of="$sandbox/shared" bs=1024 count=256 status=none
printf '%s\n' "$prefix" >> "$sandbox/shared"
printf 'This file belongs to image A\n' > "$sandbox/only-a"
printf 'This file belongs to image B\n' > "$sandbox/only-b"
cat > "$sandbox/Dockerfile" <<'BUILD'
FROM scratch AS common
COPY fixture /fixture
COPY shared /shared
ENTRYPOINT ["/fixture"]

FROM common AS first
COPY only-a /only-a

FROM common AS second
COPY only-b /only-b
BUILD
"${docker_local[@]}" build --network none --target first -t "$prefix:a" "$sandbox"
"${docker_local[@]}" build --network none --target second -t "$prefix:b" "$sandbox"
"${docker_local[@]}" volume create "$prefix-named" >/dev/null
"${docker_local[@]}" create --name "$prefix-stopped" -v "$prefix-named:/data" "$prefix:a" >/dev/null
"${docker_local[@]}" create --name "$prefix-running" -v /data "$prefix:b" >/dev/null
"${docker_local[@]}" start "$prefix-running" >/dev/null
printf 'writable layer fixture\n' > "$sandbox/written"
"${docker_local[@]}" cp "$sandbox/written" "$prefix-running:/writable"
echo "Created isolated fixture $prefix"
if [[ -n "${STACKRINSE_CONTAINER_REPORT:-}" ]]; then
    cargo run --locked --quiet -p stackrinse-cli -- containers --json > "$STACKRINSE_CONTAINER_REPORT"
    python3 - "$STACKRINSE_CONTAINER_REPORT" "$prefix" "$baseline" <<'PY'
import json,sys
r=json.load(open(sys.argv[1]))
p=sys.argv[2]
fixtures={i["label"]:i for i in r["images"] if i["label"].startswith(p)}
assert p+":a" in fixtures and p+":b" in fixtures, fixtures
assert fixtures[p+":a"]["shared_bytes"] > 0, fixtures
assert fixtures[p+":a"]["shared_bytes"] == fixtures[p+":b"]["shared_bytes"], fixtures
added = r["image_layers_bytes"] - int(sys.argv[3])
assert 0 < added < sum(i["logical_bytes"] for i in fixtures.values()), added
assert any(c["label"]==p+"-running" and c["state"]=="running" and c["writable_bytes"]>0 for c in r["containers"])
assert any(c["label"]==p+"-stopped" and c["state"]=="created" for c in r["containers"])
assert any(v["label"]==p+"-named" for v in r["volumes"])
assert any(v["anonymous_marker"] for v in r["volumes"])
assert r["build_cache_count"] > 0 and any(cache["shared"] for cache in r["build_cache"]), r["build_cache_count"]
print("Verified shared image bytes, writable layer, container states, volume inventory and BuildKit cache.")
PY
fi

if [[ -n "${STACKRINSE_CONTAINER_REPORT:-}" ]]; then
    fixture_cli=(cargo run --locked --quiet -p stackrinse-cli -- containers --json)
    for remote in tcp://127.0.0.1:2375 ssh://127.0.0.1 unix:///tmp/stackrinse-unqualified.sock; do
        if DOCKER_HOST="$remote" "${fixture_cli[@]}" > "$sandbox/remote.stdout" 2> "$sandbox/remote.stderr"; then
            echo "An unsupported override was accepted" >&2
            exit 1
        fi
        test ! -s "$sandbox/remote.stdout"
        grep -q 'outside the supported local endpoints' "$sandbox/remote.stderr"
    done
    if DOCKER_CONTEXT=unqualified-context "${fixture_cli[@]}" > "$sandbox/context.stdout" 2> "$sandbox/context.stderr"; then
        echo "An unsupported context override was accepted" >&2
        exit 1
    fi
    grep -q 'outside the supported local endpoints' "$sandbox/context.stderr"
    mkdir "$sandbox/cli-config"
    printf '{"currentContext":"remote-fixture"}' > "$sandbox/cli-config/config.json"
    fixture_context=$(printf '%s' remote-fixture | sha256sum | cut -d' ' -f1)
    mkdir -p "$sandbox/cli-config/contexts/meta/$fixture_context"
    printf '{"Name":"remote-fixture","Endpoints":{"docker":{"Host":"ssh://127.0.0.1","SkipTLSVerify":false}}}'         > "$sandbox/cli-config/contexts/meta/$fixture_context/meta.json"
    test "$(DOCKER_CONFIG="$sandbox/cli-config" docker context inspect --format '{{.Endpoints.docker.Host}}')" = ssh://127.0.0.1
    DOCKER_CONFIG="$sandbox/cli-config" HTTP_PROXY=http://127.0.0.1:1 ALL_PROXY=http://127.0.0.1:1         "${fixture_cli[@]}" > "$sandbox/explicit-local.json"
    python3 - "$sandbox/explicit-local.json" <<'PY'
import json,sys
report = json.load(open(sys.argv[1]))
assert report["endpoint"] == "unix:///var/run/docker.sock"
PY
    echo "Verified remote override refusal and explicit local socket selection with an unrelated ambient context and proxy."
fi
