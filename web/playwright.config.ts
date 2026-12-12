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
  // Provisions the QA tenant every spec creates its fixtures in (e2e/tenant.ts), never the dev account.
  globalSetup: "./e2e/global-setup.ts",
  // E2E_OUTPUT_DIR keeps concurrent runs from wiping each other's artifacts.
  outputDir: process.env.E2E_OUTPUT_DIR ?? "./test-results/artifacts",
  fullyParallel: false,
  workers: 1,
  retries: 0,
  reporter: [["list"]],
  timeout: 60_000,
  // next dev compiles routes on first hit; under a shared, loaded dev stack 5 s is too tight.
  expect: { timeout: 15_000 },
  use: {
    baseURL: BASE_URL,
    trace: "retain-on-failure",
    screenshot: "only-on-failure",
  },
  projects: [
    { name: "desktop", use: { ...devices["Desktop Chrome"], viewport: { width: 1440, height: 900 } } },
    // iPhone 13 viewport (390x844) emulated in chromium.
    { name: "mobile", use: { ...devices["iPhone 13"], defaultBrowserType: "chromium" } },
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
