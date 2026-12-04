import { expect, test } from "@playwright/test";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { connectDesktop, startFolderScan } from "./desktop-bridge";
import { scanFixture } from "./workspace";

test("ranks real inventory evidence, links to the artifact, and shows compatible decreases", async ({ page }) => {
  const fixture = scanFixture((root) => writeFileSync(join(root, "atlas-console/package-lock.json"), '{"lockfileVersion":3}'));
  try {
    const commands = await connectDesktop(page, fixture, { scanReport: fixture.rescan });
    await page.setViewportSize({ width: 1280, height: 920 });
    await page.goto("/");
    await startFolderScan(page);
    await expect(page.getByText("Inventory measured")).toBeVisible();
    writeFileSync(join(fixture.root, "relay-engine/target/debug/librelay.rlib"), Buffer.alloc(65536));
    await startFolderScan(page);
    await expect(page.getByText("Inventory measured")).toBeVisible();
    await page.getByRole("button", { name: "Explore insights" }).click();
    await expect(page.getByRole("heading", { name: "Where to investigate first" })).toBeVisible();
    await expect(page.getByRole("heading", { name: "Decreasing project storage" })).toBeVisible();
    const recommendation = page.getByRole("button", { name: /atlas-console · node_modules/ });
    const item = recommendation.locator("../..");
    await item.getByText("Detection evidence and regeneration").click();
    await expect(item.getByText(/matching lockfile/)).toBeVisible();
    await expect(item.getByText(/package-lock\.json/)).toBeVisible();
    await expect(item.getByText("npm ci", { exact: true })).toBeVisible();
    await expect(page.getByRole("region", { name: "Where to investigate first" }).getByText(/protected content/)).toHaveCount(0);
    expect(commands).not.toContain("dry_run");
    const capture = process.env.STACKRINSE_INSIGHTS_CAPTURE;
    if (capture) {
      mkdirSync(capture, { recursive: true });
      await page.locator("#main-content").evaluate((node) => { node.scrollTop = 0; });
      await page.screenshot({ path: join(capture, "browser-dark-insights.png"), animations: "disabled" });
      await item.evaluate((node) => node.scrollIntoView({ block: "center", behavior: "instant" }));
      await page.screenshot({ path: join(capture, "browser-insights-evidence.png"), animations: "disabled" });
      await page.getByRole("button", { name: "Settings" }).click();
      await page.getByRole("button", { name: "light" }).click();
      await page.getByRole("button", { name: "Storage Insights" }).click();
      await page.screenshot({ path: join(capture, "browser-light-insights.png"), animations: "disabled" });
    }
    await recommendation.click();
    await expect(page.getByRole("textbox", { name: "Filter candidate paths" })).toHaveValue(/node_modules/);
    await expect(page.getByText("Observed lockfiles / checksums · package-lock.json")).toBeVisible();
    await expect(page.getByText("Observed in this scan", { exact: false })).toBeVisible();
    await page.getByRole("button", { name: "Protect project", exact: true }).click();
    await page.locator(".pageHead .back").click();
    await expect(page.getByText("Run a new, complete scan to see a ranking.")).toBeVisible();
    await expect(recommendation).toHaveCount(0);
  } finally {
    fixture.dispose();
  }
});
