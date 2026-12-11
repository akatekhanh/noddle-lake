import { formatDevToken, parsePrincipal, parseWorkspaceHeader } from "./dev-token";

describe("dev token", () => {
  it("formats account-level and workspace tokens", () => {
    expect(formatDevToken("alice", null)).toBe("dev:alice");
    expect(formatDevToken("alice", "sales")).toBe("dev:alice@sales");
  });

  it("accepts only plain names in the cookie and the workspace header", () => {
    expect(parsePrincipal("alice")).toBe("alice");
    expect(parsePrincipal("bad name")).toBeNull();
    expect(parsePrincipal(undefined)).toBeNull();
    expect(parseWorkspaceHeader(null)).toBeNull();
    expect(parseWorkspaceHeader("-")).toBeNull();
    expect(parseWorkspaceHeader("sales")).toBe("sales");
    expect(() => parseWorkspaceHeader("a@b")).toThrow();
  });
});
