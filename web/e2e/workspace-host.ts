import type { APIRequestContext, Page } from "@playwright/test";
import { followConsoleHost, onConsolePage } from "./console-hosts";
import { adminPrincipal, METASTORE } from "./helpers";

// The dev personas' workspace (dev/seed-personas.sh) on its own host. With
// one host per console, sessions are host-only cookies: sign in and browse
// on the workspace's host, never on the base URL.

export const WORKSPACE = "analytics";
let origin = "";

/**
 * The workspace's own host when the console serves one host per console
 * (its deployment_name under E2E_WEB_DOMAIN, default localhost), else the
 * base URL's origin.
 */
async function workspaceOrigin(request: APIRequestContext, baseURL: string): Promise<string> {
  const base = new URL(baseURL);
  const domain = process.env.E2E_WEB_DOMAIN ?? "localhost";
  const response = await request.get(`${METASTORE}/api/1.0/lake/me`, { headers: { authorization: `Bearer dev:${adminPrincipal()}` } });
  if (!response.ok()) return base.origin;
  const me = (await response.json()) as { workspaces: { name: string; deployment_name?: string }[] };
  const label = me.workspaces.find((w) => w.name === WORKSPACE)?.deployment_name;
  return label ? `${base.protocol}//${label}.${domain}${base.port ? `:${base.port}` : ""}` : base.origin;
}

/** Resolves the workspace host once per worker. */
export async function useWorkspaceHost(request: APIRequestContext, baseURL: string | undefined) {
  origin ||= await workspaceOrigin(request, baseURL ?? "http://localhost:3470");
}

/**
 * Signs a dev persona (of the dev account) in on the workspace host, with
 * the static development form (LAKE_WEB_DEV_SIGN_IN=1; real users sign in
 * through the identity provider).
 */
export async function signInPersona(page: Page, principal: string) {
  // Another persona's session on this host would be kept: start from none.
  await page.context().clearCookies();
  await page.goto(`${origin}/sign-in`);
  await page.getByLabel("Principal name").fill(principal);
  await page.getByRole("button", { name: "Sign in", exact: true }).click();
  await page.waitForURL(onConsolePage);
  followConsoleHost(page);
}

/** An absolute URL of a workspace page on the workspace's host. */
export function at(path: string): string {
  return `${origin}/w/${WORKSPACE}${path}`;
}
