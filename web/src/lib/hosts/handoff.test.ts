import { deriveKey } from "@/lib/session/seal";
import { HANDOFF_TTL_MS, redeemHandoff, sealHandoffWith, UsedCodes, type Handoff } from "./handoff";

const key = deriveKey("test-key");
const host = "ws-1.localhost:3470";
const sso = { host, principal: "alice", account: "acme", workspace: "sales", token: "a.b.c", exp: 5_000_000, refresh: "r" };
const handoff: Handoff = { host, next: "/w/sales", session: { kind: "account", session: sso } };
const NOW = 1_000_000;

function redeem(code: string, overrides: { host?: string; now?: number; used?: UsedCodes; key?: Buffer } = {}) {
  return redeemHandoff(code, { key: overrides.key ?? key, host: overrides.host ?? host, used: overrides.used ?? new UsedCodes(), now: overrides.now ?? NOW + 1 });
}

describe("handoff codes", () => {
  it("carries the whole session to the host it is bound to", () => {
    const result = redeem(sealHandoffWith(key, handoff, NOW));
    expect(result.ok).toBe(true);
    if (result.ok) {
      expect(result.claims).toMatchObject(handoff);
      expect(result.claims.exp).toBe(NOW + HANDOFF_TTL_MS);
    }
  });

  it("keeps the tokens out of sight", () => {
    const code = sealHandoffWith(key, handoff, NOW);
    expect(Buffer.from(code, "base64url").toString("latin1")).not.toContain("a.b.c");
  });

  it("carries staff and dev sessions", () => {
    const staff: Handoff = { host: "platform.localhost:3470", next: "/platform", session: { kind: "staff", session: { host: "platform.localhost:3470", principal: "root", token: "t", exp: 1, refresh: "r" } } };
    expect(redeem(sealHandoffWith(key, staff, NOW), { host: staff.host }).ok).toBe(true);
    const dev: Handoff = { host, next: "/", session: { kind: "dev", principal: "alice", account: "acme" } };
    expect(redeem(sealHandoffWith(key, dev, NOW)).ok).toBe(true);
  });

  it("is valid for 60 seconds only", () => {
    const code = sealHandoffWith(key, handoff, NOW);
    expect(redeem(code, { now: NOW + HANDOFF_TTL_MS - 1 }).ok).toBe(true);
    expect(redeem(code, { now: NOW + HANDOFF_TTL_MS })).toEqual({ ok: false, reason: "expired" });
  });

  it("is refused on any other host", () => {
    const code = sealHandoffWith(key, handoff, NOW);
    expect(redeem(code, { host: "ws-2.localhost:3470" })).toEqual({ ok: false, reason: "host" });
    expect(redeem(code, { host: "ws-1.localhost:3471" })).toEqual({ ok: false, reason: "host" });
  });

  it("is single use", () => {
    const used = new UsedCodes();
    const code = sealHandoffWith(key, handoff, NOW);
    expect(redeem(code, { used }).ok).toBe(true);
    expect(redeem(code, { used })).toEqual({ ok: false, reason: "replayed" });
    expect(redeem(sealHandoffWith(key, handoff, NOW), { used }).ok).toBe(true);
  });

  it("refuses a code sealed with another key or changed in transit", () => {
    const code = sealHandoffWith(key, handoff, NOW);
    expect(redeem(code, { key: deriveKey("another-key") })).toEqual({ ok: false, reason: "malformed" });
    const raw = Buffer.from(code, "base64url");
    raw[20] = (raw[20] ?? 0) ^ 1;
    expect(redeem(raw.toString("base64url"))).toEqual({ ok: false, reason: "malformed" });
  });

  it("refuses malformed codes", () => {
    for (const code of ["", "abc", "a.b.c", ".", "a."]) {
      expect(redeem(code).ok).toBe(false);
    }
  });
});
