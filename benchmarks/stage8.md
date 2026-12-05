# Stage 8 release-build measurements

Stage 7 is `848b7a617c65e9aab37ee3e4310282ea07e5d0cc`. Stage 8 used the integrated product tree at `4eb37193af8c10817fd750868eb3f79e074473c6`. The desktop measurements use the same pinned Rust 1.100.1 toolchain, optimized Cargo build, and embedded production React assets for both revisions. The Stage 7 debug desktop results are retained for historical context and were excluded from the comparison.

## Scanner and frontend

The cloud Linux CLI comparison used the same byte-identical optimized executable at both revisions. A warm 15-pair run on Linux 6.18.64 x86-64 and overlayfs measured 91.1 and 93.2 ms at the median, with the same 15,840 KiB peak RSS. Both observed 500 candidates, 501 inspected directories, and 30,748,000 logical bytes. All early cancellation probes returned within 1.17 ms. The first nine-pair run showed 132.2 and 165.8 ms during concurrent frontend builds. The byte identity and quiet rerun show the variability of this shared Cloud workload. These cancellation probes do not bound blocked OS storage calls.

| Production JavaScript size | Stage 7 | Stage 8 |
| --- | ---: | ---: |
| Initial entry, raw bytes | 332,249 | 332,427 |
| Initial entry, gzip bytes | 98,965 | 99,060 |
| All JavaScript chunks, gzip bytes | 117,110 | 118,534 |
| Settings chunk, gzip bytes | 1,417 | 2,750 |

Both builds used Vite 6.4.6 with the same lockfile. Gzip values sum deterministic per-file gzip sizes and exclude stylesheets, fonts and images. The update and diagnostic UI loads with Settings.

## Search investigation

The Chromium 156 workload renders 40 rows from an inventory of 20,000 projects and 60,000 candidates with long Unicode paths and warning records. It measures the first page, name sorting, first query, sixteen alternating filtered and empty states observed in the renderer, and repeated Overview/Projects navigation. V8 heap samples follow an explicit collection. The timings describe the browser test environment. The first-query and navigation measures include Playwright input and wait overhead.

An experimental shared path index reduced repeated input from 17.0 to 8.3 ms in five trials per version. It raised the first query from 61.9 to 83.8 ms and added 5.4 MiB of retained renderer heap. The shipped implementation avoids an index and uses default Unicode lowercasing for the English mapping, with the browser's locale-sensitive path for other languages. English and Turkish browser contexts cover the behavior.

| Explorer benchmark, median of five alternating trials | Stage 7 | Stage 8 |
| --- | ---: | ---: |
| First Projects page | 91.0 ms | 94.8 ms |
| Name sorting | 50.6 ms | 49.6 ms |
| First filtered result | 68.2 ms | 65.2 ms |
| Repeated query, renderer | 17.8 ms | 16.9 ms |
| Overview and Projects round trip | 118.9 ms | 117.6 ms |
| JavaScript heap after six round trips | 38.43 MiB | 38.43 MiB |

The search observations show a small improvement with overlapping ranges. The first page was 3.8 ms slower at the median. The sample does not establish a first-page regression independent of timing variability. Relative to the Stage 7 76.6 ms browser search result, the measured Stage 7 baseline in this environment was already quicker before changing the search code.

## Native measurement boundaries

Linux RSS counts resident pages per process and can double-count shared memory. PSS apportions shared pages. The private figure sums private clean, dirty and huge pages within the observed process tree. Windows private working set describes resident pages exclusive to the process, while private bytes include private committed memory that may be paged out. The two OS metric sets have different definitions. The browser JavaScript heap is a separate renderer-only measure and is outside both native memory totals.

The Linux test has three isolated configuration samples per build and phase. Runtime version and CPU model affect results. Its active sample includes the native inventory work, SQLite, IPC and rendering. Idle CPU is reported as a percentage of one logical core over roughly eight seconds. Active memory is sampled, and short peaks can fall between samples. Post-repeat memory includes runtime caches after an initial scan and four additional scans, with repeated navigation. A higher settled sample does not identify a JavaScript leak. Cold operating-system caches, GPU memory, native renderer JS heap, blocked-storage cancellation and macOS process-tree measurement were outside this run.

The Windows test measures the time to an enabled renderer control through UI Automation. Fresh and warm labels refer to WebView2 profiles on the same disposable hosted account. Private memory comes from the Windows process performance counters. CPU is calculated only when the same process identities are present at both ends of the observation. The benchmark checks normal window close and disappearance of the WebView2 tree.

## Optimized Linux desktop

Ubuntu 24.04 under Xvfb with WebKitGTK 2.52.6, from three alternating samples per build and phase.

