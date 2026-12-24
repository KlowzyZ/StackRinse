import { expect, test } from "@playwright/test";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { scanFixture } from "./workspace";
import { connectDesktop, startFolderScan } from "./desktop-bridge";

let fixture: ReturnType<typeof scanFixture>;
test.beforeAll(() => {
  test.setTimeout(240_000);
  fixture = scanFixture();
  expect(fixture.report.projects).toHaveLength(4);
});
test.afterAll(() => fixture?.dispose());

test("scan results resize without horizontal overflow", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (message) => {
    if (message.type() === "error") errors.push(message.text());
  });
  const calls = await connectDesktop(page, fixture);
  await page.goto("/");
  await expect(page).toHaveTitle(/StackRinse/);
  await expect(
    page.getByRole("heading", { name: /Storage overview/i }),
  ).toBeVisible();
  await startFolderScan(page);
  await expect(
    page.getByText("atlas-console", { exact: true }).first(),
  ).toBeVisible();
  expect(calls).toContain("scan");
  await page.evaluate(() => document.fonts.ready);

  for (const [width, height] of [
    [1280, 720],
    [1440, 900],
    [1920, 1080],
    [800, 640],
  ]) {
    await page.setViewportSize({ width, height });
    expect(
      await page.evaluate(() => document.documentElement.scrollWidth),
    ).toBeLessThanOrEqual(width);
    await expect(
      page.getByRole("heading", { name: /Storage overview/i }),
    ).toBeVisible();
    if (process.env.STACKRINSE_SCREENSHOTS && [1440, 800].includes(width)) {
      mkdirSync(process.env.STACKRINSE_SCREENSHOTS, { recursive: true });
      await page.screenshot({
        path: join(
          process.env.STACKRINSE_SCREENSHOTS,
          "overview-" + width + ".png",
        ),
      });
    }
  }
  expect(errors).toEqual([]);
});

test("category proportions respond to keyboard selection", async ({ page }) => {
  await connectDesktop(page, fixture);
  await page.goto("/");
  await startFolderScan(page);
  const legendItem = page.getByRole("button", { name: /^Dependencies /i });
  await legendItem.focus();
  expect(
    await page.evaluate(
      () => matchMedia("(prefers-reduced-motion: reduce)").matches,
    ),
  ).toBe(true);
  const timings = await legendItem.evaluate((el) =>
    [
      getComputedStyle(el).animationDuration,
      getComputedStyle(el).transitionDuration,
    ]
      .flatMap((list) => list.split(","))
      .map((duration) => {
        const ms = duration.trim().endsWith("ms");
        return parseFloat(duration) * (ms ? 1 : 1000);
      }),
  );
  expect(Math.max(...timings)).toBeLessThanOrEqual(1);
  await page.keyboard.press("Enter");
  await expect(legendItem).toHaveAttribute("aria-pressed", "true");
  const candidates = fixture.report.projects.flatMap(
    (project) => project.candidates,
  );
  const bytes = (category?: string) =>
    candidates
      .filter((c) => !category || c.category === category)
      .reduce((total, candidate) => total + candidate.logical_bytes, 0);
  await expect(
    page.getByText(Math.round((bytes("Dependencies") / bytes()) * 100) + "%", {
      exact: true,
    }),
  ).toBeVisible();
  await page.keyboard.press("Space");
  await expect(legendItem).toHaveAttribute("aria-pressed", "false");
});

