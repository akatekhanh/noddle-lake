// What src/proxy.ts does with a page request on a console host
// (architecture.yaml#web_app.hosts). Pure, so the rules are unit tested.
//
// The host decides the zone and the tenant. Pages stay in their route
// trees (/platform, /account, /w/[workspace]); a path outside the host's
// tree is redirected into it, so the browser URL always carries the tree
// root and the client keeps deriving the calling workspace from /w/<name>
// (src/lib/api/client.ts). A path of another console goes to that
// console's host: within one account through /auth/go (which mints the
// one-time handoff code), to the platform host plainly (nothing crosses).
import { ACCOUNT_PICKER_PATH, PLATFORM_ROOT, PLATFORM_SIGN_IN_PATH, SIGN_IN_PATH } from "@/lib/session/console-routing";
import type { DevSession, PlatformSession } from "@/lib/session/dev-token";
import type { ConsoleHost } from "./console-host";

export const GO_PATH = "/auth/go";
export const HANDOFF_PATH = "/auth/handoff";
const ACCOUNT_ROOT = "/account";

export type PageAction =
  | { type: "next" }
  /** `location` is a same-host path, or an absolute URL when `crossHost` is "platform". */
  | { type: "redirect"; location: string; crossHost?: "account" | "platform" }
  | { type: "not-found" };

export type PageContext = {
  host: ConsoleHost;
  pathname: string;
  search: string;
  /** The account session when it belongs to this host (account host: same account; workspace host: resolved). */
  session: DevSession | null;
  platform: PlatformSession | null;
  /** Workspace host: the name of the host's workspace when the session may open it, else null. */
  workspace: string | null;
  /** Origin of the platform host, for paths of the platform console. */
  platformOrigin: string;
};

function under(pathname: string, root: string): boolean {
  return pathname === root || pathname.startsWith(`${root}/`);
}

/** The workspace segment of /w/<name>/..., decoded; null elsewhere. */
export function workspaceOfPath(pathname: string): string | null {
  const match = /^\/w\/([^/]+)/.exec(pathname);
  if (!match?.[1]) return null;
  try {
    return decodeURIComponent(match[1]);
  } catch {
    return null;
  }
}

const go = (params: Record<string, string>): PageAction => ({
  type: "redirect",
  location: `${GO_PATH}?${new URLSearchParams(params).toString()}`,
  crossHost: "account",
});

const redirect = (location: string): PageAction => ({ type: "redirect", location });

function signIn(path: string, next: string): PageAction {
  return redirect(next === "/" ? path : `${path}?next=${encodeURIComponent(next)}`);
}

function intoTree(root: string, pathname: string, search: string): PageAction {
  return redirect(`${root}${pathname === "/" ? "" : pathname}${search}`);
}

export function routePage(ctx: PageContext): PageAction {
  const { host, pathname, search } = ctx;
  const next = `${pathname}${search}`;
  if (host.kind === "unknown") return { type: "not-found" };
  if (host.kind === "single") return { type: "next" };
  if (host.kind === "platform") {
    if (pathname === SIGN_IN_PATH) return redirect(`${PLATFORM_SIGN_IN_PATH}${search}`);
    if (!under(pathname, PLATFORM_ROOT)) return intoTree(PLATFORM_ROOT, pathname, search);
    if (pathname === PLATFORM_SIGN_IN_PATH || ctx.platform) return { type: "next" };
    return signIn(PLATFORM_SIGN_IN_PATH, next);
  }
  if (pathname === SIGN_IN_PATH) return { type: "next" };
  // The bare domain is the product's public domain, not a console: it serves
  // the sign-in entry only. Console paths (/platform, /account, /w/...) live
  // on their hosts and are not found here.
  // After a sign-in there, a user of several accounts picks one (the account picker).
  if (host.kind === "bare") {
    if (pathname === ACCOUNT_PICKER_PATH) return { type: "next" };
    return pathname === "/" ? redirect(SIGN_IN_PATH) : { type: "not-found" };
  }
  if (under(pathname, PLATFORM_ROOT)) return { type: "redirect", location: `${ctx.platformOrigin}${next}`, crossHost: "platform" };
  if (!ctx.session) return signIn(SIGN_IN_PATH, next);
  const target = workspaceOfPath(pathname);
  if (host.kind === "account") {
    if (target !== null) return go({ workspace: target, next });
    if (pathname === "/" || under(pathname, ACCOUNT_ROOT)) return { type: "next" };
    return intoTree(ACCOUNT_ROOT, pathname, search);
  }
  // Workspace host: ctx.workspace is set whenever ctx.session is.
  const own = ctx.workspace ?? "";
  if (under(pathname, ACCOUNT_ROOT)) return go({ to: "account", next });
  if (target !== null) return target === own ? { type: "next" } : go({ workspace: target, next });
  return intoTree(`/w/${encodeURIComponent(own)}`, pathname, search);
}
