// MSW handlers for the phase-9 Unity Catalog objects: volumes, functions,
// registered models (versions, aliases) and the metastore-level external
// data securables. Owners are the caller; grants on them go through the fake
// metastore's permissions handlers (keyed by the API path type). Secret
// fields are accepted and dropped, never returned (recorded in `secretsSent`
// so tests can prove they were sent). Connections refuse secret options, as
// the metastore does; their secrets go to the fake query gateway
// (putConnectionSecrets) with a data token.
import { http, HttpResponse } from "msw";
import type {
  Connection,
  ExternalLocation,
  ModelVersion,
  RegisteredModel,
  ServiceCredential,
  StorageCredential,
  UcFunction,
  Volume,
} from "@/lib/api/types";
import { db, FAKE_GATEWAY_URL } from "./fake-db";
import { caller } from "./fake-metastore";

const UC = "*/api/2.1/unity-catalog";
const T0 = Date.UTC(2026, 11, 1);

export type UcObjectsState = {
  volumes: Volume[];
  functions: UcFunction[];
  models: RegisteredModel[];
  versions: Record<string, ModelVersion[]>;
  storageCredentials: StorageCredential[];
  externalLocations: ExternalLocation[];
  connections: Connection[];
  serviceCredentials: ServiceCredential[];
  /** Secret fields as received, by `${kind}:${name}` (never returned by any handler). */
  secretsSent: Record<string, Record<string, string>>;
  /** Request bodies of every create call, in order. */
  creates: { kind: string; body: Record<string, unknown> }[];
  /** putConnectionSecrets calls: the connection and the data token sent. */
  connectionSecretPuts: { name: string; token: string | null }[];
  /** When set, putConnectionSecrets answers this error. */
  connectionSecretFailure: { status: number; code: string; message: string } | null;
};

export const ucObjects: { current: UcObjectsState } = { current: emptyUcObjects() };

export function emptyUcObjects(): UcObjectsState {
  return {
    volumes: [],
    functions: [],
    models: [],
    versions: {},
    storageCredentials: [],
    externalLocations: [],
    connections: [],
    serviceCredentials: [],
    secretsSent: {},
    creates: [],
    connectionSecretPuts: [],
    connectionSecretFailure: null,
  };
}

export function resetFakeUcObjects() {
  ucObjects.current = emptyUcObjects();
}

/** Like the metastore: an option whose name contains one of these is a secret and refused. */
const SECRET_OPTION_PARTS = ["password", "api_key", "secret", "token", "client_secret", "private_key", "secret_access_key"];
const isSecretOption = (key: string) => SECRET_OPTION_PARTS.some((part) => key.toLowerCase().includes(part));

function error(status: number, code: string, message: string) {
  return HttpResponse.json({ error_code: code, message: `${code}: ${message}` }, { status });
}

function base(name: string, full: string, extra: { comment?: string | null } = {}) {
  return { name, full_name: full, owner: caller.principal, comment: extra.comment ?? null, created_at: T0, created_by: caller.principal, updated_at: null };
}

/** Seeds a volume, function or model in a schema (tests). */
export function seedVolume(catalog: string, schema: string, name: string, extra: Partial<Volume> = {}): Volume {
  const volume: Volume = {
    ...base(name, `${catalog}.${schema}.${name}`),
    catalog_name: catalog,
    schema_name: schema,
    volume_type: "MANAGED",
    storage_location: `s3://lake/${catalog}/${schema}/volumes/${name}`,
    ...extra,
  };
  ucObjects.current.volumes.push(volume);
  return volume;
}

export function seedModel(catalog: string, schema: string, name: string, versions: Partial<ModelVersion>[] = [], extra: Partial<RegisteredModel> = {}) {
  const full = `${catalog}.${schema}.${name}`;
  const model: RegisteredModel = { ...base(name, full), catalog_name: catalog, schema_name: schema, storage_location: `s3://lake/models/${name}`, aliases: [], ...extra };
  ucObjects.current.models.push(model);
  ucObjects.current.versions[full] = versions.map((v, i) => ({
    model_name: full,
    version: i + 1,
    status: "READY",
    source: `s3://lake/models/${name}/v${i + 1}`,
    created_at: T0 + i,
    created_by: caller.principal,
    ...v,
  }));
  return model;
}

