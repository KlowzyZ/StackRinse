import { expect, test } from "@playwright/test";
import { writeFileSync } from "node:fs";
import { connectDesktop } from "./desktop-bridge";
import { scanFixture } from "./workspace";

test("measure the disabled workbench renderer at idle", async ({ page }) => {
  const output = process.env.STACKRINSE_IDLE_PERF;
  test.skip(!output, "Optional Chromium resource timing");
  const fixture = scanFixture();
  try {
    const commands = await connectDesktop(page, fixture);
    await page.goto("/");
    await expect(page.getByText("Awaiting first scan")).toBeVisible();
    const performance = await page.context().newCDPSession(page);
    await performance.send("Performance.enable");
    async function readings() {
      const { metrics } = await performance.send("Performance.getMetrics");
      return Object.fromEntries(metrics.map(({ name, value }) => [name, value]));
    }
    const start = await readings();
    await page.waitForTimeout(5000);
    const end = await readings();
    const dueCalls = commands.filter((command) => command === "automation_run").length;
    expect(dueCalls).toBe(0);
    writeFileSync(output!, JSON.stringify({
      elapsed_s: end.Timestamp! - start.Timestamp!,
      renderer_task_ms: 1000 * (end.TaskDuration! - start.TaskDuration!),
      js_heap_kib: end.JSHeapUsedSize! / 1024,
      automation_run_calls: dueCalls,
    }, null, 2));
  } finally {
    fixture.dispose();
  }
});
