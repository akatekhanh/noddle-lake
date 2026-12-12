// MSW handlers for the phase-9 identities: SCIM users and service
// principals, service-principal OAuth secrets (value returned once, then
// only a hash suffix), and rule sets with etag read-modify-write.
import { http, HttpResponse } from "msw";
import type { RuleSet, ScimPatchOp, ScimServicePrincipal, ScimUser, ServicePrincipalSecret } from "@/lib/api/types";
import { db } from "./fake-db";
import { caller } from "./fake-metastore";

const SCIM = "*/api/2.0/preview/scim/v2";
const LAKE = "*/api/1.0/lake";
const T0 = Date.UTC(2026, 11, 1);
const DAY = 86_400_000;

export type IdentityState = {
  users: ScimUser[];
  servicePrincipals: ScimServicePrincipal[];
  /** Secrets by service principal id; `value` is what the create response carried. */
  secrets: Record<string, (ServicePrincipalSecret & { value: string })[]>;
  /** Rule sets by name; absent = empty rule set with etag "e0". */
  ruleSets: Record<string, RuleSet>;
  /** Rule-set PUT bodies, in order. */
  ruleSetWrites: RuleSet[];
  /** Names of groups that hold account_admin (the group fake in fake-account.ts reads it). */
  accountAdminGroups: string[];
  /** SCIM PATCH bodies on Users, ServicePrincipals and Groups, in order (`resource` is e.g. "Users/u-1"). */
  scimPatches: { resource: string; body: ScimPatchOp }[];
};

export const identity: { current: IdentityState } = { current: emptyIdentity() };

export function emptyIdentity(): IdentityState {
  return { users: [], servicePrincipals: [], secrets: {}, ruleSets: {}, ruleSetWrites: [], accountAdminGroups: [], scimPatches: [] };
}

export function resetFakeIdentity() {
  identity.current = emptyIdentity();
}

let counter = 0;
function nextId(prefix: string): string {
  counter += 1;
  return `${prefix}-${counter}`;
}

export function seedUser(userName: string, extra: Partial<ScimUser> = {}): ScimUser {
  const user: ScimUser = { id: nextId("u"), userName, displayName: userName, active: true, groups: [], ...extra };
  identity.current.users.push(user);
  return user;
}

export function seedServicePrincipal(displayName: string, extra: Partial<ScimServicePrincipal> = {}): ScimServicePrincipal {
  const sp: ScimServicePrincipal = { id: nextId("sp"), applicationId: crypto.randomUUID(), displayName, active: true, groups: [], ...extra };
  identity.current.servicePrincipals.push(sp);
  return sp;
}

/** Simulates another writer: changes the rule set and its etag behind the console's back. */
export function changeRuleSetElsewhere(name: string, grantRules: RuleSet["grant_rules"]) {
  const current = ruleSetOf(name);
  identity.current.ruleSets[name] = { name, etag: `${current.etag}x`, grant_rules: grantRules };
}

function ruleSetOf(name: string): RuleSet {
  return identity.current.ruleSets[name] ?? { name, etag: "e0", grant_rules: [] };
}

const isAdmin = () => db.current.accountAdmins.includes(caller.principal);

function scimError(status: number, detail: string) {
  return HttpResponse.json({ schemas: ["urn:ietf:params:scim:api:messages:2.0:Error"], status: String(status), detail }, { status });
}

function error(status: number, code: string, message: string) {
  return HttpResponse.json({ error_code: code, message: `${code}: ${message}` }, { status });
}

/** Reads `active` from a SCIM PatchOp. */
function activeFrom(body: ScimPatchOp): boolean | undefined {
  const op = body.Operations.find((o) => o.path === "active");
  return typeof op?.value === "boolean" ? op.value : undefined;
}

const ADMIN_ROLE = [{ value: "account_admin" as const }];

/** Reads a roles change from a SCIM PatchOp: true gives account_admin, false removes it, undefined leaves it. */
export function accountAdminFrom(body: ScimPatchOp): boolean | undefined {
  const op = body.Operations.find((o) => o.path === "roles");
  if (!op || !Array.isArray(op.value) || !op.value.some((role) => (role as { value?: unknown }).value === "account_admin")) return undefined;
  const kind = op.op.toLowerCase();
  return kind === "add" ? true : kind === "remove" ? false : undefined;
}

const holdsRole = (identity: { roles?: { value?: string }[] }) => identity.roles?.some((r) => r.value === "account_admin") ?? false;

/** Direct account_admin holders across users, service principals and groups. */
function accountAdminCount(): number {
  const { users, servicePrincipals, accountAdminGroups } = identity.current;
  return users.filter(holdsRole).length + servicePrincipals.filter(holdsRole).length + accountAdminGroups.length;
}

/** Records a SCIM PATCH; refuses non-admins and removing the last account admin, as the API does. */
export function checkScimPatch(resource: string, body: ScimPatchOp, holdsNow: boolean): Response | null {
  identity.current.scimPatches.push({ resource, body });
  const admin = accountAdminFrom(body);
  if (admin === false && holdsNow && accountAdminCount() <= 1) {
    return scimError(400, "FAILED_PRECONDITION: the account must keep at least one account admin");
  }
  return null;
}

