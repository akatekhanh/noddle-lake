import {
  encodeSession,
  formatDevToken,
  formatPlatformToken,
  isValidAccountName,
  parsePlatformSession,
  parseSession,
  parseWorkspaceHeader,
} from "./dev-token";

describe("dev token", () => {
  it("keeps the pre-phase-5 shapes for a session without an account", () => {
    const session = { principal: "alice", account: null };
    expect(formatDevToken(session, null)).toBe("dev:alice");
    expect(formatDevToken(session, "sales")).toBe("dev:alice@sales");
  });

  it("names the account for a session with one (web_app.auth, phase 5)", () => {
    const session = { principal: "alice", account: "acme" };
    expect(formatDevToken(session, null)).toBe("dev:alice@acme/");
    expect(formatDevToken(session, "sales")).toBe("dev:alice@acme/sales");
  });

  it("formats the platform token", () => {
    expect(formatPlatformToken({ principal: "staff" })).toBe("devplatform:staff");
  });

  it("round-trips the account session cookie and refuses malformed values", () => {
    expect(parseSession(encodeSession({ principal: "alice", account: "acme" }))).toEqual({ principal: "alice", account: "acme" });
    expect(parseSession("alice")).toEqual({ principal: "alice", account: null });
    expect(parseSession("bad name")).toBeNull();
    expect(parseSession("alice@Acme")).toBeNull();
    expect(parseSession("alice@acme/sales")).toBeNull();
    expect(parseSession("alice@")).toBeNull();
    expect(parseSession(undefined)).toBeNull();
  });

  it("accepts only plain names in the platform cookie and the workspace header", () => {
    expect(parsePlatformSession("staff")).toEqual({ principal: "staff" });
    expect(parsePlatformSession("staff@acme")).toBeNull();
    expect(parseWorkspaceHeader(null)).toBeNull();
    expect(parseWorkspaceHeader("-")).toBeNull();
    expect(parseWorkspaceHeader("sales")).toBe("sales");
    expect(() => parseWorkspaceHeader("a@b")).toThrow();
    expect(() => parseWorkspaceHeader("a/b")).toThrow();
  });

  it("validates account names as createAccount does", () => {
    expect(isValidAccountName("acme-eu-1")).toBe(true);
    expect(isValidAccountName("Acme")).toBe(false);
    expect(isValidAccountName("acme_eu")).toBe(false);
    expect(isValidAccountName("-acme")).toBe(false);
  });
});
