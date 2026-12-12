---
title: Volumes, functions and models
description: The schema-level securables besides tables - volumes for files, SQL functions and registered models with versions and aliases - and how to grant on them.
---

A schema holds four kinds of objects: tables, volumes, functions and registered models. Each is a securable with a three-level name (`catalog.schema.name`), an owner and grants, and each has its own namespace, so a table and a volume may share a name.

:::note[Status]
Tables are served today. Volumes, functions and registered models are specified in the contract (phase 9) and built in the web console; the server answers them once the phase-9 backend ships.
:::

## Volumes

A volume governs files rather than rows: landing files, model artifacts, exports.

- A **managed** volume lives under the schema's storage root; dropping it deletes its files.
- An **external** volume points at a path inside an [external location](/guides/governance/storage-credentials/); dropping it leaves the files in place.

`READ VOLUME` reads files and `WRITE VOLUME` writes them (and needs `READ VOLUME`). Creating one needs `CREATE VOLUME` on the schema, or on its catalog, plus usage on both. Engines get short-lived credentials scoped to the volume's path, like they do for tables.

```sh
UC=http://127.0.0.1:8480/api/2.1/unity-catalog
curl -s -X POST "$UC/volumes" -H 'Authorization: Bearer dev:admin' -H 'Content-Type: application/json' \
  -d '{"catalog_name": "demo", "schema_name": "sales", "name": "landing", "volume_type": "MANAGED"}' | jq '{full_name, storage_location}'
```

## Functions

A function is a SQL routine with typed parameters and a return type. `EXECUTE` on the function (or its schema or catalog) lets a principal call it; creating one needs `CREATE FUNCTION`. Row filters and column masks may call functions the policy author can execute.

## Registered models

A registered model groups **versions**: each version points at the artifacts of one training run and moves from pending registration to ready, or to failed registration. An **alias** such as `champion` names one version; moving the alias switches what callers of `model@champion` get without touching them.

- `EXECUTE` on the model lets a principal load its versions (and, from phase 10, serve them).
- `CREATE MODEL VERSION` on the model lets a principal register new versions; creating the model itself needs `CREATE MODEL` on the schema.
- Owners and holders of `MANAGE` set and move aliases.

## In the console

In a workspace's **Catalog** explorer, a schema has **Volumes**, **Functions** and **Models** tabs next to **Tables**. Each lists what you can see and offers a create dialog when you hold the matching `CREATE` privilege. A detail page shows the object's facts and a **Permissions** tab with the same grants panel as tables; the privilege picker offers only the privileges that apply to that type, including planned ones. A model's page also lists its versions with their status and aliases, registers new versions and sets or moves aliases.

## Next steps

- [Privileges and ownership](/guides/governance/privileges-and-ownership/) - inheritance and the grants API.
- [Storage credentials](/guides/governance/storage-credentials/) - external locations for external volumes.
- [Privileges reference](/reference/generated/privileges/) - the full matrix.
