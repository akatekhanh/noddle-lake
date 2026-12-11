//! DuckDB value -> JSON. Exact for scalars JSON can hold; everything else
//! (decimals, temporals, nested types) is rendered as text.

use duckdb::types::Value as Db;
use serde_json::{Value, json};

pub fn to_json(v: Db) -> Value {
    match v {
        Db::Null => Value::Null,
        Db::Boolean(b) => json!(b),
        Db::TinyInt(i) => json!(i),
        Db::SmallInt(i) => json!(i),
        Db::Int(i) => json!(i),
        Db::BigInt(i) => json!(i),
        Db::UTinyInt(i) => json!(i),
        Db::USmallInt(i) => json!(i),
        Db::UInt(i) => json!(i),
        Db::UBigInt(i) => json!(i),
        Db::HugeInt(i) => i64::try_from(i)
            .map(|x| json!(x))
            .unwrap_or_else(|_| json!(i.to_string())),
        Db::UHugeInt(i) => u64::try_from(i)
            .map(|x| json!(x))
            .unwrap_or_else(|_| json!(i.to_string())),
        Db::Float(f) => json!(f),
        Db::Double(f) => json!(f),
        Db::Text(s) => json!(s),
        Db::List(items) | Db::Array(items) => {
            Value::Array(items.into_iter().map(to_json).collect())
        }
        other => json!(format!("{other:?}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_scalars() {
        assert_eq!(to_json(Db::Null), Value::Null);
        assert_eq!(to_json(Db::BigInt(7)), json!(7));
        assert_eq!(
            to_json(Db::HugeInt(i128::MAX)),
            json!(i128::MAX.to_string())
        );
        assert_eq!(to_json(Db::Text("x".into())), json!("x"));
        assert_eq!(
            to_json(Db::List(vec![Db::Int(1), Db::Null])),
            json!([1, null])
        );
    }
}
