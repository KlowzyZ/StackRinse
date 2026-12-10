#!/usr/bin/env bash
# Genuine package-manager cache fixture. Install and inspect only inside this directory.
set -euo pipefail
repo=$(pwd)
case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) ;;
  *) exit 2 ;;
esac
fixture=$(mktemp -d "${RUNNER_TEMP:-/tmp}/stackrinse-bun.XXXXXX")
trap 'rm -rf -- "$fixture"' EXIT
mkdir -p "$fixture/npm" "$fixture/project" "$fixture/home"
touch "$fixture/user.npmrc" "$fixture/global.npmrc"
export npm_config_cache="$fixture/npm-cache"
export npm_config_userconfig="$fixture/user.npmrc"
export npm_config_globalconfig="$fixture/global.npmrc"
npm install --ignore-scripts --no-audit --no-fund --prefix "$fixture/npm" @oven/bun-linux-x64@1.3.5
bun_tool="$fixture/npm/node_modules/@oven/bun-linux-x64/bin/bun"
test "$("$bun_tool" --version)" = 1.3.5
cat > "$fixture/project/package.json" <<'JSON'
{"name":"stackrinse-bun-fixture","private":true,"dependencies":{"is-number":"7.0.0","@types/node":"20.0.0"}}
JSON
(
  cd "$fixture/project"
  HOME="$fixture/home" BUN_INSTALL_CACHE_DIR="$fixture/cache" "$bun_tool" install --ignore-scripts --no-progress
)
printf 'outside package trees\n' > "$fixture/cache/unrelated.txt"
BUN_INSTALL_CACHE_DIR="$fixture/cache" cargo run --locked --manifest-path "$repo/Cargo.toml" -q -p stackrinse-cli -- storage --measure bun-packages --json > "$fixture/report.json"
python3 - "$fixture" <<'PY'
import json
import sys
from pathlib import Path

fixture = Path(sys.argv[1])
root = fixture / "cache"
packages = sorted(directory for directory in root.glob("*@*@@@*") if directory.is_dir())
packages.extend(sorted(directory for directory in root.glob("@*/**/*@*@@@*")
                       if directory.parent.parent == root and directory.is_dir() and not directory.is_symlink()))
assert {entry.name for entry in packages} == {"is-number@7.0.0@@@1", "node@20.0.0@@@1"}
expected = sum(path.stat().st_size for package in packages for path in package.rglob("*") if path.is_file() and not path.is_symlink())
report = json.loads((fixture / "report.json").read_text())
row, = report["observations"]
assert row["id"] == "bun-packages" and report["complete"]
assert report["unique_logical_bytes"] == expected and expected > 0, (report, expected)
print(f"Bun 1.3.5 yielded {len(packages)} verified package directories and {expected:,} logical bytes.")
PY
