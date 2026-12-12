import { fetchAllPages, http, unwrap } from "../client";
import type { Account, AccountStatus, CreateAccount, CreatedAccount, UpdateAccount } from "../types";

// Platform console calls (business-spec tenancy, ADR-024): accounts as
// records only. The proxy (src/proxy.ts) sends every /api/1.0/platform/*
// request with the platform session's token and never the account
// session's, so these helpers need no workspace or account marker.

export function listAccounts(status: AccountStatus | null): Promise<Account[]> {
  return fetchAllPages(async (page_token) => {
    const query = status ? { status, page_token } : { page_token };
    const data = unwrap(await http().GET("/1.0/platform/accounts", { params: { query } }));
    return { items: data.accounts, next: data.next_page_token };
  });
}

/** Provisions a tenant; for byoc the response carries the one-time deployment_token. */
export async function createAccount(body: CreateAccount): Promise<CreatedAccount> {
  return unwrap(await http().POST("/1.0/platform/accounts", { body }));
}

export async function getAccount(id: string): Promise<Account> {
  return unwrap(await http().GET("/1.0/platform/accounts/{id}", { params: { path: { id } } }));
}

/** Suspends or reactivates an account, or changes its display name or quotas. */
export async function updateAccount(id: string, change: UpdateAccount): Promise<Account> {
  return unwrap(await http().PATCH("/1.0/platform/accounts/{id}", { params: { path: { id } }, body: change }));
}

export type PlatformPrincipal = { name: string; platform_admin: boolean; roles: string[] };

/** Who the platform token names, whether that name is a platform admin, and its staff roles (phase 11 draft). */
export async function getPlatformPrincipal(): Promise<PlatformPrincipal> {
  const me = unwrap(await http().GET("/1.0/platform/me")) as { name: string; platform_admin: boolean; roles?: string[] };
  return { ...me, roles: me.roles ?? (me.platform_admin ? ["PLATFORM_ADMIN"] : []) };
}
