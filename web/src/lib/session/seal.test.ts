import { deriveKey, sealWith, unsealWith } from "./seal";
import { openAccount, sealAccount } from "./sso-session";

const key = deriveKey("k");

describe("sealed values", () => {
  it("open only under their key and purpose", () => {
    const sealed = sealWith(key, "session:account", { a: 1 });
    expect(unsealWith(key, "session:account", sealed)).toEqual({ a: 1 });
    expect(unsealWith(key, "session:staff", sealed)).toBeNull();
    expect(unsealWith(deriveKey("other"), "session:account", sealed)).toBeNull();
    expect(unsealWith(key, "session:account", `${sealed}x`)).toBeNull();
    expect(unsealWith(key, "session:account", "")).toBeNull();
  });

  it("hide what they hold and differ each time", () => {
    const a = sealWith(key, "handoff", { token: "secret-token" });
    expect(Buffer.from(a, "base64url").toString("latin1")).not.toContain("secret-token");
    expect(sealWith(key, "handoff", { token: "secret-token" })).not.toBe(a);
  });

  it("bind an account session to the host it was set on", () => {
    const s = { host: "acme.admin.localhost:3470", principal: "alice", account: "acme", workspace: null, token: "t", exp: 1, refresh: "r" };
    const cookie = sealAccount(s);
    expect(openAccount(cookie, "acme.admin.localhost:3470")).toEqual(s);
    expect(openAccount(cookie, "globex.admin.localhost:3470")).toBeNull();
  });
});
