// The web server as an OIDC confidential client (architecture.yaml
// #web_app.auth.sign_in): authorization code with PKCE (S256), one client
// per console kind - the accounts realm for the account and workspace
// consoles, the staff realm for the platform console. Server-only.
//
// Settings (secrets never logged):
//   LAKE_AUTH_OIDC_ISSUER, LAKE_AUTH_OIDC_CLIENT_ID (lake-console),
//   LAKE_WEB_OIDC_CLIENT_SECRET                      the accounts realm
//   LAKE_AUTH_STAFF_OIDC_ISSUER, LAKE_AUTH_STAFF_OIDC_CLIENT_ID
//   (lake-platform-console), LAKE_WEB_STAFF_OIDC_CLIENT_SECRET   the staff realm
import { createHash } from "node:crypto";

export type Realm = "accounts" | "staff";
export type OidcClient = { realm: Realm; issuer: string; clientId: string; clientSecret: string };

function env(name: string): string | null {
  const v = process.env[name]?.trim();
  return v ? v : null;
}

/** The client of `realm`, or null when sign-in through it is not configured. */
export function oidcClient(realm: Realm): OidcClient | null {
  const [issuerVar, idVar, secretVar, defaultId] =
    realm === "accounts"
      ? ["LAKE_AUTH_OIDC_ISSUER", "LAKE_AUTH_OIDC_CLIENT_ID", "LAKE_WEB_OIDC_CLIENT_SECRET", "lake-console"]
      : ["LAKE_AUTH_STAFF_OIDC_ISSUER", "LAKE_AUTH_STAFF_OIDC_CLIENT_ID", "LAKE_WEB_STAFF_OIDC_CLIENT_SECRET", "lake-platform-console"];
  const issuer = env(issuerVar);
  const clientSecret = env(secretVar);
  if (!issuer || !clientSecret) return null;
  return { realm, issuer: issuer.replace(/\/+$/, ""), clientId: env(idVar) ?? defaultId, clientSecret };
}

/** Why a call to the identity provider failed: it refused (`refused`) or did not answer (`unavailable`). */
export class OidcError extends Error {
  constructor(
    readonly kind: "refused" | "unavailable",
    message: string,
  ) {
    super(message);
  }
}

type Discovery = { authorization_endpoint: string; token_endpoint: string; end_session_endpoint?: string };

const DISCOVERY_TTL_MS = 10 * 60_000;
const CACHE = Symbol.for("noddle-lake.web.oidc-discovery");
type Entry = { at: number; value: Discovery };

function cache(): Map<string, Entry> {
  const holder = globalThis as typeof globalThis & { [CACHE]?: Map<string, Entry> };
  holder[CACHE] ??= new Map();
  return holder[CACHE];
}

async function discover(issuer: string): Promise<Discovery> {
  const hit = cache().get(issuer);
  if (hit && Date.now() - hit.at < DISCOVERY_TTL_MS) return hit.value;
  let response: Response;
  try {
    response = await fetch(`${issuer}/.well-known/openid-configuration`, { cache: "no-store" });
  } catch {
    throw new OidcError("unavailable", "the identity provider did not answer");
  }
  if (!response.ok) throw new OidcError("unavailable", `identity provider discovery: HTTP ${response.status}`);
  const d = (await response.json()) as Partial<Discovery>;
  if (typeof d.authorization_endpoint !== "string" || typeof d.token_endpoint !== "string") {
    throw new OidcError("unavailable", "identity provider discovery is incomplete");
  }
  const value: Discovery = { authorization_endpoint: d.authorization_endpoint, token_endpoint: d.token_endpoint, end_session_endpoint: d.end_session_endpoint };
  cache().set(issuer, { at: Date.now(), value });
  return value;
}

/** S256 code challenge of a PKCE verifier (RFC 7636). */
export function pkceChallenge(verifier: string): string {
  return createHash("sha256").update(verifier, "ascii").digest("base64url");
}

export type AuthorizeParams = {
  redirectUri: string;
  state: string;
  nonce: string;
  verifier: string;
  /** The account whose Organization the login goes to (Keycloak `organization:<alias>` scope). */
  organization?: string;
};

/** The identity provider's authorization URL for one sign-in. */
export async function authorizationUrl(client: OidcClient, p: AuthorizeParams): Promise<string> {
  const d = await discover(client.issuer);
  const url = new URL(d.authorization_endpoint);
  const scope = ["openid", "email", "profile", ...(p.organization ? [`organization:${p.organization}`] : [])];
  const params: Record<string, string> = {
    response_type: "code",
    client_id: client.clientId,
    redirect_uri: p.redirectUri,
    scope: scope.join(" "),
    state: p.state,
    nonce: p.nonce,
    code_challenge: pkceChallenge(p.verifier),
    code_challenge_method: "S256",
  };
  for (const [k, v] of Object.entries(params)) url.searchParams.set(k, v);
  return url.toString();
}

/** The tokens of one grant: the ID token (exchanged at the metastore) and the refresh token (kept sealed). */
export type IdpTokens = { idToken: string; refreshToken: string };

async function post(url: string, form: Record<string, string>): Promise<Response> {
  try {
    return await fetch(url, {
      method: "POST",
      headers: { "content-type": "application/x-www-form-urlencoded" },
      body: new URLSearchParams(form).toString(),
      cache: "no-store",
    });
  } catch {
    throw new OidcError("unavailable", "the identity provider did not answer");
  }
}

async function grant(client: OidcClient, form: Record<string, string>): Promise<IdpTokens> {
  const d = await discover(client.issuer);
  const response = await post(d.token_endpoint, { ...form, client_id: client.clientId, client_secret: client.clientSecret });
  const body = (await response.json().catch(() => ({}))) as { id_token?: unknown; refresh_token?: unknown; error?: unknown };
  if (!response.ok) {
    const kind = response.status >= 500 ? "unavailable" : "refused";
    throw new OidcError(kind, `identity provider token endpoint: ${typeof body.error === "string" ? body.error : `HTTP ${response.status}`}`);
  }
  if (typeof body.id_token !== "string" || typeof body.refresh_token !== "string") {
    throw new OidcError("refused", "the identity provider returned no ID token or refresh token");
  }
  return { idToken: body.id_token, refreshToken: body.refresh_token };
}

/** The authorization code of the callback, redeemed with its PKCE verifier. */
export function redeemCode(client: OidcClient, code: string, verifier: string, redirectUri: string): Promise<IdpTokens> {
  return grant(client, { grant_type: "authorization_code", code, code_verifier: verifier, redirect_uri: redirectUri });
}

/** New tokens from the refresh token (a new ID token to exchange again). */
export function refreshTokens(client: OidcClient, refreshToken: string): Promise<IdpTokens> {
  return grant(client, { grant_type: "refresh_token", refresh_token: refreshToken, scope: "openid email profile" });
}

/**
 * Ends the user's session at the identity provider (sign-out): the back
 * channel logout of a confidential client with its refresh token. Best
 * effort - the console's cookie is cleared either way.
 */
export async function endIdpSession(client: OidcClient, refreshToken: string): Promise<boolean> {
  try {
    const d = await discover(client.issuer);
    if (!d.end_session_endpoint) return false;
    const response = await post(d.end_session_endpoint, { client_id: client.clientId, client_secret: client.clientSecret, refresh_token: refreshToken });
    return response.ok;
  } catch {
    return false;
  }
}
