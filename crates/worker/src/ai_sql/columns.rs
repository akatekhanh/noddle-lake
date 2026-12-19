//! Arrow columns in and out of the AI scalar functions.

use duckdb::arrow::array::{
    Array, ArrayRef, AsArray, Float64Array, Int64Array, StringArray, StructArray,
};
use duckdb::arrow::compute::cast;
use duckdb::arrow::datatypes::{DataType, Field, Fields};
use std::sync::Arc;

pub type BoxError = Box<dyn std::error::Error>;

/// A text column (any string type; other types cast to text).
pub fn strings(col: &ArrayRef) -> Result<Vec<Option<String>>, BoxError> {
    let utf8 = cast(col, &DataType::Utf8)?;
    let a = utf8.as_string::<i32>();
    Ok((0..a.len())
        .map(|i| (!a.is_null(i)).then(|| a.value(i).to_string()))
        .collect())
}

/// An integer column.
pub fn ints(col: &ArrayRef) -> Result<Vec<Option<i64>>, BoxError> {
    let i64s = cast(col, &DataType::Int64)?;
    let a = i64s
        .as_any()
        .downcast_ref::<Int64Array>()
        .ok_or("not an integer column")?;
    Ok((0..a.len())
        .map(|i| (!a.is_null(i)).then(|| a.value(i)))
        .collect())
}

/// A labels column: a list of texts, or one text (split on commas later).
pub fn string_lists(col: &ArrayRef) -> Result<Vec<Option<Vec<String>>>, BoxError> {
    match col.data_type() {
        DataType::List(_) => {
            let lists = col.as_list::<i32>();
            (0..lists.len())
                .map(|i| {
                    if lists.is_null(i) {
                        return Ok(None);
                    }
                    let items = strings(&lists.value(i))?;
                    Ok(Some(items.into_iter().flatten().collect()))
                })
                .collect()
        }
        DataType::LargeList(_) => {
            let lists = col.as_list::<i64>();
            (0..lists.len())
                .map(|i| {
                    if lists.is_null(i) {
                        return Ok(None);
                    }
                    let items = strings(&lists.value(i))?;
                    Ok(Some(items.into_iter().flatten().collect()))
                })
                .collect()
        }
        _ => Ok(strings(col)?
            .into_iter()
            .map(|s| s.map(|s| vec![s]))
            .collect()),
    }
}

pub fn text_out(values: Vec<Option<String>>) -> ArrayRef {
    Arc::new(StringArray::from(values))
}

pub fn double_out(values: Vec<Option<f64>>) -> ArrayRef {
    Arc::new(Float64Array::from(values))
}

/// STRUCT(response VARCHAR, error_message VARCHAR).
pub fn result_type() -> DataType {
    DataType::Struct(result_fields())
}

fn result_fields() -> Fields {
    Fields::from(vec![
        Field::new("response", DataType::Utf8, true),
        Field::new("error_message", DataType::Utf8, true),
    ])
}

pub fn result_out(rows: Vec<(Option<String>, Option<String>)>) -> ArrayRef {
    let (response, error): (Vec<_>, Vec<_>) = rows.into_iter().unzip();
    let columns: Vec<ArrayRef> = vec![text_out(response), text_out(error)];
    Arc::new(StructArray::new(result_fields(), columns, None))
}

/// LIST(VARCHAR), as a signature type.
pub fn text_list() -> DataType {
    DataType::List(Arc::new(Field::new("item", DataType::Utf8, true)))
}