/** Applies a roles change to a user or service principal. */
function applyRoles(identity: { roles?: { value?: "account_admin" }[] }, body: ScimPatchOp) {
  const admin = accountAdminFrom(body);
  if (admin !== undefined) identity.roles = admin ? ADMIN_ROLE : [];
}

/** A stored secret as the list returns it: never the value. */
function publicSecret(s: ServicePrincipalSecret & { value: string }): ServicePrincipalSecret {
  return { id: s.id, status: s.status, create_time: s.create_time, expire_time: s.expire_time, secret_hash: s.secret_hash };
}

function scimList<T>(items: T[]) {
  return HttpResponse.json({ totalResults: items.length, Resources: items });
}

export const fakeIdentityHandlers = [
  http.get(`${SCIM}/Users`, () => scimList(identity.current.users)),
  http.post(`${SCIM}/Users`, async ({ request }) => {
    if (!isAdmin()) return scimError(403, "account admins only");
    const body = (await request.json()) as ScimUser;
    if (identity.current.users.some((u) => u.userName === body.userName)) return scimError(409, `user ${body.userName} exists`);
    return HttpResponse.json(seedUser(body.userName ?? "", { displayName: body.displayName }), { status: 201 });
  }),
  http.patch(`${SCIM}/Users/:id`, async ({ params, request }) => {
    if (!isAdmin()) return scimError(403, "account admins only");
    const user = identity.current.users.find((u) => u.id === params.id);
    if (!user) return scimError(404, "no such user");
    const body = (await request.json()) as ScimPatchOp;
    const refused = checkScimPatch(`Users/${String(params.id)}`, body, holdsRole(user));
    if (refused) return refused;
    const active = activeFrom(body);
    if (active !== undefined) user.active = active;
    applyRoles(user, body);
    return HttpResponse.json(user);
  }),
  http.get(`${SCIM}/ServicePrincipals`, () => scimList(identity.current.servicePrincipals)),
  http.post(`${SCIM}/ServicePrincipals`, async ({ request }) => {
    if (!isAdmin()) return scimError(403, "account admins only");
    const body = (await request.json()) as ScimServicePrincipal;
    return HttpResponse.json(seedServicePrincipal(body.displayName ?? ""), { status: 201 });
  }),
  http.get(`${SCIM}/ServicePrincipals/:id`, ({ params }) => {
    const sp = identity.current.servicePrincipals.find((s) => s.id === params.id);
    return sp ? HttpResponse.json(sp) : scimError(404, "no such service principal");
  }),
  http.patch(`${SCIM}/ServicePrincipals/:id`, async ({ params, request }) => {
    if (!isAdmin()) return scimError(403, "account admins only");
    const sp = identity.current.servicePrincipals.find((s) => s.id === params.id);
    if (!sp) return scimError(404, "no such service principal");
    const body = (await request.json()) as ScimPatchOp;
    const refused = checkScimPatch(`ServicePrincipals/${String(params.id)}`, body, holdsRole(sp));
    if (refused) return refused;
    const active = activeFrom(body);
    if (active !== undefined) sp.active = active;
    applyRoles(sp, body);
    return HttpResponse.json(sp);
  }),
  http.get(`${LAKE}/service-principals/:id/secrets`, ({ params }) => {
    const list = identity.current.secrets[String(params.id)] ?? [];
    // Never the value: only id, status, times and the hash suffix.
    return HttpResponse.json({ secrets: list.map(publicSecret) });
  }),
  http.post(`${LAKE}/service-principals/:id/secrets`, ({ params }) => {
    const id = String(params.id);
    if (!identity.current.servicePrincipals.some((s) => s.id === id)) return error(404, "NOT_FOUND", "no such service principal");
    const value = `nls_${crypto.randomUUID().replaceAll("-", "")}`;
    const list = (identity.current.secrets[id] ??= []);
    const created = T0 + list.length;
    const secret = { id: nextId("secret"), status: "ACTIVE" as const, create_time: created, expire_time: created + 730 * DAY, secret_hash: value.slice(-4), value };
    list.push(secret);
    return HttpResponse.json({ ...publicSecret(secret), secret: value });
  }),
  http.delete(`${LAKE}/service-principals/:id/secrets/:secretId`, ({ params }) => {
    const id = String(params.id);
    identity.current.secrets[id] = (identity.current.secrets[id] ?? []).filter((s) => s.id !== params.secretId);
    return new HttpResponse(null, { status: 204 });
  }),
  http.get(`${LAKE}/access-control/rule-sets`, ({ request }) => {
    const name = new URL(request.url).searchParams.get("name") ?? "";
    return HttpResponse.json(ruleSetOf(name));
  }),
  http.put(`${LAKE}/access-control/rule-sets`, async ({ request }) => {
    const body = (await request.json()) as RuleSet;
    identity.current.ruleSetWrites.push(body);
    const current = ruleSetOf(body.name);
    if (body.etag !== current.etag) return error(409, "ALREADY_EXISTS", "the rule set changed since it was read; read it again");
    const next = { name: body.name, etag: `${current.etag}1`, grant_rules: body.grant_rules };
    identity.current.ruleSets[body.name] = next;
    return HttpResponse.json(next);
  }),
];
