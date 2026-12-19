// The state of one sign-in through the identity provider
// (architecture.yaml#web_app.auth.sign_in), between /auth/login and
// /auth/callback. The redirect URI is always the bare domain's
// /auth/callback, so a sign-in started on a console host first hops to the
// bare domain with a sealed `start` (the host it started from, the console
// kind, the page asked for). There the PKCE verifier, the nonce and the
// state id go into a short-lived sealed cookie of the bare domain only, so
// the callback accepts nothing but the answer to a login this browser
// started (login CSRF). After a sign-in on the bare domain with several
// accounts, the pending cookie keeps the IdP tokens for the account picker.
import { seal, unseal } from "./seal";

export const FLOW_COOKIE = "lake_oidc";

/**
 * One flow cookie per sign-in, named after its state, so sign-ins started in
 * several tabs at once do not overwrite each other's PKCE verifier.
 */
export function flowCookieName(state: string): string {
  return `${FLOW_COOKIE}.${state.replace(/[^A-Za-z0-9_-]/g, "").slice(0, 16)}`;
}
export const PENDING_COOKIE = "lake_oidc_pending";
export const CALLBACK_PATH = "/auth/callback";
export const LOGIN_PATH = "/auth/login";
export { ACCOUNT_PICKER_PATH } from "./console-routing";

/** A login waits this long at the identity provider; the account picker as long. */
export const FLOW_TTL_MS = 10 * 60_000;

export type ConsoleKind = "account" | "platform";

/**
 * Where a sign-in started: the normalised console host, the console kind and the page asked for there.
 * `bind` is the nonce of the start host's BIND_COOKIE: the handoff back to that host must come with it,
 * which binds the code to the browser that started the sign-in (login CSRF).
 */
export type Start = { host: string; console: ConsoleKind; next: string; bind?: string };

/** Host-only cookie on the console host a sign-in started on (see Start.bind). */
export const BIND_COOKIE = "lake_sso_bind";

/** The bind cookie of one sign-in, named after its nonce so parallel sign-ins keep theirs. */
export function bindCookieName(bind: string): string {
  return `${BIND_COOKIE}.${bind.replace(/[^A-Za-z0-9_-]/g, "").slice(0, 16)}`;
}

export type Flow = { state: string; verifier: string; nonce: string; start: Start; exp: number };

export type Pending = { idToken: string; refresh: string; accounts: { name: string; deployment_mode?: string }[]; start: Start; exp: number };

const text = (v: unknown): v is string => typeof v === "string" && v !== "";

function isStart(v: unknown): v is Start {
  if (typeof v !== "object" || v === null) return false;
  const s = v as Record<string, unknown>;
  return text(s.host) && (s.console === "account" || s.console === "platform") && text(s.next) && s.next.startsWith("/") && (s.bind === undefined || text(s.bind));
}

function fresh(v: Record<string, unknown>, now: number): boolean {
  return typeof v.exp === "number" && v.exp > now;
}

export function sealStart(start: Start, now: number = Date.now()): string {
  return seal("oidc:start", { ...start, exp: now + FLOW_TTL_MS });
}

export function openStart(raw: string | null, now: number = Date.now()): Start | null {
  const v = unseal("oidc:start", raw);
  if (!isStart(v) || !fresh(v as unknown as Record<string, unknown>, now)) return null;
  return { host: v.host, console: v.console, next: v.next, ...(v.bind ? { bind: v.bind } : {}) };
}

export function sealFlow(flow: Flow): string {
  return seal("oidc:flow", flow);
}

/** The flow of the callback's `state`, when this browser started it and it has not expired. */
export function openFlow(raw: string | undefined, state: string | null, now: number = Date.now()): Flow | null {
  const v = unseal("oidc:flow", raw) as Record<string, unknown> | null;
  if (!v || !fresh(v, now) || !text(v.state) || v.state !== state) return null;
  if (!text(v.verifier) || !text(v.nonce) || !isStart(v.start)) return null;
  return v as unknown as Flow;
}

export function sealPending(p: Pending): string {
  return seal("oidc:pending", p);
}

export function openPending(raw: string | undefined, now: number = Date.now()): Pending | null {
  const v = unseal("oidc:pending", raw) as Record<string, unknown> | null;
  if (!v || !fresh(v, now) || !text(v.idToken) || !text(v.refresh) || !isStart(v.start) || !Array.isArray(v.accounts)) return null;
  return v as unknown as Pending;
}

/** Why a sign-in did not complete; the sign-in pages turn each into a fixed message (nothing from the URL is shown). */
export type SignInError =
  | "cancelled"
  | "sso"
  | "state"
  | "unavailable"
  | "not-configured"
  | "no-account"
  | "denied"
  | "unverified"
  | "no-workspace";

export const SIGN_IN_ERRORS: Record<SignInError, string> = {
  cancelled: "Sign-in was cancelled.",
  sso: "The identity provider did not sign you in. Try again.",
  state: "This sign-in link expired or was opened in another browser. Start again.",
  unavailable: "Sign-in is unavailable right now. Try again in a moment.",
  "not-configured": "Single sign-on is not configured on this server.",
  "no-account": "No account here has a user with your email. Ask an account admin to invite you.",
  denied: "Your user may not sign in here: it is deactivated, not assigned to this workspace, or the account is suspended.",
  unverified: "Your sign-in could not be verified: confirm your email address with the identity provider, then try again.",
  "no-workspace": "You are not a member of the workspace this console serves.",
};

export function isSignInError(v: string | undefined): v is SignInError {
  return v !== undefined && Object.hasOwn(SIGN_IN_ERRORS, v);
}

/** The sign-in error of a failed metastore call. */
export function errorOf(failure: { status: number }): SignInError {
  if (failure.status === 401) return "unverified";
  if (failure.status === 403) return "denied";
  if (failure.status >= 500) return "unavailable";
  return "sso";
}