/** business-spec type of a grant path type (credential is storage or service). */
export function specTypeOf(pathType: string, fullName: string): string {
  if (pathType !== "credential") return pathType;
  return ucObjects.current.serviceCredentials.some((c) => c.name === fullName) ? "service_credential" : "storage_credential";
}

/** Owner of a phase-9 securable by grant path type, or undefined. */
export function ucOwner(pathType: string, fullName: string): string | undefined {
  const s = ucObjects.current;
  const lists: Record<string, { full_name?: string; name?: string; owner?: string }[]> = {
    volume: s.volumes,
    function: s.functions,
    registered_model: s.models,
    credential: [...s.storageCredentials, ...s.serviceCredentials],
    external_location: s.externalLocations,
    connection: s.connections,
  };
  return lists[pathType]?.find((o) => (o.full_name ?? o.name) === fullName)?.owner;
}

type SchemaObject = { full_name?: string; catalog_name?: string; schema_name?: string };

function schemaHandlers<T extends SchemaObject>(path: string, listKey: string, items: () => T[], build: (body: Record<string, unknown>) => T | Response) {
  return [
    http.get(`${UC}/${path}`, ({ request }) => {
      const query = new URL(request.url).searchParams;
      // Without catalog_name and schema_name (listRegisteredModels): every catalog.
      const catalog = query.get("catalog_name");
      const schema = query.get("schema_name");
      const rows = items().filter((o) => (catalog === null || o.catalog_name === catalog) && (schema === null || o.schema_name === schema));
      return HttpResponse.json({ [listKey]: rows });
    }),
    http.post(`${UC}/${path}`, async ({ request }) => {
      const body = (await request.json()) as Record<string, unknown>;
      ucObjects.current.creates.push({ kind: path, body });
      const full = `${String(body.catalog_name)}.${String(body.schema_name)}.${String(body.name)}`;
      if (items().some((o) => o.full_name === full)) return error(409, "ALREADY_EXISTS", `${full} exists`);
      const built = build(body);
      if (built instanceof Response) return built;
      items().push(built);
      return HttpResponse.json(built);
    }),
    http.get(`${UC}/${path}/:name`, ({ params }) => {
      const found = items().find((o) => o.full_name === params.name);
      return found ? HttpResponse.json(found) : error(404, "NOT_FOUND", `no such ${path.replace(/s$/, "")}`);
    }),
    http.delete(`${UC}/${path}/:name`, ({ params }) => {
      const list = items();
      const index = list.findIndex((o) => o.full_name === params.name);
      if (index < 0) return error(404, "NOT_FOUND", "not found");
      list.splice(index, 1);
      return HttpResponse.json({});
    }),
  ];
}

type Named = { name?: string };

function metastoreHandlers<T extends Named>(path: string, listKey: string, kind: string, items: () => T[], build: (body: Record<string, unknown>) => T | Response) {
  return [
    http.get(`${UC}/${path}`, () => HttpResponse.json({ [listKey]: items() })),
    http.post(`${UC}/${path}`, async ({ request }) => {
      const body = (await request.json()) as Record<string, unknown>;
      ucObjects.current.creates.push({ kind, body });
      if (items().some((o) => o.name === body.name)) return error(409, "ALREADY_EXISTS", `${String(body.name)} exists`);
      const built = build(body);
      if (built instanceof Response) return built;
      items().push(built);
      return HttpResponse.json(built);
    }),
    http.get(`${UC}/${path}/:name`, ({ params }) => {
      const found = items().find((o) => o.name === params.name);
      return found ? HttpResponse.json(found) : error(404, "NOT_FOUND", `no such ${kind}`);
    }),
    http.delete(`${UC}/${path}/:name`, ({ params }) => {
      const list = items();
      const index = list.findIndex((o) => o.name === params.name);
      if (index < 0) return error(404, "NOT_FOUND", "not found");
      list.splice(index, 1);
      return HttpResponse.json({});
    }),
  ];
}

