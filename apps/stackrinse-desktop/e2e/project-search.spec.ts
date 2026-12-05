import { expect, test } from "@playwright/test";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { connectDesktop, startFolderScan } from "./desktop-bridge";
import { scanFixture } from "./workspace";

for (const locale of ["en-US", "tr-TR"]) {
  test.describe(locale, () => {
    test.use({ locale });
    test("finds project paths using the browser's case mapping", async ({ page }) => {
      const fixture = scanFixture((root) => {
        const project = join(root, "ISTANBUL");
        const target = join(project, "target");
        mkdirSync(target, { recursive: true });
        writeFileSync(join(project, "Cargo.toml"), '[package]\nname = "istanbul-tools"\n');
        writeFileSync(join(target, ".rustc_info.json"), "{}");
      });
      try {
        await connectDesktop(page, fixture);
        await page.goto("/");
        expect(await page.evaluate(() => new Intl.Collator().resolvedOptions().locale)).toBe(locale);
        // Emulated Intl locale and the engine's default lowercase mapping can differ.
        const query = await page.evaluate(() => "ISTANBUL".toLocaleLowerCase());
        await startFolderScan(page);
        await expect(page.getByText("Inventory measured", { exact: true })).toBeVisible();
        await page.getByRole("button", { name: "Projects", exact: true }).click();
        await page.getByRole("textbox", { name: "Search projects" }).fill(query);
        await expect(page.locator(".projectRow")).toHaveCount(1);
        await expect(page.locator(".projectRow")).toContainText("ISTANBUL");
      } finally {
        fixture.dispose();
      }
    });
  });
}
