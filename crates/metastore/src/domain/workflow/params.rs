//! Typed workflow parameters (business-spec workflows rule 8): every value
//! is parsed as its declared type and rendered as a SQL literal built from
//! the parsed value, never from the raw text, and placed only where a
//! `:name` placeholder stands outside strings, quoted identifiers and
//! comments. A value can therefore never change the statement's structure.

use std::collections::BTreeMap;

use chrono::{DateTime, NaiveDate, NaiveDateTime};
use serde::{Deserialize, Serialize};

use lake_kernel::domain::DomainError;

use super::settings::Parameter;

fn invalid(msg: impl Into<String>) -> DomainError {
    DomainError::Invalid(msg.into())
}

/// WorkflowParameter.type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParamType {
    String,
    Long,
    Double,
    Boolean,
    Date,
    Timestamp,
}

impl ParamType {
    pub const ALL: [ParamType; 6] = [
        ParamType::String,
        ParamType::Long,
        ParamType::Double,
        ParamType::Boolean,
        ParamType::Date,
        ParamType::Timestamp,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ParamType::String => "string",
            ParamType::Long => "long",
            ParamType::Double => "double",
            ParamType::Boolean => "boolean",
            ParamType::Date => "date",
            ParamType::Timestamp => "timestamp",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        ParamType::ALL
            .into_iter()
            .find(|t| t.as_str() == raw)
            .ok_or_else(|| invalid(format!("unknown parameter type {raw:?}")))
    }
}

/// A parameter name: a SQL-style identifier, so `:name` is unambiguous.
pub fn check_name(name: &str) -> Result<(), DomainError> {
    let mut chars = name.chars();
    let first_ok = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
    if first_ok && name.len() <= 64 && chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
        Ok(())
    } else {
        Err(invalid(format!(
            "parameter name {name:?} must be a letter or _ followed by letters, digits or _"
        )))
    }
}

fn parse_timestamp(raw: &str) -> Option<NaiveDateTime> {
    if let Ok(t) = DateTime::parse_from_rfc3339(raw) {
        return Some(t.naive_utc());
    }
    for format in ["%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%dT%H:%M:%S%.f"] {
        if let Ok(t) = NaiveDateTime::parse_from_str(raw, format) {
            return Some(t);
        }
    }
    NaiveDate::parse_from_str(raw, "%Y-%m-%d")
        .ok()
        .and_then(|d| d.and_hms_opt(0, 0, 0))
}

/// The SQL literal of `raw` as type `ty`, or why it is not one.
pub fn literal(ty: ParamType, raw: &str) -> Result<String, DomainError> {
    let value = raw.trim();
    let bad = || invalid(format!("{raw:?} is not a {}", ty.as_str()));
    match ty {
        ParamType::String => {
            if raw.contains('\0') {
                return Err(invalid("a string parameter cannot hold a NUL character"));
            }
            Ok(format!("'{}'", raw.replace('\'', "''")))
        }
        // Parenthesised, so `x - :p` with a negative value never becomes a `--` comment.
        ParamType::Long => value
            .parse::<i64>()
            .map(|n| format!("({n})"))
            .map_err(|_| bad()),
        ParamType::Double => match value.parse::<f64>() {
            Ok(v) if v.is_finite() => Ok(format!("CAST('{v:e}' AS DOUBLE)")),
            _ => Err(bad()),
        },
        ParamType::Boolean => match value.to_ascii_lowercase().as_str() {
            "true" => Ok("TRUE".into()),
            "false" => Ok("FALSE".into()),
            _ => Err(bad()),
        },
        ParamType::Date => NaiveDate::parse_from_str(value, "%Y-%m-%d")
            .map(|d| format!("DATE '{}'", d.format("%Y-%m-%d")))
            .map_err(|_| bad()),
        ParamType::Timestamp => parse_timestamp(value)
            .map(|t| format!("TIMESTAMP '{}'", t.format("%Y-%m-%d %H:%M:%S%.6f")))
            .ok_or_else(bad),
    }
}

