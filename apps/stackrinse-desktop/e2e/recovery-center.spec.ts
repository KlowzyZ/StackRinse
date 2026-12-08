import { expect, test } from "@playwright/test";
import { connectDesktop, startFolderScan } from "./desktop-bridge";
import { scanFixture } from "./workspace";
import type { Volume, VolumeInventory } from "../src/scan-model";

test("empty and unreadable journals never expose operations or write controls", async ({ page }) => {
  const fixture = scanFixture();
  let unavailable = true;
  try {
    const calls = await connectDesktop(page, fixture, { recoveryError: () => unavailable });
    await page.goto("/");
    await page.getByRole("button", { name: "Recovery Center", exact: true }).click();
    const journal = page.getByRole("region", { name: "Recovery journal" });
    await expect(journal.getByRole("alert")).toContainText("could not be verified");
    unavailable = false;
    await journal.getByRole("button", { name: "Retry reading" }).click();
    await expect(journal.getByText("No recovery operations", { exact: true })).toBeVisible();
    await expect(journal.getByRole("button")).toHaveCount(0);
    expect(calls.filter((command) => command === "recovery_journal")).toHaveLength(2);
    await startFolderScan(page);
    await expect(page.getByText("Inventory measured")).toBeVisible();
    await page.getByRole("button", { name: "Recovery Center", exact: true }).click();
    await expect(journal.getByText("No recovery operations", { exact: true })).toBeVisible();
  } finally {
    fixture.dispose();
  }
});

test("restore refusal shows historical locations and explains inspection", async ({ page }) => {
  const fixture = scanFixture();
  const original = fixture.root + "/project/cache";
  const destination = fixture.root + "/vault/cache";
  try {
    await connectDesktop(page, fixture, {
      recoveryJournal: {
        totalItems: 1, quarantinedBytes: 7, restoredBytes: 0, attention: 1,
        items: [{
          operation: "fixture", original, destination, logicalBytes: 7, recordedAtMs: 42,
          artifactIdentity: "fixture file ID", detectionEvidence: "Verified producer output",
          state: "restore_refused",
          events: [
            { sequence: 1, state: "authorized", detail: "Fixture authorization" },
            { sequence: 2, state: "move_intent", detail: "Fixture intent" },
            { sequence: 3, state: "quarantined", detail: "Fixture verification" },
            { sequence: 4, state: "restore_refused", detail: "Original slot is occupied" },
          ],
        }],
      },
    });
    await page.goto("/");
    await page.getByRole("button", { name: "Recovery Center", exact: true }).click();
    const journal = page.getByRole("region", { name: "Recovery journal" });
    await journal.getByText("cache · Restore refused", { exact: true }).click();
    await expect(journal.getByText("Original slot is occupied", { exact: false })).toBeVisible();
    await expect(journal.getByText("StackRinse has not inspected those locations", { exact: false })).toBeVisible();
    await expect(journal.getByText("preserve any file at the original location", { exact: false })).toBeVisible();
    await expect(journal.getByText("fixture file ID", { exact: true })).toBeVisible();
    await expect(journal.getByText("Verified producer output", { exact: true })).toBeVisible();
    await expect(journal.getByRole("list", { name: "Recorded operation steps" }).getByRole("listitem")).toHaveCount(4);
    await expect(journal.getByRole("button")).toHaveCount(0);
  } finally {
    fixture.dispose();
  }
});

test("volume free-space observations follow volume identity and stay separate from artifact sizes", async ({ page }) => {
  const fixture = scanFixture();
  let reading = 0;
  const volume = (root: string, id: string, free: number): Volume => ({
    root, label: id, aliases: [], kind: "fixed", selection: { root, id }, autoEligible: true,
    filesystem: "NTFS", total: 1024 ** 3, free, available: free, status: "Accessible",
  });
  const inventory = (): VolumeInventory => ({
    supported: true,
    volumes: reading++ === 0
      ? [volume("C:\\", "same", 0), volume("D:\\", "old", 0)]
      : [volume("C:\\", "same", 1024), volume("D:\\", "new", 10 * 1024)],
  });
  try {
    await connectDesktop(page, fixture, { volumes: inventory });
    await page.goto("/");
    await expect(page.getByText("Drive capacity", { exact: true })).toBeVisible();
    await startFolderScan(page);
    await expect(page.getByText("+1 KiB volume free space since the last reading · includes other activity")).toBeVisible();
    await expect(page.getByText(/10 KiB volume free space since the last reading/)).toHaveCount(0);
    await expect(page.locator(".instrument").getByText("Observed logical size", { exact: true })).toBeVisible();
  } finally {
    fixture.dispose();
  }
});
