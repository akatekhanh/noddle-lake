import { fetchAllPages, http, unwrap } from "../client";
import type {
  CreateFunction,
  CreateRegisteredModel,
  CreateVolume,
  ModelAlias,
  ModelVersion,
  RegisteredModel,
  UcFunction,
  Volume,
} from "../types";

// Unity Catalog objects inside a schema (phase 9): volumes, functions and
// registered models with their versions and aliases. Names are full names
// (catalog.schema.object).

export function listVolumes(catalog: string, schema: string): Promise<Volume[]> {
  return fetchAllPages(async (page_token) => {
    const data = unwrap(
      await http().GET("/2.1/unity-catalog/volumes", { params: { query: { catalog_name: catalog, schema_name: schema, page_token } } }),
    );
    return { items: data.volumes ?? [], next: data.next_page_token ?? undefined };
  });
}

export async function getVolume(fullName: string): Promise<Volume> {
  return unwrap(await http().GET("/2.1/unity-catalog/volumes/{name}", { params: { path: { name: fullName } } }));
}

export async function createVolume(body: CreateVolume): Promise<Volume> {
  return unwrap(await http().POST("/2.1/unity-catalog/volumes", { body }));
}

export async function deleteVolume(fullName: string): Promise<void> {
  unwrap(await http().DELETE("/2.1/unity-catalog/volumes/{name}", { params: { path: { name: fullName } } }));
}

export function listFunctions(catalog: string, schema: string): Promise<UcFunction[]> {
  return fetchAllPages(async (page_token) => {
    const data = unwrap(
      await http().GET("/2.1/unity-catalog/functions", { params: { query: { catalog_name: catalog, schema_name: schema, page_token } } }),
    );
    return { items: data.functions ?? [], next: data.next_page_token ?? undefined };
  });
}

export async function getFunction(fullName: string): Promise<UcFunction> {
  return unwrap(await http().GET("/2.1/unity-catalog/functions/{name}", { params: { path: { name: fullName } } }));
}

export async function createFunction(body: CreateFunction): Promise<UcFunction> {
  return unwrap(await http().POST("/2.1/unity-catalog/functions", { body }));
}

export async function deleteFunction(fullName: string): Promise<void> {
  unwrap(await http().DELETE("/2.1/unity-catalog/functions/{name}", { params: { path: { name: fullName } } }));
}

/** Models of one schema, or - with no catalog and schema - across every catalog the caller can see. */
export function listRegisteredModels(catalog?: string, schema?: string): Promise<RegisteredModel[]> {
  return fetchAllPages(async (page_token) => {
    const data = unwrap(
      await http().GET("/2.1/unity-catalog/models", { params: { query: { catalog_name: catalog, schema_name: schema, page_token } } }),
    );
    return { items: data.models ?? [], next: data.next_page_token ?? undefined };
  });
}

export async function getRegisteredModel(fullName: string): Promise<RegisteredModel> {
  return unwrap(await http().GET("/2.1/unity-catalog/models/{full_name}", { params: { path: { full_name: fullName } } }));
}

export async function createRegisteredModel(body: CreateRegisteredModel): Promise<RegisteredModel> {
  return unwrap(await http().POST("/2.1/unity-catalog/models", { body }));
}

export async function deleteRegisteredModel(fullName: string): Promise<void> {
  unwrap(await http().DELETE("/2.1/unity-catalog/models/{full_name}", { params: { path: { full_name: fullName } } }));
}

/** Versions, newest first. */
export async function listModelVersions(fullName: string): Promise<ModelVersion[]> {
  const data = unwrap(await http().GET("/2.1/unity-catalog/models/{full_name}/versions", { params: { path: { full_name: fullName } } }));
  return data.model_versions ?? [];
}

/** Needs CREATE MODEL VERSION on the model; the version starts PENDING_REGISTRATION. */
export async function createModelVersion(fullName: string, body: { source: string; comment?: string; run_id?: string }): Promise<ModelVersion> {
  return unwrap(
    await http().POST("/2.1/unity-catalog/models/{full_name}/versions", { params: { path: { full_name: fullName } }, body }),
  );
}

/** Removes an alias; its version stays. Needs MANAGE on the model. */
export async function deleteModelAlias(fullName: string, alias: string): Promise<void> {
  unwrap(await http().DELETE("/2.1/unity-catalog/models/{full_name}/aliases/{alias}", { params: { path: { full_name: fullName, alias } } }));
}

/** Points an alias at a version; an existing alias moves. Needs MANAGE on the model. */
export async function setModelAlias(fullName: string, alias: string, version: number): Promise<ModelAlias> {
  return unwrap(
    await http().PUT("/2.1/unity-catalog/models/{full_name}/aliases/{alias}", {
      params: { path: { full_name: fullName, alias } },
      body: { version_num: version },
    }),
  );
}
