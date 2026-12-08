import { expect, test, type Page } from "@playwright/test";
import { existsSync, mkdirSync } from "node:fs";
import { join } from "node:path";
import { connectDesktop, startFolderScan } from "./desktop-bridge";
import { scanFixture } from "./workspace";
import type { ScanRequest, Volume, VolumeInventory } from "../src/scan-model";

function volume(letter: string, label: string, kind: Volume["kind"], eligible: boolean, accessible = true): Volume {
  const root = letter + ":\\";
  const gigabyte = 1024 ** 3;
  const total = kind === "fixed" ? 953 * gigabyte : 64 * gigabyte;
  return {
    root, label, kind, aliases: [],
    selection: accessible ? { root, id: "fixture-" + letter } : null,
    autoEligible: eligible, filesystem: accessible ? "NTFS" : null,
    total: accessible ? total : null, free: accessible ? total / 3 : null,
    available: accessible ? total / 3 : null, status: accessible ? "Accessible" : "Outside drive scan scope",
  };
}

const drives: VolumeInventory = {
  supported: true,
  volumes: [
    volume("C", "Windows", "fixed", true),
    volume("D", "Development", "fixed", true),
    volume("E", "USB backup", "removable", false),
    volume("F", "Optical drive", "optical", false, false),
    volume("Z", "Mapped share", "network", false, false),
  ],
};

const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });

test("reopening scan setup releases its drag and drop listeners", async ({ page }) => {
  const fixture = scanFixture();
  const listenerCount = () => page.evaluate(() => (window as unknown as {
    stackRinseTestListenerCount: () => number;
  }).stackRinseTestListenerCount());
  try {
    await connectDesktop(page, fixture);
    await page.goto("/");
    await expect.poll(listenerCount).toBeGreaterThan(0);
    const baseline = await listenerCount();
    for (let cycle = 0; cycle < 3; cycle++) {
      await button(page, "New scan").click();
      await expect.poll(listenerCount).toBe(baseline + 4);
      await button(page, "Back to Overview").click();
      await expect.poll(listenerCount).toBe(baseline);
    }
  } finally {
    fixture.dispose();
  }
});

async function capture(page: Page, name: string) {
  const target = process.env.STACKRINSE_SCAN_CAPTURE;
  if (!target) return;
  mkdirSync(target, { recursive: true });
  await page.evaluate(() => document.fonts.ready);
  await page.screenshot({ path: join(target, name + ".png"), animations: "disabled" });
}

test("all drives previews eligible volumes, supports exclusions and waits for explicit start", async ({ page }) => {
  const fixture = scanFixture();
  try {
    const requests: ScanRequest[] = [];
    const calls = await connectDesktop(page, fixture, {
      volumes: drives, waitForCancel: true, onScan: (request) => requests.push(request),
    });
    await page.goto("/");
    await button(page, "New scan").click();
    await button(page, "Scan Drives").click();
    await expect(page.getByRole("checkbox", { name: /USB backup/ })).toBeEnabled();
    await expect(page.getByRole("checkbox", { name: /Mapped share/ })).toBeDisabled();
    await expect(button(page, "Start scan")).toBeDisabled();
    await button(page, "Scan All Drives").click();
    const system = page.getByRole("checkbox", { name: /Windows/ });
    const development = page.getByRole("checkbox", { name: /Development/ });
    await expect(system).toBeChecked();
    await expect(development).toBeChecked();
    await expect(page.getByRole("checkbox", { name: /USB backup/ })).toBeDisabled();
    await expect(page.getByRole("region", { name: "Review scan scope" })).toContainText("2 drives");
    expect(calls).not.toContain("scan");
    await capture(page, "after-all-drives-dark");
    await development.uncheck();
    await expect(page.getByRole("region", { name: "Review scan scope" })).toContainText("1 drive");
    await button(page, "Start scan").click();
    await expect.poll(() => requests.length).toBe(1);
    expect(requests[0]).toEqual({ roots: [], kind: { mode: "all_drives", volumes: [drives.volumes[0]!.selection] } });
    await page.evaluate(() => {
      const bridge = window as unknown as { emitStackRinseEvent: (event: string, payload: object) => void };
      bridge.emitStackRinseEvent("scan-progress", {
        directories: 84, projects: 2, candidates: 5, logicalBytes: 8388608, warnings: 1,
        skipped: 3, activeRoot: "C:\\", activeDirectory: "C:\\code\\atlas-console", elapsedMs: 4000,
      });
    });
    await expect(page.getByRole("region", { name: "Live scan progress" })).toContainText("8 MiB");
    await expect(page.getByRole("progressbar", { name: "Scan in progress" })).not.toHaveAttribute("value");
    await capture(page, "after-progress-dark");
    await button(page, "Cancel scan").click();
    await expect(page.getByText(/Scan cancelled\./)).toBeVisible();
    expect(calls).not.toContain("dry_run");
  } finally {
    fixture.dispose();
  }
});

