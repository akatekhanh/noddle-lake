// MSW handlers for the phase-5 tenancy API (business-spec tenancy): the
// platform's accounts, the calling account's summary, and data-plane
// registrations. The quota and
// data-plane checks of createWorkspace live here too (workspaceCreateRefusal).
import { http, HttpResponse } from "msw";
import type { Account, AccountQuotas, CreateAccount, CreatedAccount, DataPlaneRegistration, UpdateAccount } from "@/lib/api/types";
import { db } from "./fake-db";
import { caller } from "./fake-metastore";

const PLATFORM = "*/api/1.0/platform";
const LAKE = "*/api/1.0/lake";

/** The platform admin the fake platform API treats as the caller. */
export const platformCaller = { principal: "staff" };

const DEFAULT_QUOTAS: Required<AccountQuotas> = { max_workspaces: 10, workspace_creations_per_day: 5, max_running_workers: 64 };

function error(status: number, code: string, message: string) {
  return HttpResponse.json({ error_code: code, message: `${code}: ${message}` }, { status });
}

const isPlatformAdmin = () => db.current.platformAdmins.includes(platformCaller.principal);
const isAccountAdmin = () => db.current.accountAdmins.includes(caller.principal);

function quotasOf(account: Account): Required<AccountQuotas> {
  return { ...DEFAULT_QUOTAS, ...(account.quotas ?? {}) };
}

/** The calling account with usage derived from the fake workspaces. */
export function accountSummary(): Account {
  const account = db.current.account;
  const workspaces = db.current.workspaces.length;
  return { ...account, workspace_count: workspaces, usage: { workspaces, workspaces_created_last_24h: db.current.workspacesCreatedLast24h } };
}

/** Why createWorkspace is refused before it creates anything (tenancy rules), or null. */
export function workspaceCreateRefusal(body: { data_plane_id?: string }): { status: number; code: string; message: string } | null {
  const account = accountSummary();
  const quotas = quotasOf(account);
  if (account.usage!.workspaces! >= quotas.max_workspaces) {
    return { status: 429, code: "RESOURCE_EXHAUSTED", message: `the account has ${quotas.max_workspaces} workspaces, its max_workspaces quota` };
  }
  if (account.usage!.workspaces_created_last_24h! >= quotas.workspace_creations_per_day) {
    return { status: 429, code: "RESOURCE_EXHAUSTED", message: `the account created ${quotas.workspace_creations_per_day} workspaces in the last 24 hours` };
  }
  if (account.deployment_mode === "hybrid") {
    const plane = db.current.dataPlaneRegistrations.find((p) => p.id === body.data_plane_id && p.kind === "customer");
    if (!plane) return { status: 400, code: "INVALID_PARAMETER_VALUE", message: "data_plane_id must name a data plane of the account" };
  } else if (body.data_plane_id) {
    return { status: 400, code: "INVALID_PARAMETER_VALUE", message: "data_plane_id is for hybrid accounts only" };
  }
  return null;
}

export function seedAccount(extra: Partial<Account> = {}): Account {
  const account: Account = {
    id: crypto.randomUUID(),
    name: `acct-${db.current.accounts.length + 1}`,
    display_name: null,
    status: "active",
    deployment_mode: "saas",
    region: "eu-west-1",
    workspace_count: 1,
    deployment: null,
    created_at: Date.UTC(2026, 11, 2),
    suspended_at: null,
    quotas: { ...DEFAULT_QUOTAS },
    products: ["lakehouse"],
    engines: [],
    usage: { workspaces: 1, workspaces_created_last_24h: 0 },
    ...extra,
  };
  db.current.accounts.push(account);
  return account;
}

function createAccount(body: CreateAccount): CreatedAccount {
  const mode = body.deployment_mode ?? "saas";
  const account = seedAccount({
    name: body.name,
    display_name: body.display_name ?? null,
    region: body.region ?? null,
    deployment_mode: mode,
    created_at: Date.now(),
    quotas: { ...DEFAULT_QUOTAS, ...(body.quotas ?? {}) },
    products: body.products?.length ? body.products : ["lakehouse", "ai"],
    engines: body.engines ?? [],
    deployment: mode === "byoc" ? { release_channel: "stable", version: null, last_seen_at: null } : null,
  });
  return mode === "byoc" ? { ...account, deployment_token: `dt_${account.id.replaceAll("-", "")}` } : account;
}

function plane(id: string): DataPlaneRegistration | undefined {
  return db.current.dataPlaneRegistrations.find((p) => p.id === id);
}