test("filter projects, inspect evidence and review an explicit selection", async ({
  page,
}) => {
  const calls = await connectDesktop(page, fixture);
  await page.goto("/");
  await startFolderScan(page);
  await page.getByRole("button", { name: "Explore", exact: true }).click();
  const search = page.getByRole("textbox", { name: "Search projects" });
  await search.fill("relay");
  await expect(page.getByText("relay-engine", { exact: true })).toBeVisible();
  await expect(page.getByText("atlas-console", { exact: true })).toHaveCount(0);
  await page.getByLabel("Technology filter").selectOption("Python");
  await expect(page.getByText("No matching projects")).toBeVisible();
  await search.fill("");
  await page.getByLabel("Safety filter").selectOption("rebuildable");
  await page.getByRole("button", { name: /signal-notebook/ }).click();
  await expect(page.getByText("__pycache__", { exact: true })).toBeVisible();
  const candidate = page
    .locator(".candidate")
    .filter({ hasText: "__pycache__" });
  await candidate.getByRole("button", { name: "Select for review" }).click();
  await expect(
    candidate.getByRole("button", { name: "Selected" }),
  ).toHaveAttribute("aria-pressed", "true");
  await page.getByRole("button", { name: "Review selection" }).click();
  await expect.poll(() => calls.includes("dry_run")).toBe(true);
  await expect(
    page.getByRole("button", { name: "Clean selected" }),
  ).toHaveCount(0);
  await expect(page.getByRole("button", { name: /^Move to (Trash|Recycle Bin)$/ })).toBeEnabled();
  await expect(page.getByText("__pycache__", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: /^Move to (Trash|Recycle Bin)$/ }).click();
  const confirmation = page.getByRole("dialog", { name: /^Move this item to the (Trash|Recycle Bin)\?$/ });
  await expect(confirmation).toBeVisible();
  await confirmation.getByRole("button", { name: "Cancel" }).click();
  await expect(confirmation).toHaveCount(0);
  expect(calls).not.toContain("clean");
  if (process.env.STACKRINSE_SCREENSHOTS) {
    mkdirSync(process.env.STACKRINSE_SCREENSHOTS, { recursive: true });
    await page.screenshot({
      path: join(process.env.STACKRINSE_SCREENSHOTS, "dry-run-review.png"),
    });
  }
  await page.getByRole("button", { name: /^Move to (Trash|Recycle Bin)$/ }).click();
  await page.getByRole("dialog").getByRole("button", { name: /^Move to (Trash|Recycle Bin)$/ }).click();
  await expect.poll(() => calls.includes("clean")).toBe(true);
  await expect(page.getByText(/^Moved 1 item \(.+\) to the (Trash|Recycle Bin)\.$/)).toBeVisible();
  await expect(page.getByText("Your review is empty")).toBeVisible();
});

