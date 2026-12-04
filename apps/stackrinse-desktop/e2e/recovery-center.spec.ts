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
