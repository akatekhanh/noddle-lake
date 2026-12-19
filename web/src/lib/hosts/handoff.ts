// One-time handoff codes between console hosts (architecture.yaml
// #web_app.hosts.rules): sealed by this web server (AES-GCM under
// LAKE_WEB_SESSION_KEY, src/lib/session/seal.ts), valid 60 seconds, bound
// to the target host, single use. A code carries the whole session to set
// there - an identity-provider session holds a platform token and a refresh
// token, so the code is sealed, not only signed. Server-only.
//
// The used-code store is in memory: a code is redeemable on the one web
// server process that minted it, which is what the dev stack runs. Several
// replicas would need a shared store (and the same key).
import { randomBytes } from "node:crypto";
import { seal, sealWith, unseal, unsealWith } from "@/lib/session/seal";
import { isAccountSso, isStaffSso, type AccountSso, type StaffSso } from "@/lib/session/sso-session";

export const HANDOFF_TTL_MS = 60_000;

/** The session a code carries: an identity-provider session, or a dev session (LAKE_WEB_DEV_SIGN_IN only). */
export type HandoffSession =
  | { kind: "account"; session: AccountSso }
  | { kind: "staff"; session: StaffSso }
  | { kind: "dev"; principal: string; account: string };

/**
 * What a code carries: the session to set on `host`, and where to go there. `bind`, when set, must
 * match the target host's sign-in bind cookie (a sign-in that started on that host).
 */
export type Handoff = { host: string; next: string; session: HandoffSession; bind?: string };
export type HandoffClaims = Handoff & { exp: number; jti: string };

export type HandoffFailure = "malformed" | "expired" | "host" | "replayed";
export type HandoffResult = { ok: true; claims: HandoffClaims } | { ok: false; reason: HandoffFailure };

const text = (v: unknown): v is string => typeof v === "string" && v !== "";

function isSession(v: unknown): v is HandoffSession {
  if (typeof v !== "object" || v === null) return false;
  const s = v as Record<string, unknown>;
  if (s.kind === "account") return isAccountSso(s.session);
  if (s.kind === "staff") return isStaffSso(s.session);
  return s.kind === "dev" && text(s.principal) && text(s.account);
}

function isClaims(v: unknown): v is HandoffClaims {
  if (typeof v !== "object" || v === null) return false;
  const c = v as Record<string, unknown>;
  return text(c.host) && text(c.next) && text(c.jti) && typeof c.exp === "number" && isSession(c.session) && (c.bind === undefined || text(c.bind));
}

function claimsOf(handoff: Handoff, now: number): HandoffClaims {
  return { ...handoff, exp: now + HANDOFF_TTL_MS, jti: randomBytes(16).toString("hex") };
}

/** A code under an explicit key (tests). */
export function sealHandoffWith(key: Buffer, handoff: Handoff, now: number = Date.now()): string {
  return sealWith(key, "handoff", claimsOf(handoff, now));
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

/** Checks opened claims for `host` and consumes them: expiry, host binding, then single use. */
function check(claims: unknown, host: string, used: UsedCodes, now: number): HandoffResult {
  if (!isClaims(claims)) return { ok: false, reason: "malformed" };
  if (claims.exp <= now) return { ok: false, reason: "expired" };
  if (claims.host !== host) return { ok: false, reason: "host" };
  if (!used.consume(claims.jti, claims.exp, now)) return { ok: false, reason: "replayed" };
  return { ok: true, claims };
}

/** Opens a code for `host` (the redeeming request's normalised Host) under an explicit key (tests). */
export function redeemHandoff(code: string, opts: { key: Buffer; host: string; used: UsedCodes; now?: number }): HandoffResult {
  return check(unsealWith(opts.key, "handoff", code), opts.host, opts.used, opts.now ?? Date.now());
}

// One used-code store per server process, shared by every route bundle.
const STORE = Symbol.for("noddle-lake.web.handoff-used");

function usedCodes(): UsedCodes {
  const holder = globalThis as typeof globalThis & { [STORE]?: UsedCodes };
  holder[STORE] ??= new UsedCodes();
  return holder[STORE];
}

export function mintHandoff(handoff: Handoff): string {
  return seal("handoff", claimsOf(handoff, Date.now()));
}

export function consumeHandoff(code: string, host: string): HandoffResult {
  return check(unseal("handoff", code), host, usedCodes(), Date.now());
}