/// The values of a run: each declared parameter's override or default,
/// checked against its type. Unknown overrides and missing values are refused.
pub fn resolve(
    declared: &[Parameter],
    overrides: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, DomainError> {
    for name in overrides.keys() {
        if !declared.iter().any(|p| &p.name == name) {
            return Err(invalid(format!(
                "the workflow declares no parameter {name}"
            )));
        }
    }
    let mut values = BTreeMap::new();
    for p in declared {
        let Some(value) = overrides.get(&p.name).or(p.default.as_ref()) else {
            return Err(invalid(format!(
                "parameter {} has no value and no default",
                p.name
            )));
        };
        literal(p.ty, value).map_err(|e| invalid(format!("parameter {}: {e}", p.name)))?;
        values.insert(p.name.clone(), value.clone());
    }
    Ok(values)
}

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Copies SQL through, replacing placeholders in code only. Each method
/// consumes one whole token (a quoted string, a comment, a placeholder).
struct Scanner<'a> {
    chars: Vec<char>,
    i: usize,
    out: String,
    literals: &'a BTreeMap<String, String>,
}

impl Scanner<'_> {
    fn at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.i + offset).copied()
    }

    fn copy(&mut self, n: usize) {
        for _ in 0..n {
            if let Some(c) = self.at(0) {
                self.out.push(c);
                self.i += 1;
            }
        }
    }

    fn run(mut self) -> String {
        while let Some(c) = self.at(0) {
            let next = self.at(1);
            match (c, next) {
                (':', Some(':')) => self.copy(2),
                (':', Some(n)) if n.is_ascii_alphabetic() || n == '_' => self.placeholder(),
                ('$', _) => self.dollar(),
                ('\'', _) => self.quoted('\'', self.escape_string()),
                ('"', _) => self.quoted('"', false),
                ('-', Some('-')) => self.line_comment(),
                ('/', Some('*')) => self.block_comment(),
                _ => self.copy(1),
            }
        }
        self.out
    }

    /// `E'...'`: backslash escapes apply inside.
    fn escape_string(&self) -> bool {
        let prefix = self.i.checked_sub(1).map(|p| self.chars[p]);
        let before = self.i.checked_sub(2).map(|p| self.chars[p]);
        matches!(prefix, Some('e' | 'E')) && !before.is_some_and(ident_char)
    }

    fn placeholder(&mut self) {
        let mut j = self.i + 1;
        while j < self.chars.len() && ident_char(self.chars[j]) {
            j += 1;
        }
        let name: String = self.chars[self.i + 1..j].iter().collect();
        match self.literals.get(&name) {
            Some(lit) => self.out.push_str(lit),
            None => self.out.push_str(&format!(":{name}")),
        }
        self.i = j;
    }

    /// A quoted string or identifier; a doubled quote stays inside.
    fn quoted(&mut self, quote: char, backslash: bool) {
        self.copy(1);
        while let Some(c) = self.at(0) {
            let escaped = backslash && c == '\\';
            if escaped || (c == quote && self.at(1) == Some(quote)) {
                self.copy(2);
            } else if c == quote {
                self.copy(1);
                return;
            } else {
                self.copy(1);
            }
        }
    }

    fn line_comment(&mut self) {
        while let Some(c) = self.at(0) {
            self.copy(1);
            if c == '\n' {
                return;
            }
        }
    }

    fn block_comment(&mut self) {
        let mut depth = 0u32;
        while let Some(c) = self.at(0) {
            match (c, self.at(1)) {
                ('/', Some('*')) => {
                    depth += 1;
                    self.copy(2);
                }
                ('*', Some('/')) => {
                    self.copy(2);
                    depth -= 1;
                    if depth == 0 {
                        return;
                    }
                }
                _ => self.copy(1),
            }
        }
    }

    /// `$tag$ ... $tag$` dollar quoting; `$1` and a lone `$` are code.
    fn dollar(&mut self) {
        let mut j = self.i + 1;
        while j < self.chars.len() && ident_char(self.chars[j]) {
            j += 1;
        }
        let digit_first = self.at(1).is_some_and(|c| c.is_ascii_digit());
        if digit_first || self.chars.get(j) != Some(&'$') {
            self.copy(1);
            return;
        }
        let tag: Vec<char> = self.chars[self.i..=j].to_vec();
        self.copy(tag.len());
        while self.i < self.chars.len() {
            if self.chars[self.i..].starts_with(&tag) {
                self.copy(tag.len());
                return;
            }
            self.copy(1);
        }
    }
}

