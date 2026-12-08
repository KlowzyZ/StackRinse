import { defineConfig } from "@playwright/test";
import { fileURLToPath } from "node:url";

export default defineConfig({
  testDir: ".",
  testMatch: "*.spec.ts",
  fullyParallel: false,
  workers: 1,
  use: {
    baseURL: "http://127.0.0.1:1420",
    viewport: { width: 1440, height: 900 },
    reducedMotion: "reduce",
    launchOptions: { executablePath: process.env.CHROMIUM_PATH || undefined },
  },
  webServer: {
    cwd: fileURLToPath(new URL("..", import.meta.url)),
    command: process.env.STACKRINSE_PROD_BROWSER === "1"
      ? "npx vite preview --host 127.0.0.1 --port 1420 --strictPort"
      : "npm run dev -- --host 127.0.0.1 --port 1420 --strictPort",
    url: "http://127.0.0.1:1420",
    reuseExistingServer: !process.env.CI,
  },
});
