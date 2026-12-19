import type { Page } from "@playwright/test";

// One host per console (architecture.yaml#web_app.hosts; dev/up.sh serves
// them unless --no-web-hosts): the platform console on platform.<domain>,
// an account's console on <account>.admin.<domain>, a workspace on
// <deployment_name>.<domain>. Sessions are host-only cookies, and the bare
// domain has no console pages. The specs keep writing paths ("/w/<ws>/sql",
// "/account/..."): after a sign-in, followConsoleHost resolves them against
// the console host the browser is on, and moving from the account console
// into a workspace path hands the session over to that workspace's host
// (one-time code), as a user's click does. On a single-host console every
// origin is the base URL's and nothing changes.

const BASE = new URL(process.env.E2E_BASE_URL ?? "http://localhost:3470");
let hosted: boolean | undefined;

/** Whether the console under test serves one host per console (its bare domain has no console pages). */
export async function consoleHosts(page: Page): Promise<boolean> {
  if (hosted === undefined) {
    if (process.env.E2E_WEB_DOMAIN !== undefined) hosted = process.env.E2E_WEB_DOMAIN !== "";
    else hosted = (await page.request.get(`${BASE.origin}/platform/sign-in`, { maxRedirects: 0 })).status() === 404;
  }
  return hosted;
}

/** The console domain: E2E_WEB_DOMAIN, else the base URL's host name. */
function domain(): string {
  return process.env.E2E_WEB_DOMAIN || BASE.hostname;
}

/** The origin of a console host label (e.g. "platform"), or the base URL's origin on a single host. */
export async function hostOrigin(page: Page, label: string): Promise<string> {
  if (!(await consoleHosts(page))) return BASE.origin;
  return `${BASE.protocol}//${label}.${domain()}${BASE.port ? `:${BASE.port}` : ""}`;
}

/**
 * Whether a sign-in has landed on a console page: past /sign-in, the
 * cross-host handoff (/auth/...) and the host's root, which the client
 * router then replaces with its console's start page (a click before that
 * lands is overridden by the replace).
 */
export function onConsolePage(url: URL): boolean {
  return url.pathname !== "/" && !url.pathname.startsWith("/sign-in") && !url.pathname.startsWith("/auth/");
}

const followed = new WeakSet<Page>();

/**
 * From now on, a path given to page.goto resolves against the origin the
 * page is on (a console host), not the base URL. Absolute URLs are unchanged.
 */
export function followConsoleHost(page: Page) {
  if (followed.has(page)) return;
  followed.add(page);
  const goto = page.goto.bind(page);
  page.goto = (url, options) => {
    if (url.startsWith("/")) {
      const current = page.url();
      const origin = current.startsWith("http") ? new URL(current).origin : BASE.origin;
      return goto(`${origin}${url}`, options);
    }
    return goto(url, options);
  };
}