test("appearance is restored and exclusions invalidate inventory", async ({
  page,
}) => {
  await connectDesktop(page, fixture);
  await page.goto("/");
  await startFolderScan(page);
  await expect(page.getByText("Inventory measured")).toBeVisible();
  const settings = page.getByRole("button", { name: "Settings", exact: true });
  await settings.click();
  await page.getByRole("button", { name: "light", exact: true }).click();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
  await page.getByRole("button", { name: "Overview", exact: true }).click();
  await expect(page.getByText("Inventory measured")).toBeVisible();
  if (process.env.STACKRINSE_SCREENSHOTS) {
    mkdirSync(process.env.STACKRINSE_SCREENSHOTS, { recursive: true });
    await page.screenshot({
      path: join(process.env.STACKRINSE_SCREENSHOTS, "overview-light.png"),
    });
  }
  await settings.click();
  await page
    .getByRole("textbox", { name: "Directory name to exclude" })
    .fill("sandbox");
  await page.getByRole("button", { name: "Add exclusion" }).click();
  await expect(page.getByText("sandbox", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Overview", exact: true }).click();
  await expect(page.getByText("Awaiting first scan")).toBeVisible();
  await page.reload();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
});

test("cancelling a scan makes the partial result read-only", async ({
  page,
}) => {
  let ready = false;
  await connectDesktop(page, fixture, {
    waitForCancel: true,
    cancelReady: () => ready,
  });
  await page.goto("/");
  await startFolderScan(page);
  await page.getByRole("button", { name: "History", exact: true }).click();
  const cancel = page.getByRole("button", { name: "Cancel scan" });
  await cancel.click();
  await expect(cancel).toBeEnabled();
  ready = true;
  await cancel.click();
  await expect(page.getByText(/Scan cancelled\./)).toBeVisible();
  await page
    .getByRole("button", { name: /^atlas-console/ })
    .first()
    .click();
  await expect(
    page.getByRole("button", { name: "Select for review" }),
  ).toBeDisabled();
});

test("web preview explains local access and can dismiss the error", async ({
  page,
}) => {
  await page.goto("/");
  await page.getByRole("button", { name: "New scan", exact: true }).click();
  await expect(page.getByRole("alert")).toContainText(
    "Open StackRinse in the desktop app",
  );
  await page.getByRole("button", { name: "Dismiss error" }).click();
  await expect(page.getByRole("alert")).toHaveCount(0);
});

test("dismissing the folder picker leaves discovery idle and preserves an existing scan", async ({
  page,
}) => {
  let finishPicker!: (picked: boolean) => void;
  const calls = await connectDesktop(page, fixture, {
    pickFolder: () =>
      new Promise((resolve) => {
        finishPicker = resolve;
      }),
  });
  await page.goto("/");
  await page.getByRole("button", { name: "New scan", exact: true }).click();
  const add = page.getByRole("button", { name: "Add folders", exact: true });
  await add.click();
  await expect.poll(() => calls.includes("pick_folders")).toBe(true);
  await expect(page.getByRole("button", { name: "Choosing folders…" })).toBeDisabled();
  await expect(page.getByRole("button", { name: "Cancel scan" })).toHaveCount(0);
  finishPicker(false);
  await expect(add).toBeEnabled();
  expect(calls).not.toContain("scan");

  await add.click();
  await expect.poll(() => calls.filter((c) => c === "pick_folders").length).toBe(2);
  finishPicker(true);
  await page.getByRole("button", { name: "Start scan", exact: true }).click();
  await expect(page.getByText("Inventory measured")).toBeVisible();
  await page.getByRole("button", { name: "New scan", exact: true }).click();
  await add.click();
  await expect.poll(() => calls.filter((c) => c === "pick_folders").length).toBe(3);
  finishPicker(false);
  await expect(add).toBeEnabled();
  await page.getByRole("button", { name: "Overview", exact: true }).click();
  await expect(page.getByText("Inventory measured")).toBeVisible();
});

test("repository protection and partial sizes stay visible while inspecting a filtered list", async ({
  page,
}) => {
  const guarded = scanFixture((root) => {
    writeFileSync(join(root, "relay-engine", ".git"), "gitdir: ../unavailable");
    mkdirSync(join(root, "relay-engine", "target", ".git"));
  });
  try {
    await connectDesktop(page, guarded);
    await page.goto("/");
    await startFolderScan(page);
    await expect(page.locator(".instrumentFoot")).toContainText(
      "Partial inventory",
    );
    await page.getByRole("button", { name: "Explore", exact: true }).click();
    const search = page.getByRole("textbox", { name: "Search projects" });
    await search.fill("relay");
    await page.getByRole("button", { name: /relay-engine/ }).click();
    await expect(
      page.getByText("Repository protection", { exact: true }),
    ).toBeVisible();
    await expect(
      page.getByRole("button", {
        name: /protect project|remove protection preference/i,
      }),
    ).toHaveCount(0);
    await expect(
      page.getByRole("button", { name: "Select for review" }),
    ).toBeDisabled();
    if (process.env.STACKRINSE_SCREENSHOTS) {
      mkdirSync(process.env.STACKRINSE_SCREENSHOTS, { recursive: true });
      await page.screenshot({
        path: join(
          process.env.STACKRINSE_SCREENSHOTS,
          "repository-protection.png",
        ),
      });
    }
    await expect(page.locator(".candidateTitle .number")).toContainText(
      "observed",
    );
    await page
      .locator("main")
      .getByRole("button", { name: "Back to Projects", exact: true })
      .click();
    await expect(search).toHaveValue("relay");
    await expect(page.locator(".projectRow")).toHaveCount(1);
  } finally {
    guarded.dispose();
  }
});

test("zero-byte categories and epoch manifest dates have explicit values", async ({
  page,
}) => {
  const project = fixture.report.projects.find(
    (p) => p.name === "relay-engine",
  )!;
  const report = {
    ...fixture.report,
    totals: { logical_bytes: 0, reviewable_bytes: 0, protected_bytes: 0 },
    projects: [
      {
        ...project,
        logical_bytes: 0,
        last_activity: 0,
        candidates: project.candidates.map((c) => ({ ...c, logical_bytes: 0 })),
      },
    ],
  };
  await connectDesktop(page, { ...fixture, report });
  await page.goto("/");
  await startFolderScan(page);
  await expect(page.locator(".dialCenter span")).toHaveText("category");
  await page.getByRole("button", { name: /^Build outputs/ }).click();
  await expect(page.locator(".dialCenter strong")).toHaveText("0 B");
  await expect(page.locator(".dialCenter span")).toHaveText("observed");
  await expect(page.locator(".activityRow")).toContainText(/1969|1970/);
});

test("page and filter artifact paths, then revise the dry-run selection", async ({
  page,
}) => {
  const several = scanFixture((root) => {
    for (let i = 0; i < 42; i++) {
      const pkg = join(
        root,
        "signal-notebook",
        "package-" + String(i).padStart(2, "0"),
      );
      mkdirSync(join(pkg, "__pycache__"), { recursive: true });
      writeFileSync(join(pkg, "unit.py"), "pass");
      writeFileSync(join(pkg, "__pycache__", "unit.cpython-312.pyc"), "123");
    }
  });
  try {
    const calls = await connectDesktop(page, several);
    await page.setViewportSize({ width: 640, height: 600 });
    await page.goto("/");
    await startFolderScan(page);
    await page
      .getByRole("button", { name: /^signal-notebook/ })
      .first()
      .click();
    await expect(page.locator(".candidate")).toHaveCount(20);
    await page.getByRole("button", { name: "Next candidates" }).focus();
    await page.keyboard.press("Enter");
    await expect(page.getByRole("status")).toContainText("21–40 of 44");
    const filter = page.getByRole("textbox", {
      name: "Filter candidate paths",
    });
    await filter.fill("package-4");
    await expect(page.locator(".candidate")).toHaveCount(2);
    await page
      .getByRole("button", { name: "Select for review" })
      .first()
      .click();
    await page.getByRole("button", { name: "Select for review" }).click();
    await page.getByRole("button", { name: "Review selection" }).click();
    await expect(page.locator(".planTotal strong")).toHaveText("6 B");
    await page
      .getByRole("button", { name: /Remove from review: .*package-40/ })
      .click();
    await expect(page.locator(".planTotal strong")).toHaveText("3 B");
    expect(calls.filter((c) => c === "dry_run")).toHaveLength(2);
    await expect(
      page.getByRole("button", { name: "Clean selected" }),
    ).toHaveCount(0);
    await expect(page.getByRole("button", { name: /^Move to (Trash|Recycle Bin)$/ })).toBeEnabled();
    await page
      .getByRole("button", { name: /Remove from review: .*package-41/ })
      .click();
    await expect(page.getByText("Your review is empty")).toBeVisible();
    await expect(
      page.getByRole("button", { name: "Browse projects" }),
    ).toBeFocused();
  } finally {
    several.dispose();
  }
});

test("clear a multi-item cleanup review without another backend plan", async ({ page }) => {
  const calls = await connectDesktop(page, fixture);
  await page.goto("/");
  await startFolderScan(page);
  await page.getByRole("button", { name: /^signal-notebook/ }).first().click();
  const candidates = page.getByRole("button", { name: "Select for review" });
  await candidates.first().click();
  await candidates.first().click();
  await page.getByRole("button", { name: "Review selection" }).click();
  await expect(page.locator(".planTotal")).toContainText("2 candidates");
  const clear = page.getByRole("button", { name: "Clear review selection" });
  await clear.focus();
  await page.keyboard.press("Enter");
  await expect(page.getByText("Your review is empty")).toBeVisible();
  await expect(page.getByRole("button", { name: "Browse projects" })).toBeFocused();
  expect(calls.filter(command => command === "dry_run")).toHaveLength(1);
});

test("a failed exclusion save preserves the draft for retry", async ({ page }) => {
  await connectDesktop(page, fixture, { rejectPreferences: true });
  await page.goto("/");
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  const draft = page.getByRole("textbox", { name: "Directory name to exclude" });
  await draft.fill("generated");
  await page.getByRole("button", { name: "Add exclusion" }).click();
  await expect(page.getByRole("alert")).toContainText("Settings are busy");
  await expect(draft).toHaveValue("generated");
});

test("first launch has one scan action and keyboard detail return restores project context", async ({
  page,
}) => {
  await connectDesktop(page, fixture);
  await page.setViewportSize({ width: 640, height: 480 });
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "Storage overview" })).toBeVisible();
  await page.keyboard.press("Tab");
  await expect(page.getByRole("link", { name: "Skip to content" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "Storage overview" })).toBeFocused();
  const scan = page.getByRole("button", { name: "New scan", exact: true });
  await expect(scan).toHaveCount(1);
  await expect(page.getByText("Scans run locally", { exact: false })).toBeVisible();
  await expect(page.getByRole("img", { name: "Storage map awaiting scan" })).toHaveCount(0);
  await startFolderScan(page);
  await expect(page.getByText("Inventory measured")).toBeVisible();
  await page.getByRole("navigation", { name: "Workspace" })
    .getByRole("button", { name: "Projects", exact: true }).click();
  await page.getByRole("textbox", { name: "Search projects" }).fill("signal");
  const project = page.getByRole("button", { name: /^signal-notebook/ });
  await expect(page.locator(".projectRow")).toHaveCount(1);
  await project.press("Enter");
  await expect(page.getByRole("heading", { name: "signal-notebook" })).toBeFocused();
  await page.locator("main").getByRole("button", { name: "Back to Projects", exact: true }).click();
  await expect(project).toBeFocused();
  await expect(page.getByRole("textbox", { name: "Search projects" })).toHaveValue("signal");
  expect(await page.locator("main").evaluate((el) => el.scrollWidth)).toBeLessThanOrEqual(
    await page.locator("main").evaluate((el) => el.clientWidth),
  );
});

