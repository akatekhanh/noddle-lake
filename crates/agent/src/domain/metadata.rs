//! Hybrid metadata relay rules (contracts/agent.proto WriteMetadata /
//! ReadMetadata): the control plane may only touch Iceberg table metadata
//! files, and what goes back to it must be M1 (no manifests, no column
//! statistics).

use serde_json::Value;

/// Keys that would mean manifest content or column statistics (M2).
const M2_KEYS: &[&str] = &[
    "lower_bounds",
    "upper_bounds",
    "lower-bounds",
    "upper-bounds",
    "value_counts",
    "value-counts",
    "null_value_counts",
    "null-value-counts",
    "nan_value_counts",
    "nan-value-counts",
    "column_sizes",
    "column-sizes",
    "data_file",
    "data-file",
    "partition-values",
];

/// A relayed location must be a table metadata file inside `bucket`, so the
/// control plane cannot read or overwrite data files through the relay.
pub fn is_metadata_location(location: &str, bucket: &str) -> bool {
    let Some(rest) = location.strip_prefix("s3://") else {
        return false;
    };
    let Some((b, key)) = rest.split_once('/') else {
        return false;
    };
    b == bucket
        && key.contains("/metadata/")
        && key.ends_with(".metadata.json")
        && !key.split('/').any(|part| part == "..")
}

/// True when `content` is Iceberg table metadata JSON with no M2 in it.
pub fn is_m1_metadata(content: &[u8]) -> bool {
    let Ok(value) = serde_json::from_slice::<Value>(content) else {
        return false;
    };
    let is_table_metadata = value.get("format-version").is_some()
        && value.get("table-uuid").is_some()
        && value.get("location").is_some();
    is_table_metadata && !has_m2_key(&value)
}

fn has_m2_key(value: &Value) -> bool {
    match value {
        Value::Object(map) => map
            .iter()
            .any(|(k, v)| M2_KEYS.contains(&k.as_str()) || has_m2_key(v)),
        Value::Array(items) => items.iter().any(has_m2_key),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_metadata_files_in_the_bucket() {
        let ok = "s3://lake/metastore/a/b/t/metadata/00001-x.metadata.json";
        assert!(is_metadata_location(ok, "lake"));
        assert!(!is_metadata_location(ok, "other"));
        assert!(!is_metadata_location(
            "s3://lake/metastore/a/b/t/data/x.parquet",
            "lake"
        ));
        assert!(!is_metadata_location(
            "s3://lake/t/metadata/../data/x.metadata.json",
            "lake"
        ));
    }

    #[test]
    fn m1_is_table_metadata_without_statistics() {
        let meta = br#"{"format-version":2,"table-uuid":"u","location":"s3://lake/t","snapshots":[{"summary":{"total-records":"2"}}]}"#;
        assert!(is_m1_metadata(meta));
        let stats = br#"{"format-version":2,"table-uuid":"u","location":"s3://lake/t","x":{"lower_bounds":{}}}"#;
        assert!(!is_m1_metadata(stats));
        assert!(!is_m1_metadata(b"Obj\x01"));
        assert!(!is_m1_metadata(br#"{"data_file":{}}"#));
    }
}
