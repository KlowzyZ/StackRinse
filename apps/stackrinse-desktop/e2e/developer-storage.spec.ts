import { expect, test } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { StorageLocation, StorageReport } from "../src/developer-storage";
import { connectDesktop } from "./desktop-bridge";
import { scanFixture } from "./workspace";

test("developer storage is opt-in and remains separate from project review", async ({ page }) => {
  const fixture = scanFixture();
  try {
    const npm = join(fixture.root, "developer", "npm");
    const pnpm = join(fixture.root, "developer", "pnpm");
    const sdk = join(fixture.root, "developer", "android-sdk");
    const files = [
      [join(npm, "_cacache/content-v2/sha512", "fixture"), 2621440],
      [join(pnpm, "v11/files/ab", "fixture"), 1048576],
      [join(sdk, "platforms/android-35", "android.jar"), 65536],
      [join(sdk, "platforms/android-35", "source.properties"), 38],
    ] as const;
    for (const [path, size] of files) {
      mkdirSync(join(path, ".."), { recursive: true });
      writeFileSync(path, Buffer.alloc(size));
    }
    const cli = (args: string[]) => JSON.parse(execFileSync("cargo", [
      "run", "--locked", "--quiet", "-p", "stackrinse-cli", "--", "storage", ...args, "--json",
    ], {
      encoding: "utf8",
      env: { ...process.env, npm_config_cache: npm, npm_config_store_dir: pnpm, ANDROID_HOME: sdk },
    }));
    const catalog = (cli([]) as StorageLocation[]).filter((row) => [npm, pnpm, sdk].some((path) => row.path.startsWith(path)));
    const report: StorageReport = cli(["--measure", "npm-content", "--measure", "pnpm-store-v11"]);
    expect(report.unique_logical_bytes).toBe(3670016);
    const commands = await connectDesktop(page, fixture, { storage: { catalog, report } });
    await page.setViewportSize({ width: 1250, height: 860 });
    await page.goto("/");
    const overview = page.getByRole("button", { name: "Explore developer storage" });
    await expect(overview).toBeVisible();
    expect(commands).not.toContain("storage_catalog");
    await overview.click();

    const measure = page.getByRole("button", { name: "Measure selected" });
    const remember = page.getByRole("checkbox", { name: "Save this measurement in History" });
    await expect(measure).toBeDisabled();
    await expect(remember).not.toBeChecked();
    await expect(page.getByText("Unmeasured")).toHaveCount(3);
    await page.getByRole("combobox", { name: "Storage classification" }).selectOption("sdk");
    await expect(page.getByRole("checkbox", { name: /Android/ })).toBeVisible();
    await expect(page.getByRole("checkbox", { name: /pnpm/ })).toBeHidden();
    await page.getByRole("combobox", { name: "Storage classification" }).selectOption("");
    await page.getByRole("checkbox", { name: /^npm/ }).check();
    await page.getByRole("checkbox", { name: /^pnpm/ }).check();
    expect(commands).not.toContain("scan_developer_storage");
    await measure.click();
    const metrics = page.getByRole("region", { name: "Current developer storage measurement" });
    await expect(metrics.getByText("3.5 MiB", { exact: true })).toBeVisible();
    await page.getByRole("combobox", { name: "Sort storage locations" }).selectOption("size");
    await expect(page.locator(".developerLocation").first()).toContainText("npm · Content cache");
    expect(commands).not.toContain("dry_run");

    await page.getByRole("button", { name: "Overview", exact: true }).click();
    await overview.click();
    await expect(page.getByRole("checkbox", { name: /^npm/ })).toBeChecked();
    await expect(page.getByRole("combobox", { name: "Sort storage locations" })).toHaveValue("size");

    const output = process.env.STACKRINSE_STORAGE_CAPTURE;
    if (output) {
      mkdirSync(output, { recursive: true });
      await page.screenshot({ path: join(output, "browser-dark-developer-storage.png"), animations: "disabled" });
      await page.getByRole("button", { name: "Settings" }).click();
      await page.getByRole("button", { name: "light" }).click();
      await page.getByRole("button", { name: "Developer Storage" }).click();
      await expect(metrics).toBeVisible();
      await page.screenshot({ path: join(output, "browser-light-developer-storage.png"), animations: "disabled" });
    }
  } finally {
    fixture.dispose();
  }
});
