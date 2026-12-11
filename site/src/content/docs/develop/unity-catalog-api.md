---
title: Unity Catalog API
description: The Unity Catalog-compatible REST surface - what is served, conformance layers, and differences from Databricks.
---

The metastore serves a subset of the open-source Unity Catalog REST API (v0.8.0) under `/api/2.1/unity-catalog`, so tools written for Unity Catalog can talk to it. Our own operations live under `/api/1.0/lake` and follow the same conventions. Every operation, with its checks and shapes, is in the generated [REST API reference](/reference/generated/rest-api/).

## Conformance layers

ADR-003 defines three:

1. **Wire compatibility** with OSS Unity Catalog v0.8.0 and the Iceberg REST catalog, accepting Databricks spellings as aliases (privilege names with underscores).
2. **Databricks privilege semantics** - inheritance, ownership, `MANAGE`, `BROWSE`, `EXTERNAL USE SCHEMA` and workspace bindings - even where the OSS server has none.
3. **Our extensions** for the Databricks surface that has no OSS spec - workspaces, bindings, groups, and later tags, policies, connections and lineage - under `/api/1.0/lake`, plus SCIM groups at `/api/2.0/preview/scim/v2`.

## What is served

| Area | Operations |
| --- | --- |
| Metastore | `getMetastoreSummary` |
| Catalogs | `listCatalogs`, `createCatalog`, `getCatalog`, `updateCatalog` |
| Bindings | `getBindings`, `updateBindings` (catalogs) |
| Schemas | `listSchemas`, `createSchema` |
| Tables | `listTables`, `getTable` (create tables through Iceberg REST) |
| Permissions | `getPermissions`, `updatePermissions` |
| Credentials | `generateTemporaryTableCredentials` |

Volumes, functions, registered models, storage credentials, external locations, staging tables, the UC Delta API, the `/iceberg-rest` alias, tags, policies, connections and lineage are listed for later phases.

## Conventions

- **Auth:** `Authorization: Bearer <platform token>`; see [Authentication](/develop/authentication/).
- **Errors:** `{"error_code": "...", "message": "..."}` with the codes in [Error codes](/reference/generated/error-codes/). Iceberg operations use the Iceberg error model and SCIM operations the SCIM one, because their clients parse those.
- **Paging:** `max_results` and `page_token`; keep paging until `next_page_token` is absent, even past an empty page.
- **Visibility:** lists show only what you may see; a securable you may not browse is `NOT_FOUND`.
- **Names:** `full_name` is `catalog.schema.table`. Catalog renames are not supported yet.

## Example

```sh
curl -s http://127.0.0.1:8480/api/2.1/unity-catalog/metastore_summary \
  -H 'Authorization: Bearer dev:alice' | jq
```

## Next steps

- [REST API reference](/reference/generated/rest-api/) - every operation.
- [Catalog model](/guides/governance/catalog-model/) - the objects behind the API.
- [Iceberg REST catalog](/develop/iceberg-rest-catalog/) - the engine-facing half.