function keepSecrets(kind: string, name: string, secrets: Record<string, string>) {
  if (Object.keys(secrets).length > 0) ucObjects.current.secretsSent[`${kind}:${name}`] = secrets;
}

const s = () => ucObjects.current;

export const fakeUcObjectHandlers = [
  ...schemaHandlers("volumes", "volumes", () => s().volumes, (body) => {
    const name = String(body.name);
    const external = body.volume_type === "EXTERNAL";
    if (external && !body.storage_location) return error(400, "INVALID_PARAMETER_VALUE", "an external volume needs storage_location");
    return {
      ...base(name, `${String(body.catalog_name)}.${String(body.schema_name)}.${name}`, { comment: (body.comment as string) ?? null }),
      catalog_name: String(body.catalog_name),
      schema_name: String(body.schema_name),
      volume_type: external ? ("EXTERNAL" as const) : ("MANAGED" as const),
      storage_location: external ? String(body.storage_location) : `s3://lake/${String(body.catalog_name)}/${String(body.schema_name)}/volumes/${name}`,
    };
  }),
  ...schemaHandlers("functions", "functions", () => s().functions, (body) => ({
    ...base(String(body.name), `${String(body.catalog_name)}.${String(body.schema_name)}.${String(body.name)}`, { comment: (body.comment as string) ?? null }),
    catalog_name: String(body.catalog_name),
    schema_name: String(body.schema_name),
    input_params: (body.input_params as UcFunction["input_params"]) ?? [],
    data_type: String(body.data_type),
    routine_body: "SQL" as const,
    routine_definition: String(body.routine_definition),
  })),
  http.get(`${UC}/models/:fullName/versions`, ({ params }) =>
    HttpResponse.json({ model_versions: [...(s().versions[String(params.fullName)] ?? [])].sort((a, b) => b.version - a.version) }),
  ),
  http.post(`${UC}/models/:fullName/versions`, async ({ params, request }) => {
    const full = String(params.fullName);
    const body = (await request.json()) as { source: string; comment?: string };
    if (!s().models.some((m) => m.full_name === full)) return error(404, "NOT_FOUND", "no such model");
    const list = (s().versions[full] ??= []);
    const version: ModelVersion = {
      model_name: full,
      version: list.length + 1,
      status: "PENDING_REGISTRATION",
      source: body.source,
      comment: body.comment ?? null,
      created_at: T0 + list.length + 1,
      created_by: caller.principal,
    };
    list.push(version);
    return HttpResponse.json(version);
  }),
  http.put(`${UC}/models/:fullName/aliases/:alias`, async ({ params, request }) => {
    const model = s().models.find((m) => m.full_name === params.fullName);
    if (!model) return error(404, "NOT_FOUND", "no such model");
    const { version_num } = (await request.json()) as { version_num: number };
    if (!(s().versions[model.full_name ?? ""] ?? []).some((v) => v.version === version_num)) {
      return error(400, "INVALID_PARAMETER_VALUE", `no version ${version_num}`);
    }
    const alias = String(params.alias);
    model.aliases = [...(model.aliases ?? []).filter((a) => a.alias_name !== alias), { alias_name: alias, version_num }];
    return HttpResponse.json({ alias_name: alias, version_num });
  }),
  http.delete(`${UC}/models/:fullName/aliases/:alias`, ({ params }) => {
    const model = s().models.find((m) => m.full_name === params.fullName);
    if (!model) return error(404, "NOT_FOUND", "no such model");
    if (!(model.aliases ?? []).some((a) => a.alias_name === params.alias)) return error(404, "NOT_FOUND", `no alias ${String(params.alias)}`);
    model.aliases = (model.aliases ?? []).filter((a) => a.alias_name !== params.alias);
    return HttpResponse.json({});
  }),
  ...schemaHandlers("models", "models", () => s().models, (body) => {
    const name = String(body.name);
    return {
      ...base(name, `${String(body.catalog_name)}.${String(body.schema_name)}.${name}`, { comment: (body.comment as string) ?? null }),
      catalog_name: String(body.catalog_name),
      schema_name: String(body.schema_name),
      storage_location: `s3://lake/models/${name}`,
      aliases: [],
    };
  }),
  ...metastoreHandlers("storage-credentials", "storage_credentials", "storage_credential", () => s().storageCredentials, (body) => {
    const name = String(body.name);
    keepSecrets("storage_credential", name, {
      ...(body.access_key_id ? { access_key_id: String(body.access_key_id) } : {}),
      ...(body.secret_access_key ? { secret_access_key: String(body.secret_access_key) } : {}),
    });
    return {
      ...base(name, name, { comment: (body.comment as string) ?? null }),
      kind: body.kind as StorageCredential["kind"],
      role_arn: (body.role_arn as string) ?? null,
      read_only: Boolean(body.read_only),
      used_for_managed_storage: false,
    };
  }),
  ...metastoreHandlers("external-locations", "external_locations", "external_location", () => s().externalLocations, (body) => {
    if (!s().storageCredentials.some((c) => c.name === body.credential_name)) return error(404, "NOT_FOUND", "no such storage credential");
    const name = String(body.name);
    return { ...base(name, name, { comment: (body.comment as string) ?? null }), url: String(body.url), credential_name: String(body.credential_name), read_only: Boolean(body.read_only) };
  }),
  ...metastoreHandlers("connections", "connections", "connection", () => s().connections, (body) => {
    const name = String(body.name);
    const options = (body.options ?? {}) as Record<string, string>;
    const secret = Object.keys(options).find(isSecretOption);
    if (secret) return error(400, "INVALID_PARAMETER_VALUE", `option ${secret} is a secret: send it with putConnectionSecrets`);
    return {
      ...base(name, name, { comment: (body.comment as string) ?? null }),
      connection_type: body.connection_type as Connection["connection_type"],
      options,
    };
  }),
  http.patch(`${UC}/connections/:name`, async ({ params, request }) => {
    const connection = s().connections.find((c) => c.name === params.name);
    if (!connection) return error(404, "NOT_FOUND", "no such connection");
    const body = (await request.json()) as { options?: Record<string, string>; comment?: string; owner?: string; new_name?: string };
    const secret = Object.keys(body.options ?? {}).find(isSecretOption);
    if (secret) return error(400, "INVALID_PARAMETER_VALUE", `option ${secret} is a secret: send it with putConnectionSecrets`);
    if (body.options) connection.options = body.options;
    if (body.comment !== undefined) connection.comment = body.comment || null;
    if (body.owner) connection.owner = body.owner;
    if (body.new_name) connection.name = connection.full_name = body.new_name;
    connection.updated_at = T0 + 1;
    return HttpResponse.json(connection);
  }),
  // putConnectionSecrets: the data plane's query gateway, with a data token (x-served-by query_gateway).
  http.put(`${FAKE_GATEWAY_URL}/api/1.0/lake/connections/:name/secret-options`, async ({ params, request }) => {
    const token = request.headers.get("authorization")?.replace(/^Bearer /, "") ?? null;
    s().connectionSecretPuts.push({ name: String(params.name), token });
    if (!token || !db.current.dataTokens.includes(token)) return error(401, "UNAUTHENTICATED", "bad data token");
    const failure = s().connectionSecretFailure;
    if (failure) return error(failure.status, failure.code, failure.message);
    if (!s().connections.some((c) => c.name === params.name)) return error(404, "NOT_FOUND", "no such connection");
    const { options } = (await request.json()) as { options: Record<string, string> };
    ucObjects.current.secretsSent[`connection:${String(params.name)}`] = options;
    return new HttpResponse(null, { status: 204 });
  }),
  ...metastoreHandlers("credentials", "credentials", "service_credential", () => s().serviceCredentials, (body) => {
    const name = String(body.name);
    return { ...base(name, name, { comment: (body.comment as string) ?? null }), purpose: "SERVICE" as const, role_arn: String(body.role_arn) };
  }),
];
