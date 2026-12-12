// One-time handoff codes between console hosts of one account
// (architecture.yaml#web_app.hosts.rules): signed by this web server
// (HMAC-SHA256 with LAKE_WEB_SESSION_SECRET), valid 60 seconds, bound to
// the target host, single use. Server-only (node:crypto).
//
// The used-code store is in memory: a code is redeemable on the one web
// server process that minted it, which is what the dev stack runs. Several
// replicas would need a shared store (and the same secret).
import { createHmac, randomBytes, timingSafeEqual } from "node:crypto";

export const HANDOFF_TTL_MS = 60_000;

/** What a code carries: the session to set on `host`, and where to go there. */
export type HandoffSession = { host: string; principal: string; account: string; next: string };
export type HandoffClaims = HandoffSession & { exp: number; jti: string };

export type HandoffFailure = "malformed" | "signature" | "expired" | "host" | "replayed";
export type HandoffResult = { ok: true; claims: HandoffClaims } | { ok: false; reason: HandoffFailure };

function b64url(data: Buffer | string): string {
  return Buffer.from(data).toString("base64url");
}

function mac(secret: Buffer, payload: string): Buffer {
  return createHmac("sha256", secret).update(payload).digest();
}

/** `<payload>.<signature>`, both base64url; the payload is the JSON claims. */
export function signHandoff(session: HandoffSession, secret: Buffer, now: number = Date.now()): string {
  const claims: HandoffClaims = { ...session, exp: now + HANDOFF_TTL_MS, jti: randomBytes(16).toString("hex") };
  const payload = b64url(JSON.stringify(claims));
  return `${payload}.${b64url(mac(secret, payload))}`;
}

function parseClaims(payload: string): HandoffClaims | null {
  try {
    const c = JSON.parse(Buffer.from(payload, "base64url").toString("utf8")) as Partial<HandoffClaims>;
    const strings = [c.host, c.principal, c.account, c.next, c.jti].every((v) => typeof v === "string" && v !== "");
    return strings && typeof c.exp === "number" ? (c as HandoffClaims) : null;
  } catch {
    return null;
  }
}

/** Codes already redeemed, until they expire anyway. */
export class UsedCodes {
  private readonly used = new Map<string, number>();

  /** True the first time `jti` is consumed; false on a replay. */
  consume(jti: string, exp: number, now: number): boolean {
    for (const [id, until] of this.used) if (until <= now) this.used.delete(id);
    if (this.used.has(jti)) return false;
    this.used.set(jti, exp);
    return true;
  }
}

/**
 * Checks a code for `host` (the redeeming request's normalised Host) and
 * consumes it: signature first, then expiry and host binding, then single use.
 */
export function redeemHandoff(code: string, opts: { secret: Buffer; host: string; used: UsedCodes; now?: number }): HandoffResult {
  const now = opts.now ?? Date.now();
  const [payload, signature, extra] = code.split(".");
  if (!payload || !signature || extra !== undefined) return { ok: false, reason: "malformed" };
  const expected = mac(opts.secret, payload);
  const given = Buffer.from(signature, "base64url");
  if (given.length !== expected.length || !timingSafeEqual(given, expected)) return { ok: false, reason: "signature" };
  const claims = parseClaims(payload);
  if (!claims) return { ok: false, reason: "malformed" };
  if (claims.exp <= now) return { ok: false, reason: "expired" };
  if (claims.host !== opts.host) return { ok: false, reason: "host" };
  if (!opts.used.consume(claims.jti, claims.exp, now)) return { ok: false, reason: "replayed" };
  return { ok: true, claims };
}

// One secret and one store per server process, shared by every route
// bundle through globalThis. The random dev secret is never logged.
const STATE = Symbol.for("noddle-lake.web.handoff");
type State = { secret: Buffer; used: UsedCodes };

function state(): State {
  const holder = globalThis as typeof globalThis & { [STATE]?: State };
  if (!holder[STATE]) {
    const configured = process.env.LAKE_WEB_SESSION_SECRET?.trim();
    holder[STATE] = { secret: configured ? Buffer.from(configured, "utf8") : randomBytes(32), used: new UsedCodes() };
  }
  return holder[STATE];
}

export function mintHandoff(session: HandoffSession): string {
  return signHandoff(session, state().secret);
}

export function consumeHandoff(code: string, host: string): HandoffResult {
  const { secret, used } = state();
  return redeemHandoff(code, { secret, host, used });
}
