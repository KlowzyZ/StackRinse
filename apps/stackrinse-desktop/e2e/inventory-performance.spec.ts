import { expect, test } from "@playwright/test";
import { writeFileSync } from "node:fs";
import { connectDesktop, startFolderScan } from "./desktop-bridge";
import { scanFixture } from "./workspace";

test("measure the first page and filters over a large synthetic inventory", async ({ page }) => {
  const output = process.env.STACKRINSE_INVENTORY_PERF;
  test.skip(!output, "Optional performance capture");
  const fixture = scanFixture();
  try {
    const base = fixture.report.projects[0]!;
    const projects = Array.from({ length: 20_000 }, (_, index) => {
      const name = "synthetic-" + index.toString().padStart(5, "0");
      const path = fixture.root + "/" + name;
      return {
        ...base, path, name, logical_bytes: index + 1,
        candidates: [{ ...base.candidates[0]!, path: path + "/node_modules", logical_bytes: index + 1 }],
      };
    });
    await connectDesktop(page, fixture, { scanReport: () => ({
      ...fixture.report, insights: undefined, projects,
      totals: { logical_bytes: 200010000, reviewable_bytes: 200010000, protected_bytes: 0 },
    }) });
    await page.goto("/");
    await startFolderScan(page);
    await expect(page.getByText("Inventory measured")).toBeVisible({ timeout: 15000 });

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

    writeFileSync(output!, JSON.stringify({ input_projects: projects.length, rendered_page_rows: 40, first_page_ms, sort_ms, filter_ms }, null, 2));
  } finally {
    fixture.dispose();
  }
});