test("scan setup and overview details return to their invoking controls", async ({ page }) => {
  let remember: boolean | undefined;
  await connectDesktop(page, fixture, { onScan: (request) => { remember = request.remember; } });
  await page.setViewportSize({ width: 800, height: 600 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/");
  const scan = page.getByRole("button", { name: "New scan", exact: true });
  await expect(page.getByRole("heading", { name: "Find your build artifacts" })).toBeVisible();
  await scan.focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "New scan" })).toBeFocused();
  await page.getByRole("button", { name: "Add folders" }).click();
  const keepHistory = page.getByRole("checkbox", { name: "Keep in recent locations and history" });
  await keepHistory.uncheck();
  await page.getByRole("button", { name: "Back to Overview" }).press("Enter");
  await expect(scan).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(keepHistory).not.toBeChecked();
  await page.getByRole("button", { name: "Start scan" }).click();
  await expect(page.getByText("Inventory measured")).toBeVisible();
  expect(remember).toBe(false);
  const row = page.getByRole("button", { name: /^atlas-console/ }).first();
  await row.scrollIntoViewIfNeeded();
  const top = await page.locator("main").evaluate((main) => main.scrollTop);
  await row.press("Enter");
  await expect(page.getByRole("heading", { name: "atlas-console" })).toBeFocused();
  await page.locator("main").getByRole("button", { name: "Back to Overview", exact: true }).press("Enter");
  await expect(row).toBeFocused();
  await expect.poll(() => page.locator("main").evaluate((main) => main.scrollTop)).toBe(top);
});

