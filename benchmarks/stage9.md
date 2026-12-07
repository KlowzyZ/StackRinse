# Stage 9 memory attribution

A GitHub-hosted Ubuntu 24.04 job built the Stage 8 baseline (`93ce7dd`) and Stage 9 candidate (`a99f3a1`) with optimized Rust and embedded production frontend assets. Four pairs used the same Xvfb, D-Bus and WebKitGTK environment with disposable profiles and 500 projects containing 30,000 generated files. Each trial recorded the first inventory, isolated bursts of eight route round trips and eight replacement scans in alternating order, and a 15-second idle sample. Every trial verified app and webview exit.

| Median in MiB | Stage 8 | Stage 9 |
| --- | ---: | ---: |
| Whole-tree PSS, ready before a scan | 422.1 | 430.1 |
| Whole-tree PSS, first inventory | 509.1 | 509.2 |
| Whole-tree PSS, after both bursts and settling | 549.9 | 555.7 |
| Whole-tree private resident pages, settled | 446.0 | 452.2 |
| Native Rust host PSS, settled | 108.6 | 108.2 |
| WebKit network process PSS, settled | 19.3 | 19.3 |
| WebKit renderer PSS, settled | 421.2 | 428.0 |
| WebKit renderer anonymous PSS, settled | 318.8 | 326.0 |

The renderer accounts for most growth. In Stage 9 samples where a burst ran first, eight route round trips added 35.0 and 39.7 MiB of renderer anonymous PSS, and eight scans added 34.4 and 40.8 MiB. None of the sampled settled phases had an open history database descriptor. The serialized IPC inventory was 413,108 UTF-8 bytes in both builds. That size identifies a transfer boundary. It does not measure peak serialization allocations or retained JavaScript objects. The Linux runner could read process page classes but did not expose WebKit JavaScript heap counts. These samples cannot separate JavaScript heap, allocator arenas and WebKit runtime caches. A separate Stage 8 A/A control ranged from approximately 402 MiB before a scan to 544 MiB after the same workload. The paired comparison shows the lack of a clear improvement, and the job-to-job variation makes small absolute changes inconclusive. [Paired raw observations](https://github.com/KlowzyZ/StackRinse/actions/runs/47942678330) · [A/A control](https://github.com/KlowzyZ/StackRinse/actions/runs/47941112596)

## Chromium heap trace

A separate production-frontend Chromium test loaded 20,000 synthetic projects and 60,000 candidate records and kept each Projects page to 40 rows. An initial heap snapshot traced retained superseded inventories to the test bridge's callback map. The bridge implemented registration but did not release drag-and-drop handlers. Native Tauri unregisters those handlers. After correcting the bridge, each of six replacement scans retained exactly one inventory array after garbage collection, with heap samples between 56.2 and 57.5 MiB. A route transition test also checks that scan setup returns drag-and-drop listener counts to baseline. These browser results address the apparent duplicate retention in the fixture. The native WebKit memory behavior remains a separate observation.

```sh
cd apps/stackrinse-desktop
npm run build
STACKRINSE_PROD_BROWSER=1 STACKRINSE_REPEAT_INVENTORY=1 \
  STACKRINSE_INVENTORY_PERF=/tmp/inventory.json npm run test:e2e -- inventory-performance.spec.ts
```
