---
title: Connect Spark, PyIceberg and ClickHouse
description: Point Spark, PyIceberg or ClickHouse at the Iceberg REST catalog - the tested settings and the known limits.
---

Spark, PyIceberg and ClickHouse use the same Iceberg REST endpoint as DuckDB. The contract suite (P-UC-01) runs each of them as an external engine (`Bearer dev:<name>`) against a table DuckDB wrote: list namespaces and tables, load the table, read its rows through vended credentials, and for Spark and PyIceberg append rows that DuckDB then reads back. The tests are `crates/e2e/tests/conformance_*.rs`; the client scripts are in `crates/e2e/clients/`.

| Client | Version tested | List | Read | Append | Denied without `EXTERNAL USE SCHEMA` | Denied on a filtered table |
| --- | --- | --- | --- | --- | --- | --- |
| PyIceberg | 0.12.0, pyarrow 26.0.1 | yes | yes | yes | yes | yes |
| Spark | 4.1.4, Iceberg 1.11.0 runtime | yes | yes | yes | yes | yes |
| ClickHouse | 26.8 `DataLakeCatalog` | yes | no, see [ClickHouse](#clickhouse) | not tested | yes | yes |

## The settings any Iceberg REST client needs

| Setting | Value |
| --- | --- |
| Catalog type | REST |
| URI | `http://127.0.0.1:8480/api/2.1/unity-catalog/iceberg` |
| Warehouse | the Unity Catalog catalog name, e.g. `demo` |
| Token | a platform token, e.g. `dev:alice` (sent as `Authorization: Bearer`) |
| Header | `X-Iceberg-Access-Delegation: vended-credentials` |

The client receives the URL prefix from `GET /v1/config?warehouse=<catalog>`, and per-table storage settings (`s3.endpoint`, `s3.path-style-access`, `s3.region` and temporary keys) from `loadTable`. Configure no storage keys of your own. The catalog has no OAuth token endpoint, so pass the token directly, not a client id and secret.

## PyIceberg

```python
from pyiceberg.catalog import load_catalog

catalog = load_catalog(
    "lake",
    type="rest",
    uri="http://127.0.0.1:8480/api/2.1/unity-catalog/iceberg",
    warehouse="demo",
    token="dev:alice",
    **{"header.X-Iceberg-Access-Delegation": "vended-credentials"},
)
table = catalog.load_table(("sales", "orders"))
rows = table.scan().to_arrow()
table.append(rows)  # needs MODIFY: the vended credentials are then read-write
```

Install with `pip install "pyiceberg[pyarrow]==0.12.0"`. The suite runs it with `uv run --with "pyiceberg[pyarrow]==0.12.0" --with pyarrow==26.0.1`.

## Spark

```sh
spark-submit \
  --packages org.apache.iceberg:iceberg-spark-runtime-4.1_2.13:1.11.0,org.apache.iceberg:iceberg-aws-bundle:1.11.0 \
  --conf spark.sql.extensions=org.apache.iceberg.spark.extensions.IcebergSparkSessionExtensions \
  --conf spark.sql.catalog.lake=org.apache.iceberg.spark.SparkCatalog \
  --conf spark.sql.catalog.lake.type=rest \
  --conf spark.sql.catalog.lake.uri=http://127.0.0.1:8480/api/2.1/unity-catalog/iceberg \
  --conf spark.sql.catalog.lake.warehouse=demo \
  --conf spark.sql.catalog.lake.token=dev:alice \
  --conf spark.sql.catalog.lake.header.X-Iceberg-Access-Delegation=vended-credentials \
  --conf spark.sql.catalog.lake.io-impl=org.apache.iceberg.aws.s3.S3FileIO \
  your_job.py
```

Then `SELECT * FROM lake.sales.orders` and `df.writeTo("lake.sales.orders").append()` work as with any Iceberg catalog. `S3FileIO` (from `iceberg-aws-bundle`) takes the endpoint, path style, region and keys from `loadTable`.

- **Match the runtime to Spark.** Iceberg 1.11.0 ships `iceberg-spark-runtime` for Spark 3.4, 3.5, 4.0 and 4.1 only. On Spark 4.2 the 4.1 runtime fails to load (`IncompatibleClassChangeError` on `SparkView`); use Spark 4.1 until Iceberg publishes a 4.2 runtime.
- Spark 4 needs Java 17 or later.

To run the Spark tests, point them at a Spark install: `LAKE_E2E_SPARK_HOME` (or `SPARK_HOME`, or a `pyspark` package on a Python on `PATH`) and `JAVA_HOME`. Without Java or a supported Spark the tests print `SKIP` and pass.

## ClickHouse

ClickHouse attaches the catalog as a database with the `DataLakeCatalog` engine. `auth_header` carries the bearer token and `vended_credentials` asks for storage credentials:

```sql
SET allow_database_iceberg = 1;

CREATE DATABASE lake_demo
ENGINE = DataLakeCatalog('http://127.0.0.1:8480/api/2.1/unity-catalog/iceberg')
SETTINGS catalog_type = 'rest',
         warehouse = 'demo',
         auth_header = 'Authorization: Bearer dev:alice',
         vended_credentials = true,
         storage_endpoint = 'http://rustfs:9000';

SHOW TABLES FROM lake_demo;            -- sales.orders
SELECT * FROM lake_demo.`sales.orders`;
```

`storage_endpoint` overrides the endpoint `loadTable` returns, for a ClickHouse that reaches storage under another name. In the dev stack ClickHouse runs in a container: it reaches the metastore at `host.docker.internal` and RustFS at `http://rustfs:9000`.

:::caution[Reading rows fails on ClickHouse 26.8]
Listing works, and a denied table fails with the catalog's 403. Reading rows fails with `S3_ERROR` 404: ClickHouse 26.8 builds a wrong metadata file path when the `s3.endpoint` in `loadTable` has no trailing slash. In `TableMetadata::getMetadataLocation` ([26.8 source](https://github.com/ClickHouse/ClickHouse/blob/26.8/src/Databases/DataLake/ICatalog.cpp)) the endpoint is stripped from the table location with its leading `/` left in place, so the location prefix never matches and the full key is appended to the table path. ClickHouse's main branch compares without the endpoint. Tested: the same database reads the rows when `s3.endpoint` ends in `/`. The read test is ignored with this reason until ClickHouse ships the fix or the catalog changes the endpoint it returns.
:::

## Privileges

All three clients with your token are external engines: they need `EXTERNAL USE SCHEMA` on the schema, besides `USE CATALOG`, `USE SCHEMA` and `SELECT` or `MODIFY`, before the catalog loads a table for them (AC-PERM-08). Owning the table is not enough. A table with a row filter or a column mask is never loaded for an external engine (AC-CRED-02); query it through the [query gateway](/guides/data-warehousing/dashboards-and-the-query-gateway/) instead.

## Limits

- One namespace level: a namespace is a Unity Catalog schema.
- Managed Iceberg tables only; views are not served.
- `transactions/commit` is served; see the [Iceberg REST catalog](/develop/iceberg-rest-catalog/) page for every endpoint.

## Next steps

- [Iceberg REST catalog](/develop/iceberg-rest-catalog/) - the endpoints these clients call.
- [Connect DuckDB](/develop/connect-duckdb/) - the platform's own engine.
- [Privileges and ownership](/guides/governance/privileges-and-ownership/#external-engines) - external engine rules.