const platformHandlers = [
  http.get(`${PLATFORM}/me`, () => HttpResponse.json({ name: platformCaller.principal, platform_admin: isPlatformAdmin() })),
  http.get(`${PLATFORM}/accounts`, ({ request }) => {
    if (!isPlatformAdmin()) return error(403, "PERMISSION_DENIED", "platform admins only");
    const status = new URL(request.url).searchParams.get("status");
    return HttpResponse.json({ accounts: db.current.accounts.filter((a) => !status || a.status === status) });
  }),
  http.post(`${PLATFORM}/accounts`, async ({ request }) => {
    if (!isPlatformAdmin()) return error(403, "PERMISSION_DENIED", "platform admins only");
    const body = (await request.json()) as CreateAccount;
    if (db.current.accounts.some((a) => a.name === body.name)) return error(409, "ALREADY_EXISTS", `account ${body.name} exists`);
    return HttpResponse.json(createAccount(body), { status: 201 });
  }),
  http.get(`${PLATFORM}/accounts/:id`, ({ params }) => {
    if (!isPlatformAdmin()) return error(403, "PERMISSION_DENIED", "platform admins only");
    const account = db.current.accounts.find((a) => a.id === params.id);
    return account ? HttpResponse.json(account) : error(404, "NOT_FOUND", "no such account");
  }),
  http.patch(`${PLATFORM}/accounts/:id`, async ({ params, request }) => {
    if (!isPlatformAdmin()) return error(403, "PERMISSION_DENIED", "platform admins only");
    const account = db.current.accounts.find((a) => a.id === params.id);
    if (!account) return error(404, "NOT_FOUND", "no such account");
    const change = (await request.json()) as UpdateAccount;
    if (change.display_name !== undefined) account.display_name = change.display_name;
    if (change.quotas) account.quotas = { ...quotasOf(account), ...change.quotas };
    if (change.engines) account.engines = change.engines;
    if (change.products) {
      if (change.products.length === 0) return error(400, "INVALID_PARAMETER_VALUE", "an account needs at least one product");
      account.products = change.products;
    }
    if (change.status && change.status !== account.status) {
      account.status = change.status;
      account.suspended_at = change.status === "suspended" ? Date.now() : null;
    }
    return HttpResponse.json(account);
  }),
];

const accountHandlers = [
  http.get(`${LAKE}/account`, () => (isAccountAdmin() ? HttpResponse.json(accountSummary()) : error(403, "PERMISSION_DENIED", "account admins only"))),
  http.get(`${LAKE}/account/data-planes/registrations`, () =>
    isAccountAdmin() ? HttpResponse.json({ data_planes: db.current.dataPlaneRegistrations }) : error(403, "PERMISSION_DENIED", "account admins only"),
  ),
  http.post(`${LAKE}/account/data-planes/registrations`, async ({ request }) => {
    if (!isAccountAdmin()) return error(403, "PERMISSION_DENIED", "account admins only");
    if (db.current.account.deployment_mode !== "hybrid") return error(400, "INVALID_PARAMETER_VALUE", "customer data planes are for hybrid accounts");
    const body = (await request.json()) as { name: string; agent_identity: string; gateway_url?: string | null; ai_gateway_url?: string | null };
    if (db.current.dataPlaneRegistrations.some((p) => p.name === body.name)) return error(409, "ALREADY_EXISTS", `data plane ${body.name} exists`);
    const created: DataPlaneRegistration = {
      id: crypto.randomUUID(),
      name: body.name,
      kind: "customer",
      gateway_url: body.gateway_url ?? null,
      ai_gateway_url: body.ai_gateway_url ?? null,
      agents: [{ identity: body.agent_identity, revoked: false, connected: false, last_heartbeat_at: null }],
    };
    db.current.dataPlaneRegistrations.push(created);
    return HttpResponse.json(created, { status: 201 });
  }),
  http.post(`${LAKE}/account/data-planes/registrations/:id/agents`, async ({ params, request }) => {
    if (!isAccountAdmin()) return error(403, "PERMISSION_DENIED", "account admins only");
    const found = plane(String(params.id));
    if (!found) return error(404, "NOT_FOUND", "no such data plane");
    const { add = [], revoke = [] } = (await request.json()) as { add?: string[]; revoke?: string[] };
    for (const identity of add) {
      if (found.agents.some((a) => a.identity === identity)) return error(409, "ALREADY_EXISTS", `agent ${identity} is registered`);
      found.agents.push({ identity, revoked: false, connected: false, last_heartbeat_at: null });
    }
    for (const identity of revoke) {
      const agent = found.agents.find((a) => a.identity === identity);
      if (agent) Object.assign(agent, { revoked: true, connected: false });
    }
    return HttpResponse.json(found);
  }),
];

export const fakeTenancyHandlers = [...platformHandlers, ...accountHandlers];
