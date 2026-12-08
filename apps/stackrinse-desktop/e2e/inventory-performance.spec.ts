import { expect, test } from "@playwright/test";
import { writeFileSync } from "node:fs";
import { connectDesktop, startFolderScan } from "./desktop-bridge";
import { scanFixture } from "./workspace";
import type { Report } from "../src/model";

test("measure the first page and filters over a large synthetic inventory", async ({ page }) => {
  const output = process.env.STACKRINSE_INVENTORY_PERF;
  test.skip(!output, "Optional performance capture");
  const repeatScans = process.env.STACKRINSE_REPEAT_INVENTORY === "1";
  if (repeatScans) test.setTimeout(120_000);
  const fixture = scanFixture();
  try {
    const base = fixture.report.projects[0]!;
    const projects = Array.from({ length: 20_000 }, (_, index) => {
      const name = "synthetic-" + index.toString().padStart(5, "0");
      const path = fixture.root + "/" + "naïve-開発-".repeat(10) + "/" + name;
      const logical_bytes = index === 19_999 ? 9_012_345_678_901 : (index + 1) * 3;
      return {
        ...base, path, name, logical_bytes,
        candidates: ["node_modules", "target", "cache"].map((folder, i) => ({
          ...base.candidates[0]!, path: path + "/" + folder,
          logical_bytes: Math.floor(logical_bytes / 3) + (i === 0 ? logical_bytes % 3 : 0),
        })),
      };
    });
    const total = projects.reduce((bytes, project) => bytes + project.logical_bytes, 0);
    const report = {
      ...fixture.report, insights: undefined, projects,
      warnings: Array.from({ length: 64 }, (_, i) => `Synthetic incomplete location ${i}`),
      totals: { logical_bytes: total, reviewable_bytes: total, protected_bytes: 0 },
    };
    await connectDesktop(page, fixture, { scanReport: () => report });
    await page.goto("/");
    if (repeatScans) {
      // Avoid a large JavaScript literal injected by the Playwright binding.
      // The real renderer receives a new JSON inventory for every scan here.
      await page.route("**/synthetic-inventory.json", (route) => route.fulfill({ json: report }));
      await page.evaluate(() => {
        const webview = window as unknown as {
          __TAURI_INTERNALS__: { invoke: (name: string, args: unknown) => Promise<unknown> };
          liveInventoryArrays: () => number;
        };
        const nativeInvoke = webview.__TAURI_INTERNALS__.invoke;
        const inventories: WeakRef<Report["projects"]>[] = [];
        webview.__TAURI_INTERNALS__.invoke = async (command, args) => {
          if (command !== "scan") return nativeInvoke(command, args);
          const current: Report = await (await fetch("/synthetic-inventory.json")).json();
          inventories.push(new WeakRef(current.projects));
          return current;
        };
        webview.liveInventoryArrays = () => inventories.filter((item) => item.deref()).length;
      });
    }
    await startFolderScan(page);
    await expect(page.getByText("Partial inventory", { exact: true })).toBeVisible({ timeout: 15000 });

    const rows = page.locator(".projectRow");
    const start = performance.now();
    await page.getByRole("button", { name: "Projects", exact: true }).click();
    await expect(rows.first()).toContainText("synthetic-19999");
    const first_page_ms = performance.now() - start;
    expect(await rows.count()).toBe(40);

    const sort = page.getByRole("combobox", { name: "Sort projects" });
    const sortStarted = performance.now();
    await sort.selectOption("name");
    await expect(rows.first()).toContainText("synthetic-00000");
    const sort_ms = performance.now() - sortStarted;
    const filterStarted = performance.now();
    const search = page.getByRole("textbox", { name: "Search projects" });
    await search.fill("synthetic-14000");
    await expect(rows).toHaveCount(1);
    await expect(rows.first()).toContainText("synthetic-14000");
    const filter_ms = performance.now() - filterStarted;
    const repeated_search_ms = await page.evaluate(async () => {
      const input = document.querySelector<HTMLInputElement>('input[aria-label="Search projects"]')!;
      const heading = document.querySelector(".panel .sectionHead")!;
      const setValue = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
      const durations: number[] = [];
      for (let i = 0; i < 16; i++) {
        const query = i % 2 ? "SYNTHETIC-14000" : "missing-" + i;
        const expected = i % 2 ? "1 project" : "0 projects";
        durations.push(await new Promise<number>((resolve, reject) => {
          const start = performance.now();
          const timer = window.setTimeout(() => {
            watch.disconnect();
            reject(new Error("Search did not render the expected result for " + query));
          }, 3000);
          const watch = new MutationObserver(() => {
            if (!heading.firstElementChild?.textContent?.trim().startsWith(expected)) return;
            watch.disconnect();
            clearTimeout(timer);
            resolve(performance.now() - start);
          });
          watch.observe(heading, { childList: true, characterData: true, subtree: true });
          setValue.call(input, query);
          input.dispatchEvent(new Event("input", { bubbles: true }));
        }));
      }
      return durations;
    });

    const devtools = await page.context().newCDPSession(page);
    await devtools.send("Performance.enable");
    async function heapKib() {
      await devtools.send("HeapProfiler.collectGarbage");
      const { metrics } = await devtools.send("Performance.getMetrics");
      return (metrics.find(({ name }) => name === "JSHeapUsedSize")?.value ?? 0) / 1024;
    }
    const heap_before_kib = await heapKib();
    const repeat_navigation_ms: number[] = [];
    const workspace = page.getByRole("navigation", { name: "Workspace" });
    for (let i = 0; i < 6; i++) {
      const start = performance.now();
      await workspace.getByRole("button", { name: "Overview", exact: true }).click();
      await expect(page.getByText("Partial inventory", { exact: true })).toBeVisible();
      await workspace.getByRole("button", { name: "Projects", exact: true }).click();
      await expect(rows.first()).toContainText("synthetic-14000");
      repeat_navigation_ms.push(performance.now() - start);
    }
    const heap_after_kib = await heapKib();
    const heap_after_replacement_scans_kib: number[] = [];
    const live_inventory_arrays: number[] = [];
    if (repeatScans) {
      for (let i = 0; i < 6; i++) {
        await startFolderScan(page);
        await expect(page.getByText("Partial inventory", { exact: true })).toBeVisible();
        await workspace.getByRole("button", { name: "Projects", exact: true }).click();
        await expect(rows.first()).toContainText("synthetic-14000");
        heap_after_replacement_scans_kib.push(await heapKib());
        live_inventory_arrays.push(await page.evaluate(() =>
          (window as unknown as { liveInventoryArrays: () => number }).liveInventoryArrays()));
      }
      // A GC boundary may leave the previous render live temporarily. Old reports must not accumulate.
      expect(Math.max(...live_inventory_arrays)).toBeLessThanOrEqual(2);
    }
    writeFileSync(output!, JSON.stringify({ input_projects: projects.length, input_candidates: projects.length * 3,
      rendered_page_rows: 40, first_page_ms, sort_ms, filter_ms, repeated_search_ms, repeat_navigation_ms,
      heap_before_kib, heap_after_kib, heap_after_replacement_scans_kib, live_inventory_arrays }, null, 2));
  } finally {
    fixture.dispose();
  }
});
