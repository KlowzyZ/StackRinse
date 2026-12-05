import { expect, test } from "@playwright/test";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { connectDesktop } from "./desktop-bridge";
import { scanFixture } from "./workspace";

test("profiles preview exact scope, start paused, and never open dry-run review", async ({ page }) => {
  const fixture = scanFixture();
  try {
    const commands = await connectDesktop(page, fixture);
    await page.setViewportSize({ width: 1280, height: 930 });
    await page.goto("/");
    await page.getByRole("button", { name: "Automation", exact: true }).click();
    await expect(page.getByText("No background activity")).toBeVisible();
    expect(commands).not.toContain("automation_run");
    await page.getByRole("button", { name: "New profile", exact: true }).click();
    await page.getByRole("textbox", { name: "Profile name" }).fill("Workspace review");
    await page.getByRole("button", { name: "Add folders" }).click();
    await page.getByRole("combobox", { name: "Schedule", exact: true }).selectOption("weekly");
    await expect(page.getByRole("checkbox", { name: "Enable schedule while the app is open" })).not.toBeChecked();
    await page.getByRole("button", { name: "Review scope" }).click();
    await expect(page.getByText("Exact scope to save")).toBeVisible();
    await expect(page.locator(".profileReview")).toContainText(fixture.root);
    await page.getByRole("button", { name: "Save profile" }).click();
    const profile = page.getByRole("article").filter({ has: page.getByRole("heading", { name: "Workspace review" }) });
    await expect(profile.getByText("Paused")).toBeVisible();
    await profile.getByRole("button", { name: "Run now" }).click();
    await expect(page.getByRole("region", { name: "Recent profile runs" }).getByText("Complete")).toBeVisible();
    await profile.getByRole("button", { name: "Edit or resume" }).click();
    await page.getByRole("checkbox", { name: "Enable schedule while the app is open" }).check();
    await page.getByRole("button", { name: "Review scope" }).click();
    await page.getByRole("button", { name: "Save profile" }).click();
    await expect(profile.getByText("Next planned")).toBeVisible();
    await expect(page.getByText("Monitoring while open")).toBeVisible();
    if (process.env.STACKRINSE_AUTOMATION_CAPTURE) {
      const root = process.env.STACKRINSE_AUTOMATION_CAPTURE;
      mkdirSync(root, { recursive: true });
      await page.screenshot({ path: join(root, "browser-dark-automation.png"), animations: "disabled" });
      await page.getByRole("button", { name: "Settings" }).click();
      await page.getByRole("button", { name: "light" }).click();
      await page.getByRole("button", { name: "Automation", exact: true }).click();
      await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
      await page.screenshot({ path: join(root, "browser-light-automation.png"), animations: "disabled" });
    }
    await profile.getByRole("button", { name: "Duplicate" }).click();
    const copy = page.getByRole("article").filter({ has: page.getByRole("heading", { name: "Workspace review copy" }) });
    await expect(copy.getByText("On demand")).toBeVisible();
    await copy.getByRole("button", { name: "Remove…" }).click();
    await copy.getByRole("button", { name: "Remove profile", exact: true }).click();
    await expect(copy).toHaveCount(0);
    await expect(profile).toBeVisible();
    await profile.getByRole("button", { name: "Pause" }).click();
    await expect(profile.getByText("Paused")).toBeVisible();
    expect(commands.filter((command) => command === "automation_run")).toHaveLength(1);
    expect(commands).not.toContain("dry_run");
  } finally {
    fixture.dispose();
  }
});

test("the open window dispatches a due profile and acknowledges alerts", async ({ page }) => {
  const fixture = scanFixture();
  try {
    const start = Date.now();
    await page.clock.install({ time: new Date(start) });
    const commands = await connectDesktop(page, fixture, {
      automation: {
        profiles: [{
          id: 1, name: "Daily fixture", scope: { kind: "folders", roots: [fixture.root] },
          bindings: [{ path: fixture.root, identity: "playwright-fixture" }], remember: false,
          schedule: { cadence: "daily", enabled: true, allowDriveSchedule: false, nextAtMs: start + 45_000 }, lastSuccessAtMs: null,
        }],
        events: [], running: null, nextCheckAtMs: 0, monitorNotice: null,
        alerts: [{ id: 1, kind: "failure", subject: "profile:1", atMs: start, active: true, dismissed: false, value: null, detail: "Fixture condition", historyId: null }],
        alertPrefs: { freeSpace: null, projectGrowth: null, storageGrowth: null, failures: true, recovery: false, cooldown: "half_hour" },
      },
    });
    await page.goto("/");
    await page.getByRole("button", { name: "Automation", exact: true }).click();
    await expect(page.getByText("Scheduled scan needs attention")).toBeVisible();
    await page.getByRole("button", { name: "Dismiss", exact: true }).click();
    await expect(page.getByText("No active alerts to review.")).toBeVisible();
    await page.getByText("Alert preferences", { exact: true }).click();
    const cooldown = page.getByRole("combobox", { name: "Minimum time before a resolved alert can recur" });
    await expect(cooldown).toHaveValue("half_hour");
    await cooldown.selectOption("two_hours");
    await page.getByRole("button", { name: "Save alert preferences" }).click();
    await expect(cooldown).not.toBeVisible();
    await page.getByText("Alert preferences", { exact: true }).click();
    await expect(cooldown).toHaveValue("two_hours");
    expect(commands).not.toContain("automation_run");
    await page.clock.fastForward(50_000);
    await expect(page.getByRole("region", { name: "Recent profile runs" }).getByText("Complete")).toBeVisible();
    expect(commands.filter((command) => command === "automation_run")).toHaveLength(1);
    await page.getByRole("button", { name: "Pause", exact: true }).click();
    await page.clock.fastForward(48 * 3_600_000);
    expect(commands.filter((command) => command === "automation_run")).toHaveLength(1);
  } finally {
    fixture.dispose();
  }
});
