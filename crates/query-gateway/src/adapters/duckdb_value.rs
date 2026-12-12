//! DuckDB values and types as statement results show them: JSON numbers,
//! strings and booleans where JSON can hold the value exactly; dates and
//! timestamps as ISO 8601 text; decimals, huge integers and blobs as text;
//! lists, structs and maps as JSON arrays and objects.

use chrono::{DateTime, NaiveDate};
use duckdb::arrow::datatypes::DataType;
use duckdb::types::{TimeUnit, Value as Db};
use serde_json::{Map, Value, json};

fn micros(unit: TimeUnit, v: i64) -> i64 {
    match unit {
        TimeUnit::Second => v.saturating_mul(1_000_000),
        TimeUnit::Millisecond => v.saturating_mul(1_000),
        TimeUnit::Microsecond => v,
        TimeUnit::Nanosecond => v / 1_000,
    }
}

fn timestamp(unit: TimeUnit, v: i64) -> Value {
    DateTime::from_timestamp_micros(micros(unit, v)).map_or_else(
        || json!(v.to_string()),
        |t| json!(t.naive_utc().format("%Y-%m-%dT%H:%M:%S%.f").to_string()),
    )
}

fn date(days: i32) -> Value {
    NaiveDate::from_ymd_opt(1970, 1, 1)
        .and_then(|epoch| epoch.checked_add_signed(chrono::Duration::days(i64::from(days))))
        .map_or_else(|| json!(days.to_string()), |d| json!(d.to_string()))
}

fn text_key(v: Db) -> String {
    match to_json(v) {
        Value::String(s) => s,
        other => other.to_string(),
    }
}

/// One DuckDB value as JSON.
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
        Db::HugeInt(i) => json!(i.to_string()),
        Db::Float(f) => json!(f),
        Db::Double(f) => json!(f),
        Db::Decimal(d) => json!(d.to_string()),
        Db::Text(s) | Db::Enum(s) => json!(s),
        Db::Date32(days) => date(days),
        Db::Timestamp(unit, v) => timestamp(unit, v),
        Db::Blob(bytes) => json!(bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()),
        Db::List(items) | Db::Array(items) => {
            Value::Array(items.into_iter().map(to_json).collect())
        }
        Db::Struct(fields) => {
            let map: Map<String, Value> = fields
                .iter()
                .map(|(k, v)| (k.clone(), to_json(v.clone())))
                .collect();
            Value::Object(map)
        }
        Db::Map(entries) => {
            let map: Map<String, Value> = entries
                .iter()
                .map(|(k, v)| (text_key(k.clone()), to_json(v.clone())))
                .collect();
            Value::Object(map)
        }
        Db::Union(inner) => to_json(*inner),
        other => json!(format!("{other:?}")),
    }
}

/// A column type as SQL names it.
pub fn type_name(t: &DataType) -> String {
    let name = match t {
        DataType::Null => "NULL",
        DataType::Boolean => "BOOLEAN",
        DataType::Int8 => "TINYINT",
        DataType::Int16 => "SMALLINT",
        DataType::Int32 => "INTEGER",
        DataType::Int64 => "BIGINT",
        DataType::UInt8 => "UTINYINT",
        DataType::UInt16 => "USMALLINT",
        DataType::UInt32 => "UINTEGER",
        DataType::UInt64 => "UBIGINT",
        DataType::Float16 | DataType::Float32 => "FLOAT",
        DataType::Float64 => "DOUBLE",
        DataType::Utf8 | DataType::LargeUtf8 | DataType::Utf8View => "VARCHAR",
        DataType::Binary | DataType::LargeBinary | DataType::BinaryView => "BLOB",
        DataType::Date32 | DataType::Date64 => "DATE",
        DataType::Time32(_) | DataType::Time64(_) => "TIME",
        DataType::Timestamp(_, Some(_)) => "TIMESTAMP WITH TIME ZONE",
        DataType::Timestamp(_, None) => "TIMESTAMP",
        DataType::Interval(_) | DataType::Duration(_) => "INTERVAL",
        DataType::Decimal128(p, s) | DataType::Decimal256(p, s) => {
            return format!("DECIMAL({p},{s})");
        }
        DataType::List(_) | DataType::LargeList(_) | DataType::FixedSizeList(_, _) => "LIST",
        DataType::Struct(_) => "STRUCT",
        DataType::Map(_, _) => "MAP",
        DataType::Union(_, _) => "UNION",
        DataType::Dictionary(_, v) => return type_name(v),
        other => return format!("{other:?}").to_uppercase(),
    };
    name.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_scalars_dates_and_nested_values() {
        assert_eq!(to_json(Db::Null), Value::Null);
        assert_eq!(to_json(Db::BigInt(7)), json!(7));
        assert_eq!(to_json(Db::HugeInt(1)), json!("1"));
        assert_eq!(to_json(Db::Date32(0)), json!("1970-01-01"));
        assert_eq!(to_json(Db::Date32(19_723)), json!("2024-01-01"));
        assert_eq!(
            to_json(Db::Timestamp(TimeUnit::Microsecond, 1_500_000)),
            json!("1970-01-01T00:00:01.500")
        );
        assert_eq!(to_json(Db::Blob(vec![0, 255])), json!("00ff"));
        assert_eq!(
            to_json(Db::List(vec![Db::Int(1), Db::Null])),
            json!([1, null])
        );
    }

    #[test]
    fn names_types_like_sql() {
        assert_eq!(type_name(&DataType::Int64), "BIGINT");
        assert_eq!(type_name(&DataType::Utf8), "VARCHAR");
        assert_eq!(type_name(&DataType::Decimal128(18, 2)), "DECIMAL(18,2)");
    }
}
