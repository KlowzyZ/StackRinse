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

## Automation

Stage 6 was measured against Stage 5 at `fbf1394` on Codex Cloud Linux x86-64 with three visible AMD EPYC 9V74 vCPUs, overlayfs, Rust 1.100.1 and Chromium 156. Nine paired warm release CLI scans used 500 Node projects and 30,000 generated files. Both produced identical inventories with 501 visited directories, 500 candidates and 30,748,000 logical bytes. Median elapsed time was 95.0 ms at Stage 5 and 95.7 ms at Stage 6, with 15,880 KiB peak RSS at both. Stage 6 exited 1.1–1.2 ms after SIGINT at first progress. Blocking filesystem calls were outside this measurement.

```sh
python3 benchmarks/discovery.py target/release/stackrinse \
  --baseline /path/to/stage5/stackrinse --projects 500 --files 60 --runs 9 --linux-resources
python3 benchmarks/automation.py . --target-dir target
```

The automation harness uses the real scheduler model, alert state and history store on disposable fixtures. It holds 32 profiles and 96 alerts. It measured about 17 ns per pending check across 32 profiles, 1.1 µs median to advance 32 expired schedules without replay, and 87 ns per repeat of an unchanged alert. Those are in-memory operations with settings and IPC excluded. In 31 alternating SQLite writes per condition, the median was 1.33 ms without a baseline lookup and 1.32 ms with an immediately matching baseline. This sample did not resolve a cost difference. The complete harness peaked at 12,544 KiB RSS, including SQLite and fixtures.

The disabled workbench showed zero automation run calls over a five-second browser trace. The renderer performed 5.4 ms of tasks at Stage 5 and 2.3 ms at Stage 6, with 7.71 MiB and 8.00 MiB of JavaScript heap respectively. This short trace measures Chromium renderer tasks and JavaScript heap. Whole-process desktop CPU and memory, long idle periods, and tray operation are outside its scope. Run from the app directory with `STACKRINSE_IDLE_PERF=/absolute/path/idle.json npm run test:e2e -- automation-performance.spec.ts`. Copy the test to the Stage 5 checkout for that baseline.

The browser benchmark above measured 20,000 project records and 40 rendered rows in five alternating trials per revision. Stage 5 and Stage 6 medians were 104.5 and 93.7 ms for first-page delivery, 53.7 and 51.3 ms for name sorting, and 62.6 and 59.6 ms for search. The previously reported 47.9-to-60.0 ms sorting change did not reproduce as a regression in this paired run. An intermediate cached `Intl.Collator` measured slower on the synthetic names and was removed. The explorer now reuses matching rows across sort changes and skips filtering when there are no active criteria. Browser timing ranges overlap and include Playwright and renderer scheduling.

## Stage 7 product performance

The comparison baseline is Stage 6 `46171019346d638345897ee078c41a5198c8a04b`. CLI, history and Chromium samples ran in the same Codex Cloud Linux workspace. Native desktop measurements use the same GitHub-hosted Ubuntu job for both binaries.

### Scanner, history and renderer

| Measurement | Stage 6 | Stage 7 |
| --- | ---: | ---: |
| Warm CLI scan, 500 projects and 30,000 payload files | 124.1 ms | 116.0 ms |
| CLI peak RSS | 15,888 KiB | 15,888 KiB |
| SQLite comparison, 10,000 projects and 40,000 candidates per inventory | 10.89 ms | 11.09 ms |
| Core insight derivation on the same inventory | 2.83 ms | 2.41 ms |
| First Projects page, 20,000 projects and 60,000 candidates | 111.8 ms | 101.6 ms |
| Name sorting on the same browser inventory | 73.0 ms | 57.8 ms |
| Search on the same browser inventory | 70.4 ms | 76.6 ms |
| Repeated Overview and Projects round trip | 124.1 ms | 125.2 ms |
| Chromium JavaScript heap after six round trips | 38.54 MiB | 38.35 MiB |

Nine paired release CLI scans returned identical JSON inventories with 501 visited directories and 30,748,000 observed logical bytes. Early SIGINT probes returned in about 1.1 ms in both builds. This does not bound cancellation while an OS storage call is stalled. The scanner and insight algorithms were unchanged. The paired history rerun reduced an initial 2 ms timing gap to about 0.2 ms. Each process performed 21 timed observations, and five pairs alternated which revision ran first.

Five browser trials per revision used 60,000 synthetic candidate records, long Unicode paths, a very large logical result and 64 warning records. Each Projects page rendered 40 rows. The repeated route test preserved its filter and collected the heap after garbage collection. The name-sort samples improved in this run. Search was 6.2 ms slower at the median with overlapping ranges and an unchanged filtering algorithm. Repeated navigation was comparable. These browser samples include input, rendering and Playwright scheduling and do not measure Tauri serialization or whole-process memory.

```sh
python3 benchmarks/discovery.py target/release/stackrinse --baseline /path/to/stage6/stackrinse \
  --projects 500 --files 60 --runs 9 --linux-resources
python3 benchmarks/insights.py /path/to/stage6 /path/to/stage7 --target-dir target --pairs 5
cd apps/stackrinse-desktop
STACKRINSE_INVENTORY_PERF=/tmp/inventory.json npm run test:e2e -- inventory-performance.spec.ts
```

Copy the same optional inventory spec to the baseline checkout before running the browser comparison.

### Native Linux desktop

