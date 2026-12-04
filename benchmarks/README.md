# Discovery benchmark

Build the optimized CLI, then use Python 3 to generate and measure a temporary workspace.

```sh
cargo build --release -p stackrinse-cli
python3 benchmarks/discovery.py target/release/stackrinse
```

On Windows, use `py benchmarks/discovery.py target/release/stackrinse.exe`. Set `--projects`, `--files` and `--runs` to vary the shape or sample count. The default tree contains 240 Node.js projects with 50 generated 1 KiB files each plus package metadata.

The script checks project discovery, then measures complete warm-cache CLI processes with normal output suppressed. JSON output records each elapsed time in seconds, the median, fixture parameters, platform and CLI version. Fixture creation and validation are outside the timed region. Use the same host, filesystem, build profile and parameters for comparisons. The script removes its own temporary tree when it finishes.

To compare two revisions, build both with the same Rust toolchain and save the baseline binary outside the build directory. The comparison verifies equal JSON inventories on the same fixture, then alternates which binary runs first in each measured pair. For source-heavy discovery, add `--source-dirs 40` to place ordinary source folders alongside generated outputs.

```sh
python3 benchmarks/discovery.py target/release/stackrinse --baseline /path/to/baseline --runs 15
python3 benchmarks/discovery.py target/release/stackrinse --baseline /path/to/baseline --projects 360 --files 20 --source-dirs 40 --runs 15
```

## Mixed ecosystems

The mixed workload copies actual Dart Pub, Composer, Gradle, Ruff, mypy and Bun outputs into nested workspaces. It adds ordinary source directories and an incomplete Dart lookalike. Bun is a negative fixture. The script checks the observed paths, classification and completeness before timing. Sprint 4 and Sprint 5 intentionally discover different inventories on this workload.

Generate the disposable outputs in a development environment with the fixture tools, then benchmark both release binaries against that same tree. The scanner tests use small committed excerpts and run without these additional toolchains.

```sh
python3 benchmarks/generate_tool_fixtures.py /tmp/stackrinse-tool-fixtures
python3 benchmarks/discovery.py target/release/stackrinse \
  --baseline /path/to/sprint-4/stackrinse \
  --mixed-fixtures /tmp/stackrinse-tool-fixtures/fixtures \
  --copies 64 --source-dirs 24 --runs 21
```

Sprint 5 used Dart 3.14.1, Composer 2.10.3, Gradle 9.3.1 with JDK 21, Ruff 0.17.6, mypy 2.4.1 and Bun 1.4.5. Tool versions can change which files they produce. The generator creates a new directory, uses local or empty dependency graphs, and saves tool state outside the scanned fixtures.

## Scan Experience 2.0

On Linux, append `--linux-resources` to report per-process maximum RSS and run three SIGINT probes per binary. Each probe waits for real TTY progress and verifies exit 130, a cancelled report, and zero reviewable bytes.

Cloud Linux x86-64 on overlayfs, Rust 1.100.1. The shared synthetic comparison used the baseline at `9bad6e7`, 1,000 Node.js projects, 60 source directories and 40 generated files per project, with nine warm alternating runs. Both inventories contained 62,001 visited directories, 1,000 candidates, and 41,016,000 observed logical bytes. The optimized CLI measured approximately 625 ms baseline and 616 ms candidate, with a kernel-reported maximum RSS of 19,272 KiB for both. The median time from SIGINT to exit was about 1.1 ms for each. The cancellation measurements describe early progress on this fixture and do not bound blocking filesystem calls. This is a Linux CLI comparison, with no HDD, NVMe, or Windows whole-drive performance qualification.

```sh
python3 benchmarks/discovery.py target/release/stackrinse \
  --baseline /path/to/baseline/stackrinse --projects 1000 --files 40 \
  --source-dirs 60 --runs 9 --linux-resources
```

## Developer Storage

On Linux, run the separate package cache benchmark with a release CLI. The fixture writes 32,000 small files and one hard link for every ten files into a temporary npm content cache. The test checks path bytes, repeated-link attribution and the unique logical total. It captures peak process RSS via wait4, counts terminal progress events and measures cancellation after the first progress event.

```sh
cargo build --release --locked -p stackrinse-cli
python3 benchmarks/developer_storage.py target/release/stackrinse
```

Compare the existing project scan separately with `benchmarks/discovery.py --baseline`. These warm synthetic measurements describe the tested Cloud filesystem and CPU. Drive hardware, allocation, cold-cache behavior and stalled filesystem operations require separate measurements.

On Codex Cloud Linux 6.18.64, a seven-run warm Node fixture with 500 projects and 30,000 payload files took a median 115.1 ms at the Stage 3 baseline and 117.6 ms with Stage 4. Both measured 500 candidates and 30,748,000 logical bytes, visited 501 directories, and peaked at 15.8 MiB RSS. All cancellation samples returned in 1.2 ms or less after the first visible progress.

The separate cache fixture included 35,200 paths in 258 directories. Stage 4 measured 36,044,800 path logical bytes, including 3,276,800 repeated-link bytes, for 32,768,000 unique logical bytes. The seven-run warm median was 115.6 ms and peak RSS was 13.1 MiB. It emitted two progress events and exited 1.2–1.4 ms after SIGINT at the first progress event. These fixtures compare one existing workload and characterize the new one. They do not measure browser rendering throughput or physical allocation.

## Storage Insights

Build both release CLIs. Compare project inventory scanning with `discovery.py --baseline <stage-4-binary> --ignore-guidance`. The optional flag skips only regeneration text and additive lockfile names when validating the two reports. All inventory counts, measurements, classifications and provenance still have to agree.

On Linux, run `python3 benchmarks/insights.py <stage-4-checkout> <stage-5-checkout> --target-dir <build-directory>`. The harness compiles the actual history repository code without a webview. Each run records two complete synthetic inventories of 10,000 projects and 40,000 candidates into a temporary database. It verifies the delta and growing-project count before measuring 21 fresh SQLite comparisons. Stage 5 additionally derives 21 insight views from the already loaded inventory. Peak RSS includes fixture objects and SQLite.

For browser interaction coverage, from the desktop app directory set `STACKRINSE_INVENTORY_PERF=/absolute/path/results.json` and run `npm run test:e2e -- inventory-performance.spec.ts`. The test projects a disposable CLI fixture to 20,000 synthetic rows through the desktop bridge and checks that the explorer mounts only 40 rows at a time. Reported interaction times include Chromium and Playwright scheduling. Running the same test against Stage 4 requires copying this test file to that checkout.

The Cloud Linux runs measured 181.8 ms at Stage 4 and 177.3 ms at Stage 5 for a warm 500-project scan with 30,000 payload files. Both peaked at 15.5 MiB RSS. SQLite comparison took 9.89 ms at Stage 4 and 10.37 ms at Stage 5. Insight derivation took 2.35 ms, with the complete history and insight harness peaking at 41.7 MiB. The browser workload rendered a 40-row first page at both stages. The preliminary browser samples include variable scheduler overhead and are not performance thresholds.
