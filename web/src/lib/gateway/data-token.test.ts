import { db } from "@/test/msw/fake-db";
import { aiGatewayBaseUrl, DEFAULT_AI_GATEWAY_URL, resolveAiGatewayUrl } from "./ai-gateway";
import { dataTokenFor, dataTokenIn, forgetDataToken, namedTokenKey, RENEW_BEFORE_MS } from "./data-token";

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

  it("mints a named workspace's token with its X-Lake-Workspace header, cached apart from route tokens", async () => {
    await dataTokenIn("sales");
    await dataTokenIn("sales");
    await dataTokenFor("sales");
    expect(db.current.dataTokens).toHaveLength(2);
    const minted = db.current.requests.filter((r) => r.path === "/api/1.0/lake/data-tokens");
    expect(minted[0]?.workspace).toBe("sales");
    forgetDataToken(namedTokenKey("sales"));
    await dataTokenIn("sales");
    expect(db.current.dataTokens).toHaveLength(3);
  });
});

describe("AI gateway URL", () => {
  it("uses DataToken.ai_gateway_url, else configuration, else the dev default", async () => {
    expect(await resolveAiGatewayUrl("default")).toBe("http://ai-gateway.test");
    expect(aiGatewayBaseUrl("http://ai.example/")).toBe("http://ai.example");
    expect(aiGatewayBaseUrl(null)).toBe(DEFAULT_AI_GATEWAY_URL);
    vi.stubEnv("NEXT_PUBLIC_LAKE_AI_GATEWAY_URL", "http://configured.example");
    expect(aiGatewayBaseUrl(null)).toBe("http://configured.example");
    expect(aiGatewayBaseUrl("http://ai.example")).toBe("http://ai.example");
    vi.unstubAllEnvs();
  });
});
