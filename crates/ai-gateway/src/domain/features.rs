//! Feature serving (business-spec ai.feature_serving, phase 17 P17c): the
//! feature session the control plane answers (names only), the request's
//! records, the keys each lookup reads, the outputs it fills and the
//! statement an on-demand function is evaluated with. Pure: no I/O.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::Deserialize;
use serde_json::{Map, Value};
use uuid::Uuid;

use super::AiError;

/// Most records one call may carry.
pub const MAX_RECORDS: usize = 1000;

/// One lookup of a served feature spec, as the control plane answers it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct LookupSpec {
    pub table: String,
    /// The instance's Postgres database and the online table in it.
    pub database: String,
    pub pg_table: String,
    pub primary_keys: Vec<String>,
    /// Request fields matched to `primary_keys`, in order.
    pub lookup_key: Vec<String>,
    pub features: Vec<String>,
    #[serde(default)]
    pub rename: BTreeMap<String, String>,
    #[serde(default)]
    pub synced_snapshot_id: Option<i64>,
    #[serde(default)]
    pub synced_at: Option<i64>,
}

impl LookupSpec {
    pub fn output_of<'a>(&'a self, column: &'a str) -> &'a str {
        self.rename.get(column).map_or(column, String::as_str)
    }
}

/// One parameter of an on-demand function.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Param {
    pub name: String,
    pub type_text: String,
}

/// One on-demand function: a SQL body over its parameters.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct FunctionSpec {
    pub function: String,
    pub params: Vec<Param>,
    pub data_type: String,
    pub definition: String,
    /// Parameter -> request field or earlier output.
    pub bindings: BTreeMap<String, String>,
    pub output_name: String,
}

/// A served feature spec (feature-session).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct FeatureSession {
    pub principal: String,
    pub endpoint_id: Uuid,
    pub served_entity: String,
    pub spec: String,
    #[serde(default)]
    pub lookups: Vec<LookupSpec>,
    #[serde(default)]
    pub functions: Vec<FunctionSpec>,
}

/// One record of the request: field -> value.
pub type Record = Map<String, Value>;

fn invalid(msg: String) -> AiError {
    AiError::Invalid(format!("INVALID_PARAMETER_VALUE: {msg}"))
}

/// The request's `dataframe_records`: 1 to MAX_RECORDS objects.
pub fn records(body: &Value) -> Result<Vec<Record>, AiError> {
    let rows = body
        .get("dataframe_records")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            invalid(
                "a feature serving endpoint takes {\"dataframe_records\": [{field: value}]}".into(),
            )
        })?;
    if rows.is_empty() || rows.len() > MAX_RECORDS {
        return Err(invalid(format!(
            "dataframe_records holds 1 to {MAX_RECORDS} records"
        )));
    }
    rows.iter()
        .enumerate()
        .map(|(i, r)| {
            r.as_object()
                .cloned()
                .ok_or_else(|| invalid(format!("record {i} is not an object")))
        })
        .collect()
}

/// A value as Postgres prints it as text (strings as they are, numbers and
/// booleans printed); None for null.
pub fn text_of(v: &Value) -> Option<String> {
    match v {
        Value::Null => None,
        Value::String(s) => Some(s.clone()),
        other => Some(other.to_string()),
    }
}

/// A key's parts as text, in key column order.
pub type Key = Vec<String>;

/// The distinct keys to read, and each record's key (None: nothing to look up).
pub type RecordKeys = (Vec<Key>, Vec<Option<Key>>);

/// Each record's key for `l` (None when a part is null: nothing to look
/// up) and the distinct keys to read. A record without a key field is
/// INVALID_PARAMETER_VALUE.
pub fn lookup_keys(records: &[Record], l: &LookupSpec) -> Result<RecordKeys, AiError> {
    let mut distinct: Vec<Key> = Vec::new();
    let mut seen: HashSet<Key> = HashSet::new();
    let mut per_record = Vec::with_capacity(records.len());
    for (i, r) in records.iter().enumerate() {
        let mut key = Vec::with_capacity(l.lookup_key.len());
        for field in &l.lookup_key {
            let v = r.get(field).ok_or_else(|| {
                invalid(format!(
                    "record {i} has no field {field} (a lookup key of {})",
                    l.table
                ))
            })?;
            key.push(text_of(v));
        }
        let key: Option<Vec<String>> = key.into_iter().collect();
        if let Some(k) = &key
            && seen.insert(k.clone())
        {
            distinct.push(k.clone());
        }
        per_record.push(key);
    }
    Ok((distinct, per_record))
}

