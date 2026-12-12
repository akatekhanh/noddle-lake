// MSW handlers for the phase-9 workspace settings: assignments with direct
// and group-inherited entitlements, compute policies, secret scopes (keys on
// the metastore; values put and deleted on the fake query gateway with a data
// token, never returned) and personal access tokens (value once).
import { http, HttpResponse } from "msw";
import type { ComputePolicy, PersonalAccessToken, SecretKey, SecretScope, WorkspaceAssignment } from "@/lib/api/types";
import { db, FAKE_GATEWAY_URL } from "./fake-db";
import { identity } from "./fake-identity";
import { caller } from "./fake-metastore";
import { isWorkspaceAdmin, permissions, requestWorkspaceId } from "./fake-permissions";

const LAKE = "*/api/1.0/lake";
const GATEWAY = `${FAKE_GATEWAY_URL}/api/1.0/lake`;
const T0 = Date.UTC(2026, 11, 1);

type Assignment = { principal: string; entitlements: string[] };

export type SettingsState = {
  /** Direct assignments by workspace id. */
  assignments: Record<string, Assignment[]>;
  assignmentWrites: { principal: string; entitlements: string[] }[];
  computePolicies: ComputePolicy[];
  secretScopes: SecretScope[];
  /** Keys by scope id. */
  secrets: Record<string, SecretKey[]>;
  /** Values as received (the API never returns them), by `${scopeId}/${key}`. */
  secretValuesSent: Record<string, string>;
  tokens: (PersonalAccessToken & { value: string })[];
};

export const settings: { current: SettingsState } = { current: emptySettings() };

export function emptySettings(): SettingsState {
  return { assignments: {}, assignmentWrites: [], computePolicies: [], secretScopes: [], secrets: {}, secretValuesSent: {}, tokens: [] };
}

export function resetFakeSettings() {
  settings.current = emptySettings();
}

export function seedAssignment(workspaceId: string, principal: string, entitlements: string[]) {
  (settings.current.assignments[workspaceId] ??= []).push({ principal, entitlements });
}

export function seedToken(owner: string, comment: string): PersonalAccessToken {
  const token = { id: `tok-${settings.current.tokens.length + 1}`, owner, comment, created_at: T0, expires_at: T0 + 30 * 86_400_000, value: "hidden" };
  settings.current.tokens.push(token);
  return publicToken(token);
}

function publicToken(t: PersonalAccessToken & { value: string }): PersonalAccessToken {
  return { id: t.id, owner: t.owner, comment: t.comment, created_at: t.created_at, expires_at: t.expires_at };
}

function error(status: number, code: string, message: string) {
  return HttpResponse.json({ error_code: code, message: `${code}: ${message}` }, { status });
}

function typeOf(principal: string): WorkspaceAssignment["principal_type"] {
  if (db.current.groups.includes(principal)) return "group";
  if (identity.current.servicePrincipals.some((sp) => sp.applicationId === principal || sp.displayName === principal)) return "service_principal";
  return "user";
}

/** Direct entitlements plus those of every assigned group the principal belongs to. */
function withEffective(list: Assignment[]): WorkspaceAssignment[] {
  return list.map((a) => {
    const inherited = list
      .filter((g) => g.principal !== a.principal && db.current.groups.includes(g.principal) && db.current.groupMembers[g.principal]?.includes(a.principal))
      .flatMap((g) => g.entitlements);
    return { principal: a.principal, principal_type: typeOf(a.principal), entitlements: a.entitlements, effective_entitlements: [...new Set([...a.entitlements, ...inherited])] };
  });
}

function badDataToken(request: Request) {
  const token = request.headers.get("authorization")?.replace(/^Bearer /, "") ?? null;
  return token && db.current.dataTokens.includes(token) ? null : error(401, "UNAUTHENTICATED", "bad data token");
}

const adminOnly = (request: Request) => (isWorkspaceAdmin(requestWorkspaceId(request)) ? null : error(403, "PERMISSION_DENIED", "workspace admins only"));