test("temporary folders can be edited without changing the fixture and saved as a workspace", async ({ page }) => {
  const fixture = scanFixture();
  const child = fixture.root + "/atlas-console";
  try {
    const requests: ScanRequest[] = [];
    await connectDesktop(page, fixture, {
      folders: [fixture.root, child],
      settings: { workspaces: [{ id: 1, name: "Local tooling", folders: [child] }] },
      onScan: (request) => requests.push(request),
    });
    await page.goto("/");
    await button(page, "Settings").click();
    await button(page, "light").click();
    await button(page, "New scan").click();
    await button(page, "Add folders").click();
    await expect(page.getByText("Covered by " + fixture.root)).toBeVisible();
    await button(page, "Remove folder " + child).click();
    expect(existsSync(child)).toBe(true);
    await expect(page.getByRole("region", { name: "Review scan scope" })).toContainText("1 folder");
    await capture(page, "after-folders-light");
    await button(page, "Save selection as workspace").click();
    await page.getByRole("textbox", { name: "Workspace name" }).fill("Team projects");
    await button(page, "Save workspace").click();
    await page.getByRole("checkbox", { name: /Team projects/ }).check();
    await page.getByRole("checkbox", { name: /Local tooling/ }).check();
    await expect(page.getByText("Covered by " + fixture.root)).toBeVisible();
    await capture(page, "after-workspaces-light");
    await page.setViewportSize({ width: 640, height: 680 });
    await expect(page.getByRole("region", { name: "Review scan scope" })).toBeVisible();
    expect(await page.locator("main").evaluate((el) => el.scrollWidth)).toBeLessThanOrEqual(
      await page.locator("main").evaluate((el) => el.clientWidth),
    );
    await button(page, "Start scan").click();
    await expect(page.getByText("Inventory measured")).toBeVisible();
    expect(requests[0]).toEqual({ roots: [], kind: { mode: "workspaces", ids: [2, 1] } });
    await button(page, "New scan").click();
    await page.getByRole("button", { name: /Previous scan/ }).click();
    await expect(page.getByRole("checkbox", { name: /Team projects/ })).toBeChecked();
    await button(page, "Edit workspace Team projects").click();
    await page.getByRole("textbox", { name: "Workspace name" }).fill("Client projects");
    await button(page, "Save workspace").click();
    await expect(page.getByRole("checkbox", { name: /Client projects/ })).toBeChecked();
    expect(requests).toHaveLength(1);
  } finally {
    fixture.dispose();
  }
});

test("project-only rescan stays outside history and result exclusions lock review", async ({ page }) => {
  const fixture = scanFixture();
  const requests: ScanRequest[] = [];
  try {
    await connectDesktop(page, fixture, { onScan: (request) => requests.push(request) });
    await page.goto("/");
    await startFolderScan(page);
    await page.getByRole("button", { name: /^atlas-console/ }).first().click();
    await button(page, "Rescan project").click();
    await expect.poll(() => requests[1]?.kind.mode).toBe("project");
    await expect(page.getByRole("heading", { name: "atlas-console" })).toBeVisible();
    await page.getByLabel("More project actions").click();
    await page.getByRole("button", { name: "Exclude this folder", exact: true }).first().click();
    await expect(page.getByText(/Scan again to update/)).toBeVisible();
    await expect(button(page, "Select for review").first()).toBeDisabled();
  } finally {
    fixture.dispose();
  }
});
