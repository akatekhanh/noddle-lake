import { authorizationFor, nextWithinConsole, signInRedirect, type Sessions } from "./console-routing";

const account = { principal: "alice", account: "acme" };
const legacy = { principal: "alice", account: null };
const platform = { principal: "staff" };

describe("authorizationFor", () => {
  it("builds the phase-5 account and workspace token shapes", () => {
    const sessions: Sessions = { account, platform: null };
    expect(authorizationFor("/api/1.0/lake/workspaces", sessions, "-")).toBe("Bearer dev:alice@acme/");
    expect(authorizationFor("/api/2.1/unity-catalog/catalogs", sessions, "sales")).toBe("Bearer dev:alice@acme/sales");
  });

  it("keeps today's shapes when the session names no account", () => {
    const sessions: Sessions = { account: legacy, platform: null };
    expect(authorizationFor("/api/1.0/lake/me", sessions, null)).toBe("Bearer dev:alice");
    expect(authorizationFor("/api/1.0/lake/me", sessions, "sales")).toBe("Bearer dev:alice@sales");
  });

  it("sends the platform token on platform operations only", () => {
    const both: Sessions = { account, platform };
    expect(authorizationFor("/api/1.0/platform/accounts", both, "-")).toBe("Bearer devplatform:staff");
    expect(authorizationFor("/api/1.0/platform/accounts/abc", both, null)).toBe("Bearer devplatform:staff");
    expect(authorizationFor("/api/1.0/lake/account", both, "-")).toBe("Bearer dev:alice@acme/");
    expect(authorizationFor("/api/1.0/platformer", both, "-")).toBe("Bearer dev:alice@acme/");
  });

  it("never turns one session kind into the other's token", () => {
    expect(authorizationFor("/api/1.0/platform/accounts", { account, platform: null }, null)).toBeNull();
    expect(authorizationFor("/api/1.0/lake/me", { account: null, platform }, null)).toBeNull();
  });

  it("refuses a malformed workspace header", () => {
    expect(() => authorizationFor("/api/1.0/lake/me", { account, platform: null }, "a/b")).toThrow();
  });
});

describe("signInRedirect", () => {
  it("sends a platform session alone away from the account and workspace consoles", () => {
    const sessions: Sessions = { account: null, platform };
    expect(signInRedirect("/account/workspaces", "", sessions)).toBe("/sign-in?next=%2Faccount%2Fworkspaces");
    expect(signInRedirect("/w/sales/catalog", "?x=1", sessions)).toBe("/sign-in?next=%2Fw%2Fsales%2Fcatalog%3Fx%3D1");
    expect(signInRedirect("/platform/accounts", "", sessions)).toBeNull();
    expect(signInRedirect("/", "", sessions)).toBe("/platform");
  });

  it("sends an account session alone away from the platform console", () => {
    const sessions: Sessions = { account, platform: null };
    expect(signInRedirect("/platform", "", sessions)).toBe("/platform/sign-in?next=%2Fplatform");
    expect(signInRedirect("/platform/accounts", "?drawer=1", sessions)).toBe("/platform/sign-in?next=%2Fplatform%2Faccounts%3Fdrawer%3D1");
    expect(signInRedirect("/account", "", sessions)).toBeNull();
  });

  it("lets both sign-in pages render without a session", () => {
    const none: Sessions = { account: null, platform: null };
    expect(signInRedirect("/platform/sign-in", "", none)).toBeNull();
    expect(signInRedirect("/", "", none)).toBe("/sign-in");
  });
});

describe("nextWithinConsole", () => {
  it("keeps the target inside the console signed in to", () => {
    expect(nextWithinConsole("platform", "/platform/accounts?status=active")).toBe("/platform/accounts?status=active");
    expect(nextWithinConsole("platform", "/account")).toBe("/platform");
    expect(nextWithinConsole("platform", "/platform/sign-in")).toBe("/platform");
    expect(nextWithinConsole("account", "/platform/accounts")).toBe("/");
    expect(nextWithinConsole("account", "/w/sales/catalog")).toBe("/w/sales/catalog");
  });
});
