import { http, HttpResponse } from "msw";
import { server } from "@/test/msw/server";
import { readStates } from "./proxy-sessions";
import { ACCOUNT_COOKIE, sealAccount } from "./sso-session";
import { needsRefresh, refreshAccount } from "./sso-tokens";

// Refreshing an identity-provider session against a fake Keycloak and metastore.
const ISSUER = "http://idp.test/realms/accounts";

function idp(answer: "ok" | "refused") {
  const seen: string[] = [];
  server.use(
    http.get(`${ISSUER}/.well-known/openid-configuration`, () =>
      HttpResponse.json({ authorization_endpoint: `${ISSUER}/auth`, token_endpoint: `${ISSUER}/token`, end_session_endpoint: `${ISSUER}/logout` }),
    ),
    http.post(`${ISSUER}/token`, async ({ request }) => {
      const f = new URLSearchParams(await request.text());
      seen.push(`${f.get("grant_type")} ${f.get("refresh_token")} ${f.get("client_id")}`);
      return answer === "ok" ? HttpResponse.json({ id_token: "id-2", refresh_token: "refresh-2" }) : HttpResponse.json({ error: "invalid_grant" }, { status: 400 });
    }),
    http.post("*/api/1.0/unity-control/auth/tokens", async ({ request }) => {
      const f = new URLSearchParams(await request.text());
      seen.push(`exchange ${f.get("subject_token")} ${f.get("account")} ${f.get("workspace") ?? "-"}`);
      return HttpResponse.json({ access_token: "eyJ.new.sig", expires_in: 1800 });
    }),
  );
  return seen;
}

const session = (exp: number) => ({ host: "localhost:3470", principal: "alice", account: "acme", workspace: "sales", token: "eyJ.old.sig", exp, refresh: "refresh-1" });

describe("identity-provider sessions over time", () => {
  beforeEach(() => {
    vi.stubEnv("LAKE_AUTH_OIDC_ISSUER", ISSUER);
    vi.stubEnv("LAKE_WEB_OIDC_CLIENT_SECRET", "test-secret");
  });
  afterEach(() => vi.unstubAllEnvs());

  it("refreshes two minutes before the platform token expires", () => {
    expect(needsRefresh(session(Date.now() + 60_000))).toBe(true);
    expect(needsRefresh(session(Date.now() + 600_000))).toBe(false);
  });

  it("gets a new ID token, exchanges it for the same account and workspace, and keeps the new refresh token", async () => {
    const seen = idp("ok");
    const next = await refreshAccount(session(Date.now() + 1000));
    expect(next).toMatchObject({ token: "eyJ.new.sig", refresh: "refresh-2", account: "acme", workspace: "sales" });
    expect(seen).toEqual(["refresh_token refresh-1 lake-console", "exchange id-2 acme sales"]);
  });

  it("ends the session when the identity provider no longer renews it", async () => {
    idp("refused");
    const cookies = new Map([[ACCOUNT_COOKIE, { value: sealAccount(session(Date.now() + 1000)) }]]);
    const { states, updates } = await readStates(cookies, "localhost:3470");
    expect(states.account).toBeNull();
    expect(updates).toEqual([{ kind: "account", session: null }]);
  });

  it("leaves a session with time left alone", async () => {
    const cookies = new Map([[ACCOUNT_COOKIE, { value: sealAccount(session(Date.now() + 600_000)) }]]);
    const { states, updates } = await readStates(cookies, "localhost:3470");
    expect(states.account?.token).toBe("eyJ.old.sig");
    expect(updates).toEqual([]);
  });
});