| Linux median | Stage 7 | Stage 8 |
| --- | ---: | ---: |
| Interactive controls, fresh profile | 1,207 ms | 1,007 ms |
| Interactive controls, warm profile | 1,003 ms | 993 ms |
| Warm process creation to WebKit navigation origin | 735 ms | 738 ms |
| Warm navigation to first contentful paint | 120 ms | 119 ms |
| Warm host RSS / WebKit tree summed RSS | 175.5 / 399.2 MiB | 175.2 / 399.1 MiB |
| Warm host PSS / WebKit tree PSS | 100.4 / 295.3 MiB | 99.8 / 295.0 MiB |
| Warm whole-tree PSS / private resident | 397.1 / 300.9 MiB | 396.5 / 300.2 MiB |
| Enabled idle whole-tree PSS / private resident | 392.5 / 297.4 MiB | 393.1 / 297.9 MiB |
| Warm host / WebKit tree idle CPU, one-core basis | Below resolution / 0.12% | Below resolution / 0.12% |
| Enabled host / WebKit tree idle CPU, one-core basis | 0.12% / 0.50% | Below resolution / 0.25% |
| Native scan through rendered inventory | 260 ms | 268 ms |
| Active host / WebKit tree CPU | 200 / 530 ms | 200 / 530 ms |
| Sampled active host / WebKit tree RSS | 178.5 / 442.2 MiB | 178.5 / 441.5 MiB |
| After repeated scans and navigation, whole-tree PSS | 502.5 MiB | 521.8 MiB |
| After repeated scans and navigation, private resident | 407.3 MiB | 425.0 MiB |
| Executable bytes | 17,848,640 | 18,083,744 |

WebKit accounts for most of the resident memory and the measured 19.3 MiB post-repeat PSS increase. The host's post-repeat PSS changed from 105.1 to 104.7 MiB. Idle and the first active scan were near parity. A separate [unchanged-code control](https://github.com/KlowzyZ/StackRinse/actions/runs/47576241855) put the Stage 7 post-repeat samples between 513.4 and 520.6 MiB and moved the same-workload candidate median in the opposite direction. These results identify the repeat-workload cost and the process group responsible. They do not resolve causation or establish a leak. The second run of the same integrated binaries measured 505.4 → 510.6 MiB after repeats and 392.7 → 395.6 MiB at warm idle. The post-repeat ranges overlapped in the rerun (503.3–522.3 MiB and 507.9–519.0 MiB). Its warm readiness went from 954 to 962 ms, reversing the small change in the first run, and the active scan went from 194 to 205 ms with overlapping ranges. Native renderer allocation tracing and longer repeated-scan runs are still needed. One baseline fresh-profile launch took 3.09 s, so the fresh-profile result does not establish a startup gain. Process creation was below the 10 ms Linux sampling resolution and the navigation boundary includes host and webview initialization. [First paired run](https://github.com/KlowzyZ/StackRinse/actions/runs/47578473512/attempts/1) · [Linux repeat](https://github.com/KlowzyZ/StackRinse/actions/runs/47578473512/attempts/2)

## Optimized Windows desktop

Windows NT 10.0.26100, WebView2 Evergreen 158.0.4370.45 and Intel Xeon Platinum 8573C, with three alternating warm samples per build.

| Warm WebView2 profile, median | Stage 7 | Stage 8 |
| --- | ---: | ---: |
| Enabled New scan control | 665 ms | 681 ms |
| Rust host private working set | 3.5 MiB | 3.5 MiB |
| WebView2 tree private working set | 69.4 MiB | 69.7 MiB |
| Whole-tree private working set | 72.9 MiB | 73.2 MiB |
| Whole-tree private bytes | 109.7 MiB | 110.5 MiB |
| Whole-tree summed working set | 329.1 MiB | 330.5 MiB |
| Rust host idle CPU, one-core basis | Below resolution | Below resolution |
| WebView2 idle CPU, one-core basis | 0.37% | Below resolution |
| Executable bytes | 14,267,392 | 16,366,592 |

The single fresh WebView2 profile took 5.12 s for the baseline, run first on the VM, and 0.75 s for the current build. Startup order and initial runtime setup were uncontrolled in that phase. Warm latency ranges overlapped (638–704 ms and 588–704 ms). WebView2 accounted for about 95% of private resident memory. The host image grew by 2.0 MiB alongside the new native TLS release checker, while host resident memory remained close. The Windows measurements cover idle and native close with automation disabled. [Paired production runs and raw Linux and Windows samples](https://github.com/KlowzyZ/StackRinse/actions/runs/47578473512)
