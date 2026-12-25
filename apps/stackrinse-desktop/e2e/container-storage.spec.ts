import { expect, test } from "@playwright/test";
import { mkdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import type { ContainerReport } from "../src/container-storage";
import { connectDesktop } from "./desktop-bridge";
import { scanFixture } from "./workspace";

// The native container view is Linux-only, including when the test host is Windows.
test.use({ userAgent: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/134.0.0.0 Safari/537.36" });

const fixtureOutput = process.env.STACKRINSE_CONTAINER_REPORT;

test("Docker inventory is explicit, separate and read-only", async ({ page }) => {
  const project = scanFixture();
  const report: ContainerReport = fixtureOutput
    ? JSON.parse(readFileSync(fixtureOutput, "utf8"))
    : {
      endpoint: "unix:///var/run/docker.sock", image_layers_bytes: 4743, image_count: 2,
      running_count: 1, stopped_count: 1, other_count: 0, volume_count: 1, build_cache_count: 1,
      images: [{ label: "synthetic-engine:a", logical_bytes: 3245, shared_bytes: 1024 }],
      containers: [{ label: "synthetic-stopped", state: "created", writable_bytes: null }],
      volumes: [{ label: "synthetic-volume", driver: "local", anonymous_marker: false, reported_bytes: 0 }],
      build_cache: [{ kind: "regular", reported_bytes: 2048, shared: true, in_use: false }],
    };
  try {
    const commands = await connectDesktop(page, project, { containerReport: () => report });
    await page.setViewportSize({ width: 1240, height: 860 });
    await page.goto("/");
    await page.getByRole("button", { name: "Developer Storage", exact: true }).click();
    expect(commands).not.toContain("measure_containers");
    await page.getByRole("button", { name: "Measure local Docker" }).click();
    const container = page.getByRole("region", { name: "Container storage" });
    await expect(container.getByText("Daemon-reported unique image layers")).toBeVisible();
    await expect(container.getByText("Shared layers", { exact: false }).first()).toBeVisible();
    await container.getByText("Persistent volumes", { exact: false }).last().click();
    await expect(container.getByText("Volumes may contain application data.")).toBeVisible();
    expect(commands.filter((name) => name === "measure_containers")).toHaveLength(1);
    expect(commands).not.toContain("dry_run");

    const capture = process.env.STACKRINSE_CONTAINER_CAPTURE;
    if (capture && fixtureOutput) {
      mkdirSync(capture, { recursive: true });
      await container.scrollIntoViewIfNeeded();
      await page.screenshot({ path: join(capture, "browser-container-storage.png"), animations: "disabled" });
    }
  } finally {
    project.dispose();
  }
});
