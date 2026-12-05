import { expect, test } from "@playwright/test";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { connectDesktop } from "./desktop-bridge";
import { scanFixture } from "./workspace";

test("checks only on request and keeps prerelease selection explicit", async ({ page }) => {
  const fixture = scanFixture();
  try {
    let unavailable = false;
    let notes = "<b>Fixture notes</b>";
    const commands = await connectDesktop(page, fixture, {
      releaseCheck: (include) => {
        if (unavailable) throw new Error("GitHub release information is unavailable.");
        return {
          installed: "0.2.0-alpha.1", status: include ? "available" : "no_release",
          latest: include ? { version: "0.3.0-beta.1", prerelease: true, notes } : null,
        };
      },
    });
    await page.goto("/");
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    const channel = page.getByRole("combobox", { name: "Release channel" });
    const check = page.getByRole("button", { name: "Check for releases" });
    await expect(channel).toHaveValue("stable");
    expect(commands).not.toContain("check_for_updates");
    await check.click();
    await expect(page.getByText("There is no compatible release in this channel.")).toBeVisible();
    await channel.selectOption("prerelease");
    await expect(channel).toHaveValue("prerelease");
    expect(commands.filter((command) => command === "check_for_updates")).toHaveLength(1);
    await check.click();
    await expect(page.getByText("Version 0.3.0-beta.1")).toBeVisible();
    await page.getByText("Release notes excerpt").click();
    await expect(page.getByText("<b>Fixture notes</b>", { exact: true })).toBeVisible();
    await expect(page.getByRole("button", { name: "Install update" })).toHaveCount(0);
    const output = process.env.STACKRINSE_DISTRIBUTION_CAPTURE;
    if (output) {
      notes = "Improved workspace navigation and added support for reporting additional developer caches.";
      await check.click();
      await page.getByText("Release notes excerpt").click();
      await expect(page.getByText(notes, { exact: true })).toBeVisible();
      mkdirSync(output, { recursive: true });
      await page.getByRole("region", { name: "About StackRinse" }).scrollIntoViewIfNeeded();
      await page.screenshot({ path: join(output, "chromium-updates-dark.png"), animations: "disabled" });
    }
    await page.getByRole("button", { name: "Official releases" }).click();
    expect(commands).toContain("open_release_page");
    unavailable = true;
    await check.click();
    await expect(page.getByRole("alert")).toContainText("GitHub release information is unavailable");
    await expect(page.getByText("Version 0.3.0-beta.1")).toHaveCount(0);
  } finally {
    fixture.dispose();
  }
});

test("previews local diagnostics and handles Save cancellation", async ({ page }) => {
  const fixture = scanFixture();
  try {
    const preview = JSON.stringify({ format_version: 1, application_version: "0.2.0-alpha.1",
      operating_system: "linux", architecture: "x86_64", webview_family: "WebKitGTK",
      location_settings_schema: 1, supported_history_schema: 2, drive_discovery: false,
      local_docker_observation: true, foreground_monitoring: true,
      published_package_checks: false, automatic_update_installation: false }, null, 2);
    const commands = await connectDesktop(page, fixture, { diagnostics: { preview, saved: false } });
    await page.goto("/");
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    await page.getByRole("button", { name: "light", exact: true }).click();
    await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
    expect(commands).not.toContain("diagnostics_preview");
    await page.getByRole("button", { name: "Preview diagnostics" }).click();
    const report = page.getByLabel("Diagnostic report preview");
    await expect(report).toHaveText(preview);
    await expect(report).not.toContainText(fixture.root);
    expect(commands).not.toContain("export_diagnostics");
    const output = process.env.STACKRINSE_DISTRIBUTION_CAPTURE;
    if (output) {
      mkdirSync(output, { recursive: true });
      await report.scrollIntoViewIfNeeded();
      await page.screenshot({ path: join(output, "chromium-diagnostics-light.png"), animations: "disabled" });
    }
    await page.getByRole("button", { name: "Save JSON…" }).click();
    await expect(page.getByText("Save cancelled.")).toBeVisible();
    await expect(report).toHaveText(preview);
    await page.getByRole("button", { name: "Close preview" }).click();
    await expect(report).toHaveCount(0);
  } finally {
    fixture.dispose();
  }
});
