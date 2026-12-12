import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import type { APIRequestContext, Page, TestInfo } from "@playwright/test";
import { qaToken } from "./tenant";

export { QA_ACCOUNT, qaAdmin } from "./tenant";

export const METASTORE = process.env.LAKE_METASTORE_URL ?? "http://127.0.0.1:8480";

/**
 * First account admin of the dev account: E2E_ADMIN, else LAKE_ACCOUNT_ADMINS / LAKE_METASTORE_ADMINS
 * from ../.env. Only for specs that read the dev account (hosts); fixtures go to the QA tenant (qaAdmin).
 */
export function adminPrincipal(): string {
  if (process.env.E2E_ADMIN) return process.env.E2E_ADMIN;
  try {
    const env = readFileSync(resolve(process.cwd(), "../.env"), "utf8");
    for (const key of ["LAKE_ACCOUNT_ADMINS", "LAKE_METASTORE_ADMINS"]) {
      const value = new RegExp(`^${key}=(.*)$`, "m").exec(env)?.[1]?.split(",")[0]?.trim();
      if (value) return value;
    }
  } catch {
    // No .env: fall through to the dev default.
  }
  return "admin";
}

/** A platform admin of the dev stack: E2E_PLATFORM_ADMIN, else the first of LAKE_PLATFORM_ADMINS in ../.env. */
export function platformAdminPrincipal(): string {
  if (process.env.E2E_PLATFORM_ADMIN) return process.env.E2E_PLATFORM_ADMIN;
  try {
    const env = readFileSync(resolve(process.cwd(), "../.env"), "utf8");
    const value = /^LAKE_PLATFORM_ADMINS=(.*)$/m.exec(env)?.[1]?.split(",")[0]?.trim();
    if (value) return value;
  } catch {
    // No .env: fall through to the dev default.
  }
  return "platform";
}

export function isMobile(testInfo: TestInfo): boolean {
  return testInfo.project.name === "mobile";
}

export async function shot(page: Page, testInfo: TestInfo, name: string) {
  await page.screenshot({ path: `test-results/screenshots/${testInfo.project.name}-${name}.png`, fullPage: false });
}

/** Opens the sidebar drawer on phones; a no-op on desktop. */
export async function openNav(page: Page, testInfo: TestInfo) {
  if (isMobile(testInfo)) await page.getByRole("button", { name: "Open navigation" }).click();
}

/** Creates an Iceberg table in the QA tenant straight through the catalog API, as a platform job worker would. */
export async function createTable(request: APIRequestContext, principal: string, catalog: string, schema: string, table: string) {
  const response = await request.post(`${METASTORE}/api/2.1/unity-catalog/iceberg/v1/catalogs/${catalog}/namespaces/${schema}/tables`, {
    headers: { authorization: `Bearer ${qaToken(principal, null, "devjob")}` },
    data: {
      name: table,
      schema: {
        type: "struct",
        "schema-id": 0,
        fields: [
          { id: 1, name: "id", required: true, type: "long" },
          { id: 2, name: "region", required: false, type: "string" },
        ],
      },
    },
  });
  if (!response.ok()) throw new Error(`create table failed: ${response.status()} ${await response.text()}`);
}