/// Fill each record's outputs from the rows found (by key text): a key not
/// found, or a null key, gives null features.
pub fn apply_lookup(
    outputs: &mut [Record],
    l: &LookupSpec,
    per_record: &[Option<Vec<String>>],
    found: &HashMap<Vec<String>, Record>,
) {
    for (out, key) in outputs.iter_mut().zip(per_record) {
        let row = key.as_ref().and_then(|k| found.get(k));
        for f in &l.features {
            let v = row.and_then(|r| r.get(f)).cloned().unwrap_or(Value::Null);
            out.insert(l.output_of(f).to_string(), v);
        }
    }
}

/// Each record's arguments for `f`, in parameter order, as text (None for
/// null): from the outputs computed so far, else the request's fields.
pub fn function_args(
    records: &[Record],
    outputs: &[Record],
    f: &FunctionSpec,
) -> Result<Vec<Vec<Option<String>>>, AiError> {
    let mut out = Vec::with_capacity(records.len());
    for (i, (r, o)) in records.iter().zip(outputs).enumerate() {
        let mut args = Vec::with_capacity(f.params.len());
        for p in &f.params {
            let source = f.bindings.get(&p.name).ok_or_else(|| {
                AiError::FailedPrecondition(format!(
                    "FAILED_PRECONDITION: parameter {} of {} is not bound",
                    p.name, f.function
                ))
            })?;
            let v = o.get(source).or_else(|| r.get(source)).ok_or_else(|| {
                invalid(format!(
                    "record {i} has no field {source} (bound to parameter {} of {})",
                    p.name, f.function
                ))
            })?;
            args.push(text_of(v));
        }
        out.push(args);
    }
    Ok(out)
}

/// A SQL type name as the catalog keeps it: letters, digits, spaces,
/// `_`, `(`, `)` and `,` only.
fn type_name(raw: &str) -> Result<&str, AiError> {
    let t = raw.trim();
    let ok = !t.is_empty()
        && t.len() <= 64
        && t.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '_' | '(' | ')' | ','));
    if ok {
        Ok(t)
    } else {
        Err(AiError::FailedPrecondition(format!(
            "FAILED_PRECONDITION: {raw:?} is not a SQL type an on-demand function can use"
        )))
    }
}

fn quoted(ident: &str) -> String {
    format!("\"{}\"", ident.replace('"', "\"\""))
}

