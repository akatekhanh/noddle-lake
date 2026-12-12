//! The CSV lake-worker exports (RFC 4180: comma separated, `"` quoted with
//! `""` escapes, fields may hold commas and line breaks; no header; NULL is
//! an unquoted `\N`), and the list literals DuckDB writes for list columns
//! (`[1.0, -2.5e-3]`). Pure; errors never quote a value.

/// One exported row: `None` is SQL NULL.
pub type CsvRow = Vec<Option<String>>;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CsvError {
    #[error("export row {row}: a quoted field is not closed")]
    Unclosed { row: usize },
    #[error("export row {row}: text after a closing quote")]
    AfterQuote { row: usize },
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum VectorError {
    #[error("a vector is not a list of numbers")]
    NotAList,
    #[error("a vector has {got} values; the index expects {want}")]
    Dimension { got: usize, want: usize },
    #[error("a vector holds a value that is not a finite number")]
    NotFinite,
}

/// The NULL marker of the export (unquoted only).
const NULL: &str = "\\N";

/// One field being read.
#[derive(Default)]
struct Field {
    text: String,
    quoted: bool,
    /// Inside quotes.
    open: bool,
    /// Just saw a quote inside quotes: either `""` or the closing quote.
    quote_seen: bool,
}

impl Field {
    fn finish(self) -> Option<String> {
        if !self.quoted && self.text == NULL {
            None
        } else {
            Some(self.text)
        }
    }
}

/// Parse a whole export. A trailing line break ends the last row; an empty
/// input has no rows.
pub fn parse_csv(input: &str) -> Result<Vec<CsvRow>, CsvError> {
    let mut rows = Vec::new();
    let mut row: CsvRow = Vec::new();
    let mut field = Field::default();
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        let n = rows.len() + 1;
        if field.open {
            match (c, field.quote_seen) {
                ('"', false) => field.quote_seen = true,
                ('"', true) => {
                    field.text.push('"');
                    field.quote_seen = false;
                }
                (_, true) => {
                    end_of_quoted(c, &mut row, &mut rows, &mut field, n)?;
                    if c == '\r' && chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                }
                _ => field.text.push(c),
            }
            continue;
        }
        match c {
            ',' => row.push(std::mem::take(&mut field).finish()),
            '\n' | '\r' => {
                if c == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                row.push(std::mem::take(&mut field).finish());
                rows.push(std::mem::take(&mut row));
            }
            '"' if field.text.is_empty() => {
                field.quoted = true;
                field.open = true;
            }
            _ => field.text.push(c),
        }
    }
    finish_input(field, row, rows)
}

/// The character after a closing quote: a separator, a line end, or an error.
fn end_of_quoted(
    c: char,
    row: &mut CsvRow,
    rows: &mut Vec<CsvRow>,
    field: &mut Field,
    n: usize,
) -> Result<(), CsvError> {
    match c {
        ',' => row.push(std::mem::take(field).finish()),
        '\n' | '\r' => {
            row.push(std::mem::take(field).finish());
            rows.push(std::mem::take(row));
        }
        _ => return Err(CsvError::AfterQuote { row: n }),
    }
    Ok(())
}

fn finish_input(
    field: Field,
    mut row: CsvRow,
    mut rows: Vec<CsvRow>,
) -> Result<Vec<CsvRow>, CsvError> {
    if field.open && !field.quote_seen {
        return Err(CsvError::Unclosed {
            row: rows.len() + 1,
        });
    }
    let pending = field.quoted || !field.text.is_empty() || !row.is_empty();
    if pending {
        row.push(field.finish());
        rows.push(row);
    }
    Ok(rows)
}

/// A DuckDB list literal (`[1.0, 2.0]`) as a JSON array of `dimension`
/// finite numbers.
pub fn vector_literal(cell: &str, dimension: usize) -> Result<String, VectorError> {
    let inner = cell
        .trim()
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .ok_or(VectorError::NotAList)?;
    let mut values = Vec::new();
    if !inner.trim().is_empty() {
        for part in inner.split(',') {
            let v: f64 = part.trim().parse().map_err(|_| VectorError::NotAList)?;
            values.push(v);
        }
    }
    embedding_json(&values, dimension)
}

/// Numbers as a JSON array, checked against the index's dimension.
pub fn embedding_json(values: &[f64], dimension: usize) -> Result<String, VectorError> {
    if values.len() != dimension {
        return Err(VectorError::Dimension {
            got: values.len(),
            want: dimension,
        });
    }
    if values.iter().any(|v| !v.is_finite()) {
        return Err(VectorError::NotFinite);
    }
    serde_json::to_string(values).map_err(|_| VectorError::NotFinite)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &str) -> Option<String> {
        Some(v.to_string())
    }

    #[test]
    fn plain_rows_and_nulls() {
        let rows = parse_csv("1,hello\n2,\\N\n").unwrap();
        assert_eq!(rows, vec![vec![s("1"), s("hello")], vec![s("2"), None]]);
        assert!(parse_csv("").unwrap().is_empty());
        assert_eq!(parse_csv("a,").unwrap(), vec![vec![s("a"), s("")]]);
    }

    #[test]
    fn quotes_commas_and_line_breaks() {
        let rows = parse_csv("1,\"a, b\"\r\n2,\"say \"\"hi\"\"\nthen\"\n3,\"\\N\"").unwrap();
        assert_eq!(rows[0], vec![s("1"), s("a, b")]);
        assert_eq!(rows[1], vec![s("2"), s("say \"hi\"\nthen")]);
        assert_eq!(rows[2], vec![s("3"), s("\\N")], "a quoted \\N is text");
        assert_eq!(parse_csv("\"\",x").unwrap(), vec![vec![s(""), s("x")]]);
    }

    #[test]
    fn malformed_input_is_refused_without_values() {
        let e = parse_csv("1,\"secret").unwrap_err();
        assert_eq!(e, CsvError::Unclosed { row: 1 });
        assert!(!e.to_string().contains("secret"));
        assert_eq!(
            parse_csv("1,\"a\"b\n").unwrap_err(),
            CsvError::AfterQuote { row: 1 }
        );
    }

    #[test]
    fn list_literals_become_json_arrays() {
        assert_eq!(
            vector_literal("[1.0, -2.5e-3]", 2).unwrap(),
            "[1.0,-0.0025]"
        );
        assert_eq!(
            vector_literal("[1, 2, 3]", 2).unwrap_err(),
            VectorError::Dimension { got: 3, want: 2 }
        );
        assert_eq!(vector_literal("1,2", 2).unwrap_err(), VectorError::NotAList);
        assert_eq!(
            vector_literal("[1, NULL]", 2).unwrap_err(),
            VectorError::NotAList
        );
        assert_eq!(
            vector_literal("[inf, 1]", 2).unwrap_err(),
            VectorError::NotFinite
        );
        assert_eq!(embedding_json(&[], 0).unwrap(), "[]");
    }
}
