import { request, type APIRequestContext } from "@playwright/test";
import { METASTORE, platformAdminPrincipal } from "./helpers";
import { bootstrapAccount, QA_ACCOUNT, qaAdmin } from "./tenant";

// Playwright global setup: provisions the QA tenant (tenant.ts) through the
// platform API, idempotently, before any spec runs. Every run reuses it:
// created when missing, else reactivated with its quotas and products reset,
// so fixtures of earlier runs never exhaust a quota. Refuses the dev account.

/** Large enough for every run's fixtures to accumulate in one tenant. */
const QUOTAS = { max_workspaces: 100_000, workspace_creations_per_day: 100_000, max_running_workers: 10_000 };

type Account = { id: string; name: string };

async function platform(api: APIRequestContext, method: "GET" | "POST" | "PATCH", path: string, data?: unknown) {
  const response = await api.fetch(`${METASTORE}/api${path}`, {
    method,
    headers: { authorization: `Bearer devplatform:${platformAdminPrincipal()}` },
    data,
  });
  return response;
}

async function findAccount(api: APIRequestContext, name: string): Promise<Account | undefined> {
  let token: string | undefined;
  do {
    const query = new URLSearchParams({ max_results: "100", ...(token ? { page_token: token } : {}) });
    const response = await platform(api, "GET", `/1.0/platform/accounts?${query}`);
    if (!response.ok()) throw new Error(`listAccounts failed: ${response.status()} ${await response.text()}`);
    const page = (await response.json()) as { accounts: Account[]; next_page_token?: string };
    const found = page.accounts.find((a) => a.name === name);
    if (found) return found;
    token = page.next_page_token || undefined;
  } while (token);
  return undefined;
}

export default async function globalSetup() {
  if (QA_ACCOUNT === bootstrapAccount()) throw new Error(`refusing to create fixtures in the dev account ${QA_ACCOUNT}`);
  const api = await request.newContext();
  try {
    const created = await platform(api, "POST", "/1.0/platform/accounts", {
      name: QA_ACCOUNT,
      display_name: "Playwright QA tenant",
      first_admin: qaAdmin(),
      quotas: QUOTAS,
      products: ["lakehouse", "ai"],
    });
    if (created.ok()) return;
    if (created.status() !== 409) throw new Error(`createAccount ${QA_ACCOUNT} failed: ${created.status()} ${await created.text()}`);
    const account = await findAccount(api, QA_ACCOUNT);
    if (!account) throw new Error(`account ${QA_ACCOUNT} exists but is not listed`);
    const updated = await platform(api, "PATCH", `/1.0/platform/accounts/${account.id}`, {
      status: "active",
      quotas: QUOTAS,
      products: ["lakehouse", "ai"],
    });
    if (!updated.ok()) throw new Error(`updateAccount ${QA_ACCOUNT} failed: ${updated.status()} ${await updated.text()}`);
  } finally {
    await api.dispose();
  }
}