test("startup waits for settings and retries without exposing an internal path", async ({ page }) => {
  let failed = true;
  const commands = await connectDesktop(page, fixture, { settingsError: () => failed });
  await page.goto("/");
  const scan = page.getByRole("button", { name: "New scan", exact: true });
  await expect(scan).toBeDisabled();
  const notice = page.getByRole("alert");
  await expect(notice).toContainText("couldn’t load local settings");
  await expect(notice).not.toContainText("Fixture settings");
  expect(commands.filter((command) => command === "get_settings")).toHaveLength(1);
  expect(commands).not.toContain("automation_state");
  failed = false;
  await page.getByRole("button", { name: "Retry settings" }).click();
  await expect(scan).toBeEnabled();
  await expect(notice).toHaveCount(0);
  expect(commands.filter((command) => command === "get_settings")).toHaveLength(2);
});

test("both themes keep readable controls at the minimum window size", async ({ page }) => {
  await connectDesktop(page, fixture);
  await page.setViewportSize({ width: 640, height: 480 });
  await page.goto("/");
  const navigation = page.getByRole("navigation", { name: "Workspace" });
  const settings = page.getByRole("button", { name: "Settings", exact: true });
  for (const theme of ["dark", "light"]) {
    await settings.click();
    await page.getByRole("button", { name: theme, exact: true }).click();
    await expect(page.locator("html")).toHaveAttribute("data-theme", theme);
    await navigation.getByRole("button", { name: "Overview", exact: true }).click();
    const scan = page.getByRole("button", { name: "New scan", exact: true });
    await expect(page.getByRole("heading", { name: "Storage overview" })).toBeFocused();
    await page.keyboard.press("Tab");
    await expect(scan).toBeFocused();
    const colors = await scan.evaluate((element) => {
      const style = getComputedStyle(element);
      return [style.color, style.backgroundColor, style.outlineWidth];
    });
    const luminance = (color: string) => {
      const channels = color.match(/\d+/g)!.slice(0, 3).map((channel) => Number(channel) / 255);
      return channels.map((n) => n <= 0.04045 ? n / 12.92 : ((n + 0.055) / 1.055) ** 2.4)
        .reduce((value, n, index) => value + n * [0.2126, 0.7152, 0.0722][index]!, 0);
    };
    const lumas = colors.slice(0, 2).map(luminance).sort((a, b) => b - a);
    expect((lumas[0]! + 0.05) / (lumas[1]! + 0.05)).toBeGreaterThanOrEqual(4.5);
    expect(parseFloat(colors[2]!)).toBeGreaterThanOrEqual(2);
    await expect(page.getByRole("heading", { name: "Find your build artifacts" })).toBeVisible();
    expect(await page.locator("main").evaluate((node) => node.scrollWidth <= node.clientWidth)).toBe(true);
  }
});