/// The statement evaluating `f` for one record: its SQL body over a one-row
/// relation binding each parameter by name from a positional parameter
/// (cast to its type); it answers the result cast to the function's type
/// and the same value as text (for types JSON has no form for).
pub fn on_demand_sql(f: &FunctionSpec) -> Result<String, AiError> {
    let body = f.definition.trim().trim_end_matches(';').trim();
    if body.is_empty() {
        return Err(AiError::FailedPrecondition(format!(
            "FAILED_PRECONDITION: {} has no SQL body",
            f.function
        )));
    }
    let typed = format!(
        "CAST(({body}) AS {}) AS \"result\"",
        type_name(&f.data_type)?
    );
    let args = if f.params.is_empty() {
        String::new()
    } else {
        let mut binds = Vec::with_capacity(f.params.len());
        for p in &f.params {
            binds.push(format!(
                "CAST(? AS {}) AS {}",
                type_name(&p.type_text)?,
                quoted(&p.name)
            ));
        }
        format!(" FROM (SELECT {}) AS feature_args", binds.join(", "))
    };
    Ok(format!(
        "SELECT \"result\", CAST(\"result\" AS VARCHAR) AS \"text\" \
         FROM (SELECT {typed}{args}) AS feature_result"
    ))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn lookup() -> LookupSpec {
        serde_json::from_value(json!({
            "table": "c.s.customers", "database": "db_1", "pg_table": "online.s__customers",
            "primary_keys": ["id"], "lookup_key": ["customer_id"],
            "features": ["spend", "visits"], "rename": {"spend": "spend_30d"}
        }))
        .unwrap()
    }

    fn rec(v: Value) -> Record {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn records_are_objects_within_the_cap() {
        let ok = records(&json!({"dataframe_records": [{"a": 1}]})).unwrap();
        assert_eq!(ok.len(), 1);
        for bad in [
            json!({"inputs": []}),
            json!({"dataframe_records": []}),
            json!({"dataframe_records": [1]}),
        ] {
            assert!(matches!(records(&bad), Err(AiError::Invalid(_))), "{bad}");
        }
        let many = vec![json!({}); MAX_RECORDS + 1];
        assert!(records(&json!({ "dataframe_records": many })).is_err());
    }

    // covers("AC-AI17-44")
    #[test]
    fn keys_are_read_once_and_missing_rows_give_nulls() {
        let l = lookup();
        let rs = vec![
            rec(json!({"customer_id": 7})),
            rec(json!({"customer_id": "7"})),
            rec(json!({"customer_id": 8})),
            rec(json!({"customer_id": null})),
        ];
        let (distinct, per) = lookup_keys(&rs, &l).unwrap();
        assert_eq!(distinct, vec![vec!["7".to_string()], vec!["8".to_string()]]);
        assert_eq!(per[3], None);
        let found = HashMap::from([(
            vec!["7".to_string()],
            rec(json!({"id": 7, "spend": 12.5, "visits": 3})),
        )]);
        let mut outputs = vec![Record::new(); rs.len()];
        apply_lookup(&mut outputs, &l, &per, &found);
        assert_eq!(
            Value::Object(outputs[0].clone()),
            json!({"spend_30d": 12.5, "visits": 3})
        );
        assert_eq!(outputs[1], outputs[0]);
        assert_eq!(
            Value::Object(outputs[2].clone()),
            json!({"spend_30d": null, "visits": null})
        );
        assert_eq!(
            Value::Object(outputs[3].clone()),
            json!({"spend_30d": null, "visits": null})
        );
        let missing = vec![rec(json!({"other": 1}))];
        let err = lookup_keys(&missing, &l).unwrap_err();
        assert!(
            matches!(&err, AiError::Invalid(m) if m.contains("no field customer_id")),
            "{err:?}"
        );
    }

    fn ratio() -> FunctionSpec {
        serde_json::from_value(json!({
            "function": "c.s.ratio", "data_type": "DOUBLE", "definition": "a / b;",
            "params": [{"name": "a", "type_text": "DOUBLE"}, {"name": "b", "type_text": "BIGINT"}],
            "bindings": {"a": "spend_30d", "b": "visits"}, "output_name": "ratio"
        }))
        .unwrap()
    }

    #[test]
    fn on_demand_arguments_come_from_outputs_then_fields() {
        let f = ratio();
        let rs = vec![rec(json!({"visits": 99}))];
        let outs = vec![rec(json!({"spend_30d": 10.0, "visits": 4}))];
        assert_eq!(
            function_args(&rs, &outs, &f).unwrap(),
            vec![vec![Some("10.0".to_string()), Some("4".to_string())]]
        );
        let err = function_args(&rs, &[Record::new()], &f).unwrap_err();
        assert!(
            matches!(&err, AiError::Invalid(m) if m.contains("spend_30d")),
            "{err:?}"
        );
        assert_eq!(
            on_demand_sql(&f).unwrap(),
            "SELECT \"result\", CAST(\"result\" AS VARCHAR) AS \"text\" FROM (SELECT \
             CAST((a / b) AS DOUBLE) AS \"result\" FROM (SELECT CAST(? AS DOUBLE) AS \"a\", \
             CAST(? AS BIGINT) AS \"b\") AS feature_args) AS feature_result"
        );
        let mut bad = ratio();
        bad.params[0].type_text = "DOUBLE); DROP".into();
        assert!(on_demand_sql(&bad).is_err());
        let mut constant = ratio();
        constant.params.clear();
        constant.definition = "42".into();
        assert_eq!(
            on_demand_sql(&constant).unwrap(),
            "SELECT \"result\", CAST(\"result\" AS VARCHAR) AS \"text\" FROM (SELECT \
             CAST((42) AS DOUBLE) AS \"result\") AS feature_result"
        );
    }
}
