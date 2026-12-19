// Server-side calls of the sign-in operations (ADR-016, openapi
// exchangeToken and listSignInAccounts): the web server trades the
// identity provider's ID token for a platform token, and re-scopes a
// platform token to another workspace. Neither takes a bearer token; the
// subject token is the credential. Server-only (route handlers and
// src/proxy.ts); the browser never calls them.
import { metastoreUrl } from "@/lib/hosts/directory";

const TOKENS_PATH = "/api/1.0/unity-control/auth/tokens";
const ACCOUNTS_PATH = "/api/1.0/unity-control/auth/accounts";
const GRANT = "urn:ietf:params:oauth:grant-type:token-exchange";

export const ACCOUNT_AUDIENCE = "noddle-lake";
export const STAFF_AUDIENCE = "noddle-lake-platform";

export type AuthFailure = { ok: false; status: number; code: string; message: string };
/** A platform token and when it expires (epoch ms). */
export type PlatformToken = { ok: true; token: string; exp: number };
export type SignInAccount = { name: string; deployment_mode?: string };

export type ExchangeRequest = {
  /** An ID token, or a platform token to re-scope. */
  subject: string;
  type: "id_token" | "access_token";
  /** Account name; required with an ID token. */
  account?: string;
  /** Workspace name; absent or null = the account's default workspace. */
  workspace?: string | null;
  audience?: typeof ACCOUNT_AUDIENCE | typeof STAFF_AUDIENCE;
};

async function postForm(path: string, form: Record<string, string>): Promise<{ status: number; body: Record<string, unknown> } | AuthFailure> {
  let response: Response;
  try {
    response = await fetch(new URL(path, metastoreUrl()), {
      method: "POST",
      headers: { "content-type": "application/x-www-form-urlencoded" },
      body: new URLSearchParams(form).toString(),
      cache: "no-store",
    });
  } catch {
    return { ok: false, status: 503, code: "TEMPORARILY_UNAVAILABLE", message: "TEMPORARILY_UNAVAILABLE: the metastore did not answer." };
  }
  const body = (await response.json().catch(() => ({}))) as Record<string, unknown>;
  if (!response.ok) {
    const code = typeof body.error_code === "string" ? body.error_code : `HTTP_${response.status}`;
    const message = typeof body.message === "string" ? body.message : `HTTP ${response.status}`;
    return { ok: false, status: response.status, code, message };
  }
  return { status: response.status, body };
}

/** exchangeToken: a platform token of one account (and workspace), or of a staff member. */
export async function exchangeToken(req: ExchangeRequest, now: number = Date.now()): Promise<PlatformToken | AuthFailure> {
  const form: Record<string, string> = {
    grant_type: GRANT,
    subject_token: req.subject,
    subject_token_type: `urn:ietf:params:oauth:token-type:${req.type}`,
  };
  if (req.account) form.account = req.account;
  if (req.workspace) form.workspace = req.workspace;
  if (req.audience) form.audience = req.audience;
  const result = await postForm(TOKENS_PATH, form);
  if ("ok" in result) return result;
  const { access_token, expires_in } = result.body;
  if (typeof access_token !== "string" || typeof expires_in !== "number") {
    return { ok: false, status: 502, code: "INTERNAL_ERROR", message: "the metastore returned no platform token" };
  }
  return { ok: true, token: access_token, exp: now + expires_in * 1000 };
}

/** listSignInAccounts: the accounts whose directory holds the ID token's verified email. */
export async function listSignInAccounts(idToken: string): Promise<{ ok: true; accounts: SignInAccount[] } | AuthFailure> {
  const result = await postForm(ACCOUNTS_PATH, { id_token: idToken });
  if ("ok" in result) return result;
  const raw = Array.isArray(result.body.accounts) ? (result.body.accounts as Partial<SignInAccount>[]) : [];
  const accounts = raw
    .filter((a): a is SignInAccount => typeof a.name === "string")
    .map((a) => ({ name: a.name, deployment_mode: typeof a.deployment_mode === "string" ? a.deployment_mode : undefined }));
  return { ok: true, accounts };
}
