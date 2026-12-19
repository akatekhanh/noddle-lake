import { errorOf, openFlow, openPending, openStart, sealFlow, sealPending, sealStart, SIGN_IN_ERRORS, isSignInError } from "./sso-flow";

const start = { host: "acme.admin.localhost:3470", console: "account" as const, next: "/account" };

describe("the sign-in flow state", () => {
  it("relays the start host sealed and for ten minutes only", () => {
    const now = 1_000_000;
    const sealed = sealStart(start, now);
    expect(openStart(sealed, now + 1)).toEqual(start);
    expect(openStart(sealed, now + 10 * 60_000)).toBeNull();
    expect(openStart("forged", now)).toBeNull();
  });

  it("accepts the callback of the login this browser started only", () => {
    const flow = { state: "s1", verifier: "v", nonce: "n", start, exp: Date.now() + 60_000 };
    const cookie = sealFlow(flow);
    expect(openFlow(cookie, "s1")).toEqual(flow);
    expect(openFlow(cookie, "s2")).toBeNull();
    expect(openFlow(undefined, "s1")).toBeNull();
    expect(openFlow(sealFlow({ ...flow, exp: Date.now() - 1 }), "s1")).toBeNull();
  });

  it("keeps the account picker's sign-in sealed and short-lived", () => {
    const pending = { idToken: "id", refresh: "r", accounts: [{ name: "acme" }], start, exp: Date.now() + 60_000 };
    expect(openPending(sealPending(pending))).toEqual(pending);
    expect(openPending(sealPending({ ...pending, exp: Date.now() - 1 }))).toBeNull();
  });

  it("maps failures to fixed messages only", () => {
    expect(errorOf({ status: 401 })).toBe("unverified");
    expect(errorOf({ status: 403 })).toBe("denied");
    expect(errorOf({ status: 503 })).toBe("unavailable");
    expect(isSignInError("denied")).toBe(true);
    expect(isSignInError("<script>")).toBe(false);
    expect(isSignInError("toString")).toBe(false);
    expect(Object.values(SIGN_IN_ERRORS).every((m) => m.endsWith("."))).toBe(true);
  });
});
