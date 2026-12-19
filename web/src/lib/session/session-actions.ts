// Browser side of the session routes: sign-out of either console (which also
// ends the session at the identity provider), the account picker's choice,
// and the static dev-token forms (LAKE_WEB_DEV_SIGN_IN=1 only;
// src/app/auth/session/route.ts and src/app/auth/platform-session/route.ts).
// Signing in itself is a plain navigation to /auth/login.
import { PLATFORM_SIGN_IN_PATH, SIGN_IN_PATH } from "./console-routing";

async function post(path: string, body: unknown): Promise<{ redirect?: unknown }> {
  const response = await fetch(path, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  });
  if (!response.ok) {
    const data = (await response.json().catch(() => ({}))) as { message?: string };
    throw new Error(data.message ?? "Could not sign in.");
  }
  return (await response.json().catch(() => ({}))) as { redirect?: unknown };
}

/** With one host per console: the dev user's console and the page asked for (architecture.yaml#web_app.hosts). */
export type SignInHints = { workspace?: string; console?: "account"; next: string };

/**
 * Dev account session; without an account the dev bootstrap account is
 * used. With `hints` (console hosts) the answer names where to go next: a
 * path on this host, or another host's one-time handoff URL.
 */
export async function startSession(principal: string, account?: string, hints?: SignInHints): Promise<string | undefined> {
  const base = account ? { principal, account } : { principal };
  const data = await post("/auth/session", hints ? { ...base, ...hints } : base);
  return typeof data.redirect === "string" ? data.redirect : undefined;
}

export async function startPlatformSession(principal: string): Promise<void> {
  await post("/auth/platform-session", { principal });
}

/** The account picker's choice: where the browser goes next (that account's console). */
export async function chooseAccount(account: string): Promise<string> {
  const data = await post("/auth/choose-account", { account });
  if (typeof data.redirect !== "string") throw new Error("Could not sign in.");
  return data.redirect;
}

function reload(path: string) {
  // A full page load drops every cached query of the old identity.
  window.location.assign(path);
}

/** Signs out of the account and workspace consoles on this host, and ends the identity-provider session. */
export async function endSession(): Promise<void> {
  await fetch("/auth/session", { method: "DELETE" });
  reload(SIGN_IN_PATH);
}

/** Signs out of the platform console only; an account session in the same browser is untouched. */
export async function endPlatformSession(): Promise<void> {
  await fetch("/auth/platform-session", { method: "DELETE" });
  reload(PLATFORM_SIGN_IN_PATH);
}
