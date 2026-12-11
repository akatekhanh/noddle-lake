import { db } from "@/test/msw/fake-db";
import { dataTokenFor, forgetDataToken, RENEW_BEFORE_MS } from "./data-token";

describe("data token cache", () => {
  it("shares one request between concurrent callers and reuses the token", async () => {
    const [a, b] = await Promise.all([dataTokenFor("default"), dataTokenFor("default")]);
    expect(a.token).toBe(b.token);
    await dataTokenFor("default");
    expect(db.current.dataTokens).toHaveLength(1);
  });

  it("mints a new token shortly before expiry, per workspace, and after forget", async () => {
    const first = await dataTokenFor("default");
    const late = () => first.expires_at - RENEW_BEFORE_MS + 1;
    expect((await dataTokenFor("default", late)).token).not.toBe(first.token);
    await dataTokenFor("other");
    forgetDataToken("default");
    await dataTokenFor("default");
    expect(db.current.dataTokens).toHaveLength(4);
  });
});