test("overview keeps its chart grouping across route changes", async ({ page }) => {
  await connectDesktop(page, fixture);
  await page.goto("/");
  await startFolderScan(page);
  const group = page.getByRole("combobox", { name: "Group storage map" });
  await group.selectOption("ecosystem");
  const workspace = page.getByRole("navigation", { name: "Workspace" });
  await workspace.getByRole("button", { name: "Projects", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Project explorer" })).toBeVisible();
  await workspace.getByRole("button", { name: "Overview", exact: true }).click();
  await expect(group).toHaveValue("ecosystem");
});

test("medium-width navigation fits its longest labels on one line", async ({ page }) => {
  await connectDesktop(page, fixture);
  await page.setViewportSize({ width: 1024, height: 706 });
  await page.goto("/");
  await page.evaluate(() => document.fonts.ready);
  for (const name of ["Developer Storage", "Storage Insights"]) {
    const text = page.getByRole("navigation", { name: "Workspace" }).getByRole("button", { name, exact: true }).locator("span").first();
    const lines = await text.evaluate((node) => node.getBoundingClientRect().height / parseFloat(getComputedStyle(node).lineHeight));
    expect(lines).toBeLessThan(1.15);
  }
});

test("filtered bulk review and explicit permanent confirmation refresh the scan", async ({page}) => {
  const calls = await connectDesktop(page,fixture);
  await page.goto("/");
  await startFolderScan(page);
  await page.getByRole("button", {name:"Projects",exact:true}).click();
  await page.getByLabel("Minimum artifact size").selectOption("1048576");
  await page.getByRole("button", {name:"Review all Safe (2)"}).click();
  await page.getByRole("button", {name:"Delete permanently"}).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("cannot be restored");
  expect(calls).not.toContain("clean");
  await dialog.getByRole("button", {name:"Delete permanently"}).click();
  await expect(page.getByText(/Permanently deleted 2 items/)).toBeVisible();
  await expect(page.locator(".cleanupLog li")).toHaveCount(2);
  expect(calls.filter(c => c === "scan")).toHaveLength(2);
});
