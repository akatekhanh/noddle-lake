import { defineConfig, devices } from "@playwright/test";

// Smoke tests against the real dev stack: the metastore must listen on
// LAKE_METASTORE_URL (default http://127.0.0.1:8480) with LAKE_DEV_AUTH=1.
// Only chromium is installed; the mobile project emulates a phone in it.
// E2E_BASE_URL points the run at an already running console (e.g. a second
// `next start` on another port against another metastore); no web server is
// started then.
const BASE_URL = process.env.E2E_BASE_URL ?? "http://localhost:3470";
export default defineConfig({
  testDir: "./e2e",
  outputDir: "./test-results/artifacts",
  fullyParallel: false,
  workers: 1,
  retries: 0,
  reporter: [["list"]],
  timeout: 60_000,
  use: {
    baseURL: BASE_URL,
    trace: "retain-on-failure",
  },
  projects: [
    { name: "desktop", use: { ...devices["Desktop Chrome"], viewport: { width: 1440, height: 900 } } },
    { name: "mobile", use: { ...devices["Pixel 7"] } },
  ],
  webServer: process.env.E2E_BASE_URL
    ? undefined
    : {
        command: "npm run dev",
        url: "http://localhost:3470/sign-in",
        reuseExistingServer: true,
        timeout: 180_000,
      },
});
