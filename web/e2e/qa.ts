import { mkdirSync } from "node:fs";
import { join, resolve } from "node:path";
import type { Locator, Page, TestInfo } from "@playwright/test";

// QA evidence for browser acceptance runs. `qa()` tags a test with the area
// and the check it proves (the report reads these tags from the JSON
// reporter); `qaShot()` draws a red frame around the region that proves it and
// saves <area>-<project>.png into E2E_QA_DIR (default test-results/qa).

export const QA_DIR = resolve(process.cwd(), process.env.E2E_QA_DIR ?? "test-results/qa");

/** Tags the running test as the acceptance check for `area`. */
export function qa(testInfo: TestInfo, area: string, check: string) {
  testInfo.annotations.push({ type: "qa", description: JSON.stringify({ area, check }) });
}

type Box = { x: number; y: number; width: number; height: number };

/** The smallest box around every target that has one (null when none is rendered). */
async function unionBox(targets: Locator[]): Promise<Box | null> {
  // A target that is not rendered (e.g. a table shown as a list on a phone) is skipped, not awaited.
  const boxes = (await Promise.all(targets.map((t) => t.boundingBox({ timeout: 5_000 }).catch(() => null))))
    .filter((b): b is Box => b !== null);
  if (!boxes.length) return null;
  const left = Math.min(...boxes.map((b) => b.x));
  const top = Math.min(...boxes.map((b) => b.y));
  const right = Math.max(...boxes.map((b) => b.x + b.width));
  const bottom = Math.max(...boxes.map((b) => b.y + b.height));
  return { x: left, y: top, width: right - left, height: bottom - top };
}

/**
 * Screenshot of the viewport with a 3px red frame around `target` (or around
 * all of several targets together), named <area>-<project>.png.
 */
export async function qaShot(page: Page, testInfo: TestInfo, area: string, target: Locator | Locator[]) {
  const targets = (Array.isArray(target) ? target : [target]).map((t) => t.first());
  await targets[0].scrollIntoViewIfNeeded();
  let box = await unionBox(targets);
  const viewport = page.viewportSize();
  if (box && viewport && (box.y < 0 || box.y + box.height > viewport.height)) {
    // Several targets that do not fit together: bring the first one to the top.
    await targets[0].evaluate((el) => el.scrollIntoView({ block: "start" }));
    box = await unionBox(targets);
  }
  if (box) {
    await page.evaluate(({ x, y, width, height }) => {
      const frame = document.createElement("div");
      frame.id = "qa-frame";
      Object.assign(frame.style, {
        position: "fixed",
        left: `${Math.max(0, x - 4)}px`,
        top: `${Math.max(0, y - 4)}px`,
        width: `${width + 8}px`,
        height: `${height + 8}px`,
        border: "3px solid red",
        boxSizing: "border-box",
        pointerEvents: "none",
        zIndex: "2147483647",
      });
      document.body.appendChild(frame);
    }, box);
  }
  mkdirSync(QA_DIR, { recursive: true });
  const path = join(QA_DIR, `${area}-${testInfo.project.name}.png`);
  await page.screenshot({ path });
  await page.evaluate(() => document.getElementById("qa-frame")?.remove());
  testInfo.annotations.push({ type: "qa-shot", description: path });
}

/**
 * A toast by (the start of) its text. Toasts are echoed in an aria-live
 * "Notification ..." span, and a modal slide-over hides the toast region from
 * role queries, so match by text and drop the echo.
 */
export function toast(page: Page, text: string): Locator {
  return page.getByText(text, { exact: false }).filter({ hasNotText: /^Notification/ }).first();
}
