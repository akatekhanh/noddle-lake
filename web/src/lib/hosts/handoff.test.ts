import { HANDOFF_TTL_MS, redeemHandoff, signHandoff, UsedCodes } from "./handoff";

const secret = Buffer.from("test-secret-test-secret-test-secret");
const session = { host: "ws-1.localhost:3470", principal: "alice", account: "acme", next: "/w/sales" };
const NOW = 1_000_000;

function redeem(code: string, overrides: { host?: string; now?: number; used?: UsedCodes; secret?: Buffer } = {}) {
  return redeemHandoff(code, { secret: overrides.secret ?? secret, host: overrides.host ?? session.host, used: overrides.used ?? new UsedCodes(), now: overrides.now ?? NOW + 1 });
}

describe("handoff codes", () => {
  it("carries the session to the host it is bound to", () => {
    const result = redeem(signHandoff(session, secret, NOW));
    expect(result.ok).toBe(true);
    if (result.ok) {
      expect(result.claims).toMatchObject(session);
      expect(result.claims.exp).toBe(NOW + HANDOFF_TTL_MS);
    }
  });

  it("is valid for 60 seconds only", () => {
    const code = signHandoff(session, secret, NOW);
    expect(redeem(code, { now: NOW + HANDOFF_TTL_MS - 1 }).ok).toBe(true);
    expect(redeem(code, { now: NOW + HANDOFF_TTL_MS })).toEqual({ ok: false, reason: "expired" });
  });

  it("is refused on any other host", () => {
    const code = signHandoff(session, secret, NOW);
    expect(redeem(code, { host: "ws-2.localhost:3470" })).toEqual({ ok: false, reason: "host" });
    expect(redeem(code, { host: "ws-1.localhost:3471" })).toEqual({ ok: false, reason: "host" });
  });

  it("is single use", () => {
    const used = new UsedCodes();
    const code = signHandoff(session, secret, NOW);
    expect(redeem(code, { used }).ok).toBe(true);
    expect(redeem(code, { used })).toEqual({ ok: false, reason: "replayed" });
    expect(redeem(signHandoff(session, secret, NOW), { used }).ok).toBe(true);
  });

  it("refuses a code signed with another key or changed in transit", () => {
    const code = signHandoff(session, secret, NOW);
    expect(redeem(code, { secret: Buffer.from("another-secret-another-secret-123") })).toEqual({ ok: false, reason: "signature" });
    const [payload, signature] = code.split(".");
    const forged = Buffer.from(JSON.stringify({ ...JSON.parse(Buffer.from(payload!, "base64url").toString()), principal: "admin" })).toString("base64url");
    expect(redeem(`${forged}.${signature}`)).toEqual({ ok: false, reason: "signature" });
    expect(redeem(`${payload}.${signature}x`)).toEqual({ ok: false, reason: "signature" });
  });

  it("refuses malformed codes", () => {
    for (const code of ["", "abc", "a.b.c", ".", "a."]) {
      expect(redeem(code).ok).toBe(false);
    }
  });
});