The benchmark launches both embedded applications with the same WebKitGTK and X11 virtual display. The Rust hosts use the debug profile with debug information stripped. Their frontends use production builds. Fresh-profile runs start with isolated new WebKit and app data. Warm-profile runs reuse those data. The OS page cache is warm and is outside the fresh-profile definition. The benchmark times the WebDriver launch request, Linux process creation, WebKit navigation and contentful paint, and first observable interactive scan controls. The navigation boundary includes native and webview initialization. SQLite startup and settings load are not timed separately.

RSS comes from the Rust host and its actual descendants. Shared pages can appear in more than one RSS value. CPU uses Linux process ticks, measured after a settling period. The enabled condition runs an opted-in recovery check during the sample. Windows and macOS whole-process timings are outside this benchmark. The paired workflow also sends a native X11 close request and verifies that the app and WebKit descendants exit. [Native benchmark workflow](../.github/workflows/native-benchmark.yml)

| WebKitGTK median, three pairs per condition | Stage 6 | Stage 7 startup candidate |
| --- | ---: | ---: |
| Request to interactive scan controls, fresh profile | 966 ms | 963 ms |
| Request to interactive scan controls, warm profile | 951 ms | 952 ms |
| Process creation to WebKit navigation origin, fresh profile | 704 ms | 700 ms |
| WebKit navigation to first contentful paint, fresh / warm profile | 153 / 111 ms | 151 / 104 ms |
| Fresh idle RSS, Rust host / WebKit descendants | 190.9 / 437.2 MiB | 189.6 / 418.9 MiB |
| Warm idle RSS, Rust host / WebKit descendants | 180.5 / 401.1 MiB | 182.0 / 411.5 MiB |
| Monitoring enabled idle RSS, Rust host / WebKit descendants | 181.0 / 398.0 MiB | 180.4 / 392.6 MiB |
| Warm idle CPU, host / WebKit descendants | 0.00% / 0.12% | 0.00% / 0.12% |
| Monitoring enabled idle CPU, host / WebKit descendants | 0.00% / 0.37% | 0.00% / 0.25% |

Process creation was below the Linux clock's 10 ms resolution in most samples. CPU is per one logical core over an eight-second window following six seconds of settling. The higher warm WebKit RSS is visible in the sample medians. Its ranges overlap at 400.7–417.2 MiB for Stage 6 and 399.0–412.1 MiB for Stage 7, and fresh and enabled samples moved in the other direction. There is no consistent native memory win across launch conditions. Interactivity stayed near one second, with no material warm startup change in this sample. All normal-close trials exited. [Paired native run for startup candidate](https://github.com/KlowzyZ/StackRinse/actions/runs/47532012428)

Initial production JavaScript decreased from 111.89 kB to 99.52 kB compressed. Counting the secondary view chunks brings the Stage 7 aggregate to 117.68 kB. The smaller initial program trades a modest increase in total JavaScript for route-specific loading.

The same harness measures a scan from the native workspace controls after the warm idle sample. It uses 500 disposable projects and 30,000 generated payload files. The interval includes the inventory scan, history write, IPC and rendering. Reported native host and WebKit RSS peaks are samples taken during that interval and can miss shorter allocation spikes.

### Final product build

| Paired native Linux measurement | Stage 6 | Stage 7 |
| --- | ---: | ---: |
| Interactive controls, fresh profile | 989 ms | 977 ms |
| Interactive controls, warm profile | 966 ms | 967 ms |
| Native workspace scan through rendered inventory | 178 ms | 164 ms |
| Sampled active Rust host RSS | 183.5 MiB | 183.0 MiB |
| Sampled active WebKit descendant RSS | 461.1 MiB | 454.9 MiB |
| Warm idle Rust host RSS | 181.1 MiB | 180.1 MiB |
| Warm idle WebKit descendant RSS | 417.0 MiB | 411.8 MiB |
| Enabled idle WebKit descendant RSS | 421.7 MiB | 398.8 MiB |

Three paired measurements used the same hosted WebKitGTK configuration. Median Rust host idle CPU was below the 10 ms sampling resolution in every condition. The WebKit process tree recorded a median 0.12% of one core with the warm app idle and 0.37% with the recovery check enabled in both revisions. Native startup was near one second in both builds. The earlier candidate run had a higher warm WebKit RSS median, so the two runs together do not establish a consistent warm memory improvement. Each sample passed normal process exit. [Final paired run and raw observations](https://github.com/KlowzyZ/StackRinse/actions/runs/47533527102)

## Optimized desktop resource comparison

The native workflow builds the Stage 7 baseline (`848b7a6`) and the candidate on the same hosted Linux runner with Cargo's optimized release profile and embedded production assets. It records Linux RSS, PSS and resident private pages separately for the Rust host and its observed descendants. RSS can count shared pages in multiple processes. PSS divides the cost of a shared resident page among its mappings. Private memory is the sum of private clean, dirty and hugetlb pages in `smaps_rollup`. A phase with unreadable fields reports the affected aggregate as unavailable.

The warm sample records active scan RSS and CPU, then repeats route navigation and workspace scans before measuring settled memory again. CPU deltas include process identities that are observed at both ends of the sample and can miss short-lived processes. Active RSS is sampled independently of smaps reads. Enabled idle runs a real opted-in recovery observation. The launch profile is isolated and the OS page cache remains warm. [Workflow](../.github/workflows/native-benchmark.yml)

See the [Stage 8 release-build measurements](stage8.md) for the optimized paired results, fixture definitions, sample limits and renderer search investigation.

See the [Stage 9 memory attribution study](stage9.md) for separate scan and navigation phases, renderer composition and Chromium inventory retention diagnostics.
