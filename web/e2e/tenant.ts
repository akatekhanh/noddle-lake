import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import type { Page } from "@playwright/test";
import { followConsoleHost, onConsolePage } from "./console-hosts";

// The QA tenant: every fixture the browser specs create (workspaces,
// catalogs, computes, users, ...) lives in its own account, never in the
// dev account the console is browsed with. global-setup.ts provisions it
// idempotently through the platform API; its first admin signs in with the
// ordinary dev sign-in, naming the account. Tokens use the phase-5 shape
// `dev:<name>@<account>/<workspace>` (`@<account>/`: its default workspace).

function dotenv(key: string): string | undefined {
  try {
    const env = readFileSync(resolve(process.cwd(), "../.env"), "utf8");
    return new RegExp(`^${key}=(.*)$`, "m").exec(env)?.[1]?.trim() || undefined;
  } catch {
    return undefined;
  }
}

/** The dev stack's bootstrap account (LAKE_ACCOUNT_NAME, default dev): never a fixture account. */
export function bootstrapAccount(): string {
  return process.env.LAKE_ACCOUNT_NAME || dotenv("LAKE_ACCOUNT_NAME") || "dev";
}

/** The QA tenant's name: E2E_ACCOUNT, default qa-tenant. Refuses the dev account (guard). */
function qaAccount(): string {
  const name = process.env.E2E_ACCOUNT || "qa-tenant";
  if (name === "dev" || name === bootstrapAccount()) {
    throw new Error(`E2E_ACCOUNT=${name} is the dev account; browser specs never create fixtures there`);
  }
  return name;
}

export const QA_ACCOUNT = qaAccount();

/** The QA tenant's first account admin (and metastore admin): E2E_QA_ADMIN, default qa-admin. */
export function qaAdmin(): string {
  return process.env.E2E_QA_ADMIN || "qa-admin";
}

/** Bearer value for `principal` in the QA tenant; `workspace` null is its default workspace. */
export function qaToken(principal: string, workspace: string | null, kind: "dev" | "devjob" = "dev"): string {
  return `${kind}:${principal}@${QA_ACCOUNT}/${workspace ?? ""}`;
}

/** The dev sign-in as `principal` of the QA tenant; lands in its account console (on its own host, if any). */
export async function signInQa(page: Page, principal: string) {
  await page.goto(`${new URL(process.env.E2E_BASE_URL ?? "http://localhost:3470").origin}/sign-in`);
  await page.getByLabel("Account", { exact: true }).fill(QA_ACCOUNT);
  await page.getByLabel("Principal name").fill(principal);
  await page.getByRole("button", { name: "Sign in" }).click();
  await page.waitForURL(onConsolePage);
  followConsoleHost(page);
}
