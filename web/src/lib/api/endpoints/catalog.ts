import { fetchAllPages, http, unwrap } from "../client";
import type { components } from "../schema";
import type {
  CatalogInfo,
  CreateCatalog,
  CreateSchema,
  SchemaInfo,
  TableInfo,
  UpdateCatalog,
  UpdateWorkspaceBindings,
  WorkspaceBindings,
} from "../types";

// Unity Catalog surface: catalogs, schemas, tables, bindings.

export function listCatalogs(): Promise<CatalogInfo[]> {
  return fetchAllPages(async (page_token) => {
    const data = unwrap(await http().GET("/2.1/unity-catalog/catalogs", { params: { query: { page_token } } }));
    return { items: data.catalogs, next: data.next_page_token };
  });
}

/** One page of listCatalogs. AC-LIST-01: a page may be empty while `next` is set. */
export async function listCatalogsPage(pageToken: string | undefined, maxResults: number): Promise<{ items: CatalogInfo[]; next?: string }> {
  const data = unwrap(
    await http().GET("/2.1/unity-catalog/catalogs", { params: { query: { page_token: pageToken, max_results: maxResults } } }),
  );
  return { items: data.catalogs, next: data.next_page_token };
}

export async function getCatalog(name: string): Promise<CatalogInfo> {
  return unwrap(await http().GET("/2.1/unity-catalog/catalogs/{name}", { params: { path: { name } } }));
}

export async function createCatalog(body: CreateCatalog): Promise<CatalogInfo> {
  return unwrap(await http().POST("/2.1/unity-catalog/catalogs", { body }));
}

export async function updateCatalog(name: string, body: UpdateCatalog): Promise<CatalogInfo> {
  return unwrap(await http().PATCH("/2.1/unity-catalog/catalogs/{name}", { params: { path: { name } }, body }));
}

/**
 * Drops a catalog (MANAGE). Without `force` a managed catalog must be empty;
 * a foreign catalog drops without it. The system catalog and a database
 * instance's catalog are refused (FAILED_PRECONDITION).
 */
export async function deleteCatalog(name: string, force = false): Promise<void> {
  unwrap(await http().DELETE("/2.1/unity-catalog/catalogs/{name}", { params: { path: { name }, query: { force } } }));
}

export async function getBindings(catalog: string): Promise<WorkspaceBindings> {
  return unwrap(
    await http().GET("/2.1/unity-catalog/bindings/{securable_type}/{securable_name}", {
      params: { path: { securable_type: "catalog", securable_name: catalog } },
    }),
  );
}

export async function updateBindings(catalog: string, body: UpdateWorkspaceBindings): Promise<WorkspaceBindings> {
  return unwrap(
    await http().PATCH("/2.1/unity-catalog/bindings/{securable_type}/{securable_name}", {
      params: { path: { securable_type: "catalog", securable_name: catalog } },
      body,
    }),
  );
}

export function listSchemas(catalog: string): Promise<SchemaInfo[]> {
  return fetchAllPages(async (page_token) => {
    const data = unwrap(
      await http().GET("/2.1/unity-catalog/schemas", { params: { query: { catalog_name: catalog, page_token } } }),
    );
    return { items: data.schemas, next: data.next_page_token };
  });
}

/** One page of listSchemas (may be empty while `next` is set). */
export async function listSchemasPage(catalog: string, pageToken: string | undefined, maxResults: number): Promise<{ items: SchemaInfo[]; next?: string }> {
  const data = unwrap(
    await http().GET("/2.1/unity-catalog/schemas", {
      params: { query: { catalog_name: catalog, page_token: pageToken, max_results: maxResults } },
    }),
  );
  return { items: data.schemas, next: data.next_page_token };
}

export async function createSchema(body: CreateSchema): Promise<SchemaInfo> {
  return unwrap(await http().POST("/2.1/unity-catalog/schemas", { body }));
}

export function listTables(catalog: string, schema: string): Promise<TableInfo[]> {
  return fetchAllPages(async (page_token) => {
    const data = unwrap(
      await http().GET("/2.1/unity-catalog/tables", {
        params: { query: { catalog_name: catalog, schema_name: schema, page_token } },
      }),
    );
    return { items: data.tables, next: data.next_page_token };
  });
}

/** One page of listTables (may be empty while `next` is set). */
export async function listTablesPage(
  catalog: string,
  schema: string,
  pageToken: string | undefined,
  maxResults: number,
): Promise<{ items: TableInfo[]; next?: string }> {
  const data = unwrap(
    await http().GET("/2.1/unity-catalog/tables", {
      params: { query: { catalog_name: catalog, schema_name: schema, page_token: pageToken, max_results: maxResults } },
    }),
  );
  return { items: data.tables, next: data.next_page_token };
}

export async function getTable(fullName: string): Promise<TableInfo> {
  return unwrap(await http().GET("/2.1/unity-catalog/tables/{full_name}", { params: { path: { full_name: fullName } } }));
}

/** Phase 14 updateTable body: the table's comment and column comments ("" clears). */
export type UpdateTable = components["schemas"]["UpdateTable"];

/** updateTable (MODIFY on the table, its owner holds it): comments in one Iceberg commit. */
export async function updateTable(fullName: string, body: UpdateTable): Promise<TableInfo> {
  return unwrap(await http().PATCH("/2.1/unity-catalog/tables/{full_name}", { params: { path: { full_name: fullName } }, body }));
}

/** One schema by catalog.schema, visible exactly when listSchemas would list it. */
export async function getSchema(fullName: string): Promise<SchemaInfo> {
  return unwrap(await http().GET("/2.1/unity-catalog/schemas/{full_name}", { params: { path: { full_name: fullName } } }));
}