/// Replace every `:name` placeholder in code (not in strings, quoted
/// identifiers or comments; `::` is a cast) whose name is a key of
/// `literals`; anything else is left as written.
pub fn substitute(sql: &str, literals: &BTreeMap<String, String>) -> String {
    Scanner {
        chars: sql.chars().collect(),
        i: 0,
        out: String::with_capacity(sql.len()),
        literals,
    }
    .run()
}

/// Bind a run's values into `sql`: each placeholder of a declared
/// parameter becomes that parameter's literal.
pub fn bind(
    sql: &str,
    declared: &[Parameter],
    values: &BTreeMap<String, String>,
) -> Result<String, DomainError> {
    let mut literals = BTreeMap::new();
    for p in declared {
        let Some(v) = values.get(&p.name) else {
            return Err(invalid(format!("parameter {} has no value", p.name)));
        };
        literals.insert(p.name.clone(), literal(p.ty, v)?);
    }
    Ok(substitute(sql, &literals))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(name: &str, ty: ParamType) -> Parameter {
        Parameter {
            name: name.into(),
            ty,
            default: None,
        }
    }

    fn values(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn literals_come_from_the_parsed_value() {
        assert_eq!(literal(ParamType::String, "O'Brien").unwrap(), "'O''Brien'");
        assert_eq!(literal(ParamType::Long, " -5 ").unwrap(), "(-5)");
        assert!(literal(ParamType::Long, "1; DROP TABLE t").is_err());
        assert_eq!(
            literal(ParamType::Double, "1.5").unwrap(),
            "CAST('1.5e0' AS DOUBLE)"
        );
        assert!(literal(ParamType::Double, "NaN").is_err());
        assert_eq!(literal(ParamType::Boolean, "True").unwrap(), "TRUE");
        assert_eq!(
            literal(ParamType::Date, "2026-12-01").unwrap(),
            "DATE '2026-12-01'"
        );
        assert!(literal(ParamType::Date, "2026-12-01' OR '1").is_err());
        assert_eq!(
            literal(ParamType::Timestamp, "2026-12-01T10:00:00+07:00").unwrap(),
            "TIMESTAMP '2026-12-01 03:00:00.000000'"
        );
    }

    #[test]
    fn placeholders_outside_code_are_left_alone() {
        let declared = [p("day", ParamType::Date), p("who", ParamType::String)];
        let sql = "SELECT ':day', \"x:day\", a::int, :who -- :day\nFROM t /* :day /* :who */ */ WHERE d = :day AND :other";
        let bound = bind(
            sql,
            &declared,
            &values(&[("day", "2026-01-02"), ("who", "x' OR 1=1 --")]),
        )
        .unwrap();
        assert_eq!(
            bound,
            "SELECT ':day', \"x:day\", a::int, 'x'' OR 1=1 --' -- :day\nFROM t /* :day /* :who */ */ WHERE d = DATE '2026-01-02' AND :other"
        );
    }

    #[test]
    fn dollar_and_escape_strings_are_skipped() {
        let declared = [p("n", ParamType::Long)];
        let v = values(&[("n", "7")]);
        assert_eq!(
            bind("SELECT $$:n$$, $1, :n", &declared, &v).unwrap(),
            "SELECT $$:n$$, $1, (7)"
        );
        assert_eq!(
            bind("SELECT E'\\':n', :n", &declared, &v).unwrap(),
            "SELECT E'\\':n', (7)"
        );
        assert_eq!(
            bind("SELECT 1 - :n", &declared, &v).unwrap(),
            "SELECT 1 - (7)"
        );
    }

    #[test]
    fn run_values_are_resolved_and_typed() {
        let mut declared = vec![p("n", ParamType::Long)];
        declared[0].default = Some("1".into());
        assert_eq!(resolve(&declared, &BTreeMap::new()).unwrap()["n"], "1");
        assert_eq!(
            resolve(&declared, &values(&[("n", "9")])).unwrap()["n"],
            "9"
        );
        assert!(resolve(&declared, &values(&[("n", "x")])).is_err());
        assert!(resolve(&declared, &values(&[("m", "1")])).is_err());
        declared[0].default = None;
        assert!(resolve(&declared, &BTreeMap::new()).is_err());
        assert!(check_name("1x").is_err() && check_name("run_date").is_ok());
    }
}
