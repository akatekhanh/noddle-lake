"""PyIceberg against the noddle-lake Iceberg REST catalog (P-UC-01).

Run by crates/e2e/tests/conformance_pyiceberg.rs. One action per process;
the result is one JSON object on a stdout line starting with "RESULT ". A
client error prints RESULT {"error": <exception class>, "message": ...} and
exits with 2.

    conformance.py <action> <json-args>

args: uri, warehouse, token, namespace, table, rows (append only).
The read action also lists namespaces and tables.
"""

import json
import sys

from pyiceberg.catalog import load_catalog


def catalog(a):
    # The catalog sends the token as `Authorization: Bearer <token>` and asks
    # for vended credentials; storage settings (s3.endpoint, keys, region,
    # path-style) come back in loadTable's config.
    return load_catalog(
        "lake",
        type="rest",
        uri=a["uri"],
        warehouse=a["warehouse"],
        token=a["token"],
        **{"header.X-Iceberg-Access-Delegation": "vended-credentials"},
    )


def read(a):
    """Lists namespaces and tables, then loads the table and reads every row."""
    cat = catalog(a)
    out = {
        "namespaces": [".".join(n) for n in cat.list_namespaces()],
        "tables": [t[-1] for t in cat.list_tables(a["namespace"])],
    }
    table = cat.load_table((a["namespace"], a["table"]))
    out["rows"] = table.scan().to_arrow().sort_by("id").to_pylist()
    return out


def append(a):
    import pyarrow as pa

    table = catalog(a).load_table((a["namespace"], a["table"]))
    batch = pa.Table.from_pylist(a["rows"], schema=table.schema().as_arrow())
    table.append(batch)
    return {"snapshot": table.metadata.current_snapshot_id}


ACTIONS = {"read": read, "append": append}


def main():
    action, args = sys.argv[1], json.loads(sys.argv[2])
    try:
        out = ACTIONS[action](args)
    except Exception as e:  # reported to the test, which decides
        print("RESULT " + json.dumps({"error": type(e).__name__, "message": str(e)[:2000]}))
        sys.exit(2)
    print("RESULT " + json.dumps(out, default=str))


if __name__ == "__main__":
    main()
