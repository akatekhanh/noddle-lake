---
title: Feature tables
description: Catalog tables with a primary key and an optional timestamp key, for training sets and lookups, governed like any table.
---

A **feature table** is a catalog table with a primary key and, optionally, a timestamp key. It holds features - values computed per entity, such as a customer's spend over the last 30 days - for training sets and lookups.

:::note[Status]
Built (phase 10). To serve features at request time, publish a feature table online - see [Online feature serving](/guides/ai/online-feature-serving/).
:::

## What makes a table a feature table

- **Primary keys** identify one entity per row (one or more columns).
- A **timestamp key**, when set, makes it a time series: a lookup for a training set reads the latest value at or before each example's time (point in time), so a model never trains on values from its own future.

Everything else is an ordinary table: grants, lineage, audit and engines work as for any table. Point-in-time lookups read through the catalog as the caller.

## Create one

Creating a feature table needs `CREATE TABLE` on the schema, with `USE CATALOG` and `USE SCHEMA`. In the console, **Feature tables, Create feature table** asks for the location, the name, the columns with their types, the primary keys and an optional timestamp key, which cannot also be a primary key. You become the owner.

## In the console

**Feature tables** lists the feature tables you hold `SELECT` on, with their keys, owner, comment and online state. Each name links to the table's catalog page for columns, permissions and policies.

## Next steps

- [Online feature serving](/guides/ai/online-feature-serving/) - online tables, feature specs and feature-spec endpoints.
