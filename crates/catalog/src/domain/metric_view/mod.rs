//! Metric views (business-spec metric_views, phase 15): a view securable
//! holding a YAML definition - source, joins, filter, dimensions and
//! measures. This module parses and validates the definition; it is kept as
//! a catalog table entry (table_type METRIC_VIEW) with the definition in its
//! own row. The query gateway expands queries over it (MEASURE()) into plain
//! SQL over its sources.
//!
//! Validation reports every problem with the YAML path it is at, so the
//! console can show them inline; create and update refuse a definition with
//! any problem, naming the first.

mod exprs;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

pub(crate) use exprs::{AGGREGATES, parse_expr};
pub use exprs::{canonical_table, is_sql_source};

/// `table_type` of a metric view's table entry.
pub const METRIC_VIEW_TYPE: &str = "METRIC_VIEW";
/// `data_source_format` of a metric view's table entry (no data files).
pub const METRIC_VIEW_FORMAT: &str = "YAML";
/// The name columns of the view's own source are qualified with.
pub const SOURCE_NAME: &str = "source";
/// The answer to a table operation (Iceberg REST, storage credentials,
/// commits, comments) on a metric view.
pub const NOT_A_DATA_TABLE: &str = "INVALID_PARAMETER_VALUE: this is a metric view - it has no \
     data files; query it on a SQL warehouse and change it with the metric view operations";
/// The definition versions this platform reads.
pub const VERSIONS: [&str; 1] = ["0.1"];
/// Longest definition accepted, in bytes.
pub const MAX_DEFINITION_BYTES: usize = 65_536;
/// Longest comment of the view, a dimension or a measure.
pub const MAX_COMMENT_CHARS: usize = 4096;
/// Most dimensions plus measures one view declares.
pub const MAX_FIELDS: usize = 500;

/// One join of the star or snowflake.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetricViewJoin {
    pub name: String,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub using: Vec<String>,
    /// Joins of this join (snowflake); their `on` may name this join.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub joins: Vec<MetricViewJoin>,
}

/// A dimension or a measure.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetricViewField {
    pub name: String,
    pub expr: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub synonyms: Vec<String>,
    /// Measures only: number, percent or currency:<ISO 4217 code>.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
}

/// A parsed definition (openapi MetricViewSpec).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetricViewSpec {
    pub version: String,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<String>,
    #[serde(default)]
    pub joins: Vec<MetricViewJoin>,
    #[serde(default)]
    pub dimensions: Vec<MetricViewField>,
    #[serde(default)]
    pub measures: Vec<MetricViewField>,
}

impl MetricViewSpec {
    /// Every join, parents before their children.
    pub fn flat_joins(&self) -> Vec<&MetricViewJoin> {
        fn walk<'a>(joins: &'a [MetricViewJoin], out: &mut Vec<&'a MetricViewJoin>) {
            for j in joins {
                out.push(j);
                walk(&j.joins, out);
            }
        }
        let mut out = Vec::new();
        walk(&self.joins, &mut out);
        out
    }
}

/// One problem of a definition, at its YAML path (`measures[1].expr`; empty
/// for the document).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Problem {
    pub path: String,
    pub message: String,
}

impl Problem {
    fn at(path: impl Into<String>, message: impl Into<String>) -> Self {
        Problem {
            path: path.into(),
            message: message.into(),
        }
    }

    /// `INVALID_PARAMETER_VALUE: <path>: <message>`.
    pub fn to_error_message(&self) -> String {
        if self.path.is_empty() {
            format!("INVALID_PARAMETER_VALUE: {}", self.message)
        } else {
            format!("INVALID_PARAMETER_VALUE: {}: {}", self.path, self.message)
        }
    }
}

/// A valid definition and the tables it reads (`catalog.schema.table`,
/// sorted; lineage).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Validated {
    pub spec: MetricViewSpec,
    pub sources: Vec<String>,
}