export const fakeSettingsHandlers = [
  http.get(`${LAKE}/workspaces/:id/assignments`, ({ params }) => {
    if (!isWorkspaceAdmin(String(params.id))) return error(403, "PERMISSION_DENIED", "workspace admins only");
    return HttpResponse.json({ assignments: withEffective(settings.current.assignments[String(params.id)] ?? []) });
  }),
  http.put(`${LAKE}/workspaces/:id/assignments/:principal`, async ({ params, request }) => {
    const id = String(params.id);
    if (!isWorkspaceAdmin(id)) return error(403, "PERMISSION_DENIED", "workspace admins only");
    const { entitlements } = (await request.json()) as { entitlements: string[] };
    if (entitlements.length === 0) return error(400, "INVALID_PARAMETER_VALUE", "at least one entitlement");
    const principal = String(params.principal);
    settings.current.assignmentWrites.push({ principal, entitlements });
    const list = (settings.current.assignments[id] ??= []);
    const existing = list.find((a) => a.principal === principal);
    if (existing) existing.entitlements = entitlements;
    else list.push({ principal, entitlements });
    return HttpResponse.json(withEffective(list).find((a) => a.principal === principal));
  }),
  http.delete(`${LAKE}/workspaces/:id/assignments/:principal`, ({ params }) => {
    const id = String(params.id);
    settings.current.assignments[id] = (settings.current.assignments[id] ?? []).filter((a) => a.principal !== params.principal);
    return new HttpResponse(null, { status: 204 });
  }),
  http.get(`${LAKE}/compute-policies`, () => HttpResponse.json({ items: settings.current.computePolicies })),
  http.post(`${LAKE}/compute-policies`, async ({ request }) => {
    const refused = adminOnly(request);
    if (refused) return refused;
    const policy = { ...((await request.json()) as ComputePolicy), id: crypto.randomUUID() };
    settings.current.computePolicies.push(policy);
    return HttpResponse.json(policy, { status: 201 });
  }),
  http.patch(`${LAKE}/compute-policies/:id`, async ({ params, request }) => {
    const refused = adminOnly(request);
    if (refused) return refused;
    const index = settings.current.computePolicies.findIndex((p) => p.id === params.id);
    if (index < 0) return error(404, "NOT_FOUND", "no such compute policy");
    const policy = { ...((await request.json()) as ComputePolicy), id: String(params.id) };
    settings.current.computePolicies[index] = policy;
    return HttpResponse.json(policy);
  }),
  http.delete(`${LAKE}/compute-policies/:id`, ({ params, request }) => {
    const refused = adminOnly(request);
    if (refused) return refused;
    settings.current.computePolicies = settings.current.computePolicies.filter((p) => p.id !== params.id);
    return new HttpResponse(null, { status: 204 });
  }),
  http.get(`${LAKE}/secret-scopes`, () => HttpResponse.json({ items: settings.current.secretScopes })),
  http.post(`${LAKE}/secret-scopes`, async ({ request }) => {
    const { name } = (await request.json()) as { name: string };
    if (settings.current.secretScopes.some((s) => s.name === name)) return error(409, "ALREADY_EXISTS", `scope ${name} exists`);
    const scope = { id: crypto.randomUUID(), name, created_by: caller.principal };
    settings.current.secretScopes.push(scope);
    permissions.current.direct[`secret-scopes/${scope.id}`] = [{ principal: caller.principal, level: "MANAGE" }];
    return HttpResponse.json(scope, { status: 201 });
  }),
  http.delete(`${LAKE}/secret-scopes/:id`, ({ params }) => {
    settings.current.secretScopes = settings.current.secretScopes.filter((s) => s.id !== params.id);
    return new HttpResponse(null, { status: 204 });
  }),
  http.get(`${LAKE}/secret-scopes/:id/secrets`, ({ params }) => HttpResponse.json({ secrets: settings.current.secrets[String(params.id)] ?? [] })),
  // putSecret / deleteSecret: served by the data plane's query gateway (x-served-by query_gateway).
  http.put(`${GATEWAY}/secret-scopes/:id/secrets`, async ({ params, request }) => {
    const refused = badDataToken(request);
    if (refused) return refused;
    const id = String(params.id);
    const { key, value } = (await request.json()) as { key: string; value: string };
    settings.current.secretValuesSent[`${id}/${key}`] = value;
    const list = (settings.current.secrets[id] ??= []).filter((s) => s.key !== key);
    list.push({ key, updated_at: T0 + list.length + 1 });
    settings.current.secrets[id] = list;
    return new HttpResponse(null, { status: 204 });
  }),
  http.delete(`${GATEWAY}/secret-scopes/:id/secrets/:key`, ({ params, request }) => {
    const refused = badDataToken(request);
    if (refused) return refused;
    const id = String(params.id);
    const list = settings.current.secrets[id] ?? [];
    if (!list.some((s) => s.key === params.key)) return error(404, "RESOURCE_DOES_NOT_EXIST", `secret ${String(params.key)} not found`);
    settings.current.secrets[id] = list.filter((s) => s.key !== params.key);
    delete settings.current.secretValuesSent[`${id}/${String(params.key)}`];
    return new HttpResponse(null, { status: 204 });
  }),
  http.get(`${LAKE}/tokens`, ({ request }) => {
    const all = isWorkspaceAdmin(requestWorkspaceId(request));
    return HttpResponse.json({ tokens: settings.current.tokens.filter((t) => all || t.owner === caller.principal).map(publicToken) });
  }),
  http.post(`${LAKE}/tokens`, async ({ request }) => {
    const body = (await request.json()) as { comment?: string; lifetime_seconds?: number };
    const value = `nlt_${crypto.randomUUID().replaceAll("-", "")}`;
    const created = T0 + settings.current.tokens.length;
    const token = {
      id: `tok-${settings.current.tokens.length + 1}`,
      owner: caller.principal,
      comment: body.comment ?? null,
      created_at: created,
      expires_at: body.lifetime_seconds ? created + body.lifetime_seconds * 1000 : null,
      value,
    };
    settings.current.tokens.push(token);
    return HttpResponse.json({ ...publicToken(token), token_value: value });
  }),
  http.delete(`${LAKE}/tokens/:id`, ({ params }) => {
    settings.current.tokens = settings.current.tokens.filter((t) => t.id !== params.id);
    return new HttpResponse(null, { status: 204 });
  }),
];
