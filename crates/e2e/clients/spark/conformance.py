"""Spark (Iceberg SparkCatalog, REST) against the noddle-lake catalog (P-UC-01).

Submitted by crates/e2e/tests/conformance_spark.rs with spark-submit; the
catalog settings arrive as --conf spark.sql.catalog.lake.* (see the test).
One action per process; the result is one JSON object on a line starting
with "RESULT " in stdout. A client error prints RESULT {"error": ...} and
exits with 2.

    conformance.py <action> <json-args>

args: namespace, table, rows (append only).
The read action also lists namespaces and tables.
"""

import json
import sys

from pyspark.sql import SparkSession


def fq(a):
    return f"lake.{a['namespace']}.{a['table']}"


def read(spark, a):
    """Lists namespaces and tables, then reads every row of the table."""
    namespaces = [r[0] for r in spark.sql("SHOW NAMESPACES IN lake").collect()]
    tables = [r["tableName"] for r in spark.sql(f"SHOW TABLES IN lake.{a['namespace']}").collect()]
    rows = spark.sql(f"SELECT * FROM {fq(a)} ORDER BY id").collect()
    return {"namespaces": namespaces, "tables": tables, "rows": [r.asDict() for r in rows]}


def append(spark, a):
    target = spark.table(fq(a))
    frame = spark.createDataFrame([tuple(r.values()) for r in a["rows"]], target.schema)
    frame.writeTo(fq(a)).append()
    return {"appended": len(a["rows"])}


ACTIONS = {"read": read, "append": append}


def main():
    action, args = sys.argv[1], json.loads(sys.argv[2])
    spark = SparkSession.builder.appName("lake-conformance").getOrCreate()
    spark.sparkContext.setLogLevel("ERROR")
    code = 0
    try:
        out = ACTIONS[action](spark, args)
    except Exception as e:  # reported to the test, which decides
        out = {"error": type(e).__name__, "message": str(e)[:4000]}
        code = 2
    print("RESULT " + json.dumps(out, default=str), flush=True)
    spark.stop()
    sys.exit(code)


if __name__ == "__main__":
    main()