/// The YAML as written; `version` may be a number (`0.1`).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSpec {
    version: serde_yaml::Value,
    source: String,
    #[serde(default)]
    filter: Option<String>,
    #[serde(default)]
    joins: Vec<MetricViewJoin>,
    #[serde(default)]
    dimensions: Vec<MetricViewField>,
    #[serde(default)]
    measures: Vec<MetricViewField>,
}

fn version_text(v: &serde_yaml::Value) -> Option<String> {
    match v {
        serde_yaml::Value::String(s) => Some(s.trim().to_string()),
        serde_yaml::Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// The YAML document as a spec, with the problems of its version.
fn parse(yaml: &str) -> Result<(MetricViewSpec, Vec<Problem>), Vec<Problem>> {
    if yaml.len() > MAX_DEFINITION_BYTES {
        return Err(vec![Problem::at(
            "",
            format!("the definition is longer than {MAX_DEFINITION_BYTES} bytes"),
        )]);
    }
    let raw: RawSpec = serde_yaml::from_str(yaml).map_err(|e| {
        vec![Problem::at(
            "",
            format!("the definition is not a valid metric view YAML document: {e}"),
        )]
    })?;
    let mut problems = Vec::new();
    let version = version_text(&raw.version).unwrap_or_default();
    if !VERSIONS.contains(&version.as_str()) {
        problems.push(Problem::at(
            "version",
            format!("version must be one of {}", VERSIONS.join(", ")),
        ));
    }
    let spec = MetricViewSpec {
        version,
        source: raw.source.trim().to_string(),
        filter: raw
            .filter
            .map(|f| f.trim().to_string())
            .filter(|f| !f.is_empty()),
        joins: raw.joins,
        dimensions: raw.dimensions,
        measures: raw.measures,
    };
    Ok((spec, problems))
}

/// Parse and validate a definition: the spec and its sources, or every problem.
pub fn validate(yaml: &str) -> Result<Validated, Vec<Problem>> {
    let (spec, mut problems) = parse(yaml)?;
    let mut sources = BTreeSet::new();
    let known = check_names(&spec, &mut problems);
    exprs::source(&spec.source, "source", &mut sources, &mut problems);
    if let Some(f) = &spec.filter {
        exprs::row_expr(f, "filter", &known, &mut problems);
    }
    check_joins(&spec.joins, "joins", &known, &mut sources, &mut problems);
    check_fields(&spec, &known, &mut problems);
    if problems.is_empty() {
        Ok(Validated {
            spec,
            sources: sources.into_iter().collect(),
        })
    } else {
        Err(problems)
    }
}

/// Dimension and measure expressions and formats.
fn check_fields(spec: &MetricViewSpec, known: &BTreeSet<String>, problems: &mut Vec<Problem>) {
    for (i, d) in spec.dimensions.iter().enumerate() {
        let path = format!("dimensions[{i}]");
        exprs::row_expr(&d.expr, &format!("{path}.expr"), known, problems);
        if d.format.is_some() {
            problems.push(Problem::at(
                format!("{path}.format"),
                "only measures take a format",
            ));
        }
    }
    for (i, m) in spec.measures.iter().enumerate() {
        let path = format!("measures[{i}]");
        exprs::measure_expr(&m.expr, &format!("{path}.expr"), known, problems);
        if let Some(f) = &m.format
            && !valid_format(f)
        {
            problems.push(Problem::at(
                format!("{path}.format"),
                "format must be number, percent or currency:<ISO 4217 code>",
            ));
        }
    }
}

/// number, percent or currency:<three upper-case letters>.
fn valid_format(f: &str) -> bool {
    match f {
        "number" | "percent" => true,
        _ => f
            .strip_prefix("currency:")
            .is_some_and(|code| code.len() == 3 && code.chars().all(|c| c.is_ascii_uppercase())),
    }
}

/// An identifier: a letter or underscore, then letters, digits, underscores.
pub fn is_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        && name.len() <= 255
}

/// Names, comments and synonyms of fields and joins; returns the names a
/// column may be qualified with (source and every join), lower case.
fn check_names(spec: &MetricViewSpec, problems: &mut Vec<Problem>) -> BTreeSet<String> {
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut qualifiers = BTreeSet::from([SOURCE_NAME.to_string()]);
    let mut name = |n: &str, path: String, problems: &mut Vec<Problem>| {
        if !is_identifier(n) {
            problems.push(Problem::at(
                path,
                format!(
                    "{n:?} is not an identifier (letters, digits and _, not starting with a digit)"
                ),
            ));
        } else if !seen.insert(n.to_ascii_lowercase()) {
            problems.push(Problem::at(path, format!("the name {n} is used twice")));
        }
    };
    for (path, j) in join_paths(&spec.joins, "joins") {
        name(&j.name, format!("{path}.name"), problems);
        if j.name.eq_ignore_ascii_case(SOURCE_NAME) {
            problems.push(Problem::at(
                format!("{path}.name"),
                "source names the view's own source; pick another join name",
            ));
        }
        qualifiers.insert(j.name.to_ascii_lowercase());
    }
    let fields = [
        ("dimensions", &spec.dimensions),
        ("measures", &spec.measures),
    ];
    for (kind, list) in fields {
        for (i, f) in list.iter().enumerate() {
            let path = format!("{kind}[{i}]");
            name(&f.name, format!("{path}.name"), problems);
            field_text(&path, f, problems);
        }
    }
    if spec.measures.is_empty() {
        problems.push(Problem::at("measures", "declare at least one measure"));
    }
    if spec.dimensions.len() + spec.measures.len() > MAX_FIELDS {
        problems.push(Problem::at(
            "",
            format!("at most {MAX_FIELDS} dimensions and measures"),
        ));
    }
    qualifiers
}

/// A field's comment and synonyms.
fn field_text(path: &str, f: &MetricViewField, problems: &mut Vec<Problem>) {
    if f.comment
        .as_ref()
        .is_some_and(|c| c.chars().count() > MAX_COMMENT_CHARS)
    {
        problems.push(Problem::at(
            format!("{path}.comment"),
            format!("longer than {MAX_COMMENT_CHARS} characters"),
        ));
    }
    for (k, s) in f.synonyms.iter().enumerate() {
        if s.trim().is_empty() || s.chars().count() > 255 {
            problems.push(Problem::at(
                format!("{path}.synonyms[{k}]"),
                "a synonym is 1 to 255 characters",
            ));
        }
    }
}

/// Every join with its YAML path, parents first.
fn join_paths<'a>(joins: &'a [MetricViewJoin], base: &str) -> Vec<(String, &'a MetricViewJoin)> {
    let mut out = Vec::new();
    for (i, j) in joins.iter().enumerate() {
        let path = format!("{base}[{i}]");
        out.push((path.clone(), j));
        out.extend(join_paths(&j.joins, &format!("{path}.joins")));
    }
    out
}

fn check_joins(
    joins: &[MetricViewJoin],
    base: &str,
    known: &BTreeSet<String>,
    sources: &mut BTreeSet<String>,
    problems: &mut Vec<Problem>,
) {
    for (path, j) in join_paths(joins, base) {
        exprs::source(&j.source, &format!("{path}.source"), sources, problems);
        match (&j.on, j.using.is_empty()) {
            (Some(on), true) => exprs::row_expr(on, &format!("{path}.on"), known, problems),
            (None, false) => {
                for (k, u) in j.using.iter().enumerate() {
                    if !is_identifier(u) {
                        problems.push(Problem::at(
                            format!("{path}.using[{k}]"),
                            format!("{u:?} is not a column name"),
                        ));
                    }
                }
            }
            _ => problems.push(Problem::at(
                path.clone(),
                "a join has exactly one of on and using",
            )),
        }
    }
}
