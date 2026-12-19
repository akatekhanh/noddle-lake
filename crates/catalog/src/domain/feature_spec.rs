//! Feature specs (business-spec ai.feature_serving, phase 17 P17c): a
//! function securable whose definition is lookups into feature tables and
//! on-demand SQL functions, instead of a SQL body. Never callable from SQL;
//! a feature serving endpoint answers with the vectors it describes.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use lake_kernel::domain::DomainError;

/// Most lookups, and most on-demand functions, one spec may have.
pub const MAX_LOOKUPS: usize = 20;
pub const MAX_FUNCTIONS: usize = 20;
/// Most outputs (features and on-demand outputs) of one spec.
pub const MAX_OUTPUTS: usize = 200;
const MAX_FIELD_LEN: usize = 128;

/// One lookup: a feature table, the request fields matched to its primary
/// keys (in order), the columns to return and their output names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeatureLookup {
    /// `catalog.schema.table` when the spec was created.
    pub table: String,
    pub table_id: Uuid,
    pub lookup_key: Vec<String>,
    pub features: Vec<String>,
    /// Feature column -> output name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rename: BTreeMap<String, String>,
}

impl FeatureLookup {
    /// The output name of feature column `column`.
    pub fn output_of<'a>(&'a self, column: &'a str) -> &'a str {
        self.rename.get(column).map_or(column, String::as_str)
    }
}

/// One on-demand feature: a SQL function whose parameters are bound to
/// request fields or earlier outputs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnDemandFeature {
    /// `catalog.schema.function` when the spec was created.
    pub function: String,
    pub function_id: Uuid,
    /// Parameter -> request field or earlier output name.
    pub bindings: BTreeMap<String, String>,
    pub output_name: String,
}

fn invalid(msg: impl Into<String>) -> DomainError {
    DomainError::Invalid(msg.into())
}

/// A request field or output name: 1 to 128 letters, digits or `_`,
/// not starting with a digit.
pub fn check_field(what: &str, name: &str) -> Result<(), DomainError> {
    let ok = !name.is_empty()
        && name.len() <= MAX_FIELD_LEN
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if ok {
        Ok(())
    } else {
        Err(invalid(format!(
            "{what} {name:?} must be 1 to {MAX_FIELD_LEN} letters, digits or '_', not starting with a digit"
        )))
    }
}

/// Output names in answer order: each lookup's features (renamed), then
/// each on-demand output.
pub fn output_names(lookups: &[FeatureLookup], functions: &[OnDemandFeature]) -> Vec<String> {
    let mut out = Vec::new();
    for l in lookups {
        for f in &l.features {
            out.push(l.output_of(f).to_string());
        }
    }
    out.extend(functions.iter().map(|f| f.output_name.clone()));
    out
}

/// The spec's shape, before anything is resolved: counts, names, renames
/// of known features and unique outputs. Bindings may name a request field
/// or an output defined before the function.
pub fn check_spec(
    lookups: &[FeatureLookup],
    functions: &[OnDemandFeature],
) -> Result<(), DomainError> {
    if lookups.is_empty() && functions.is_empty() {
        return Err(invalid(
            "a feature spec needs a lookup or an on-demand function",
        ));
    }
    if lookups.len() > MAX_LOOKUPS || functions.len() > MAX_FUNCTIONS {
        return Err(invalid(format!(
            "a feature spec has at most {MAX_LOOKUPS} lookups and {MAX_FUNCTIONS} functions"
        )));
    }
    let mut seen = BTreeSet::new();
    for l in lookups {
        check_lookup(l)?;
        for f in &l.features {
            let out = l.output_of(f);
            check_field("output name", out)?;
            if !seen.insert(out.to_string()) {
                return Err(invalid(format!("output {out} appears twice")));
            }
        }
    }
    for f in functions {
        check_field("output name", &f.output_name)?;
        for (param, source) in &f.bindings {
            check_field("parameter", param)?;
            check_field("binding", source)?;
        }
        if !seen.insert(f.output_name.clone()) {
            return Err(invalid(format!("output {} appears twice", f.output_name)));
        }
    }
    if seen.len() > MAX_OUTPUTS {
        return Err(invalid(format!(
            "a feature spec has at most {MAX_OUTPUTS} outputs"
        )));
    }
    Ok(())
}

fn check_lookup(l: &FeatureLookup) -> Result<(), DomainError> {
    if l.lookup_key.is_empty() {
        return Err(invalid(format!(
            "the lookup on {} names no lookup_key",
            l.table
        )));
    }
    if l.features.is_empty() {
        return Err(invalid(format!(
            "the lookup on {} names no features",
            l.table
        )));
    }
    for k in &l.lookup_key {
        check_field("lookup key", k)?;
    }
    let mut columns = BTreeSet::new();
    for f in &l.features {
        if f.trim().is_empty() || !columns.insert(f.as_str()) {
            return Err(invalid(format!(
                "the lookup on {} lists feature {f:?} twice or empty",
                l.table
            )));
        }
    }
    if let Some(unknown) = l.rename.keys().find(|k| !columns.contains(k.as_str())) {
        return Err(invalid(format!(
            "the lookup on {} renames {unknown}, which it does not return",
            l.table
        )));
    }
    Ok(())
}

/// Each function's parameters are all bound (`params`, by function, in
/// spec order) and only to request fields or outputs defined before it;
/// outputs a binding may not name yet are refused. `params[i]` belongs to
/// `functions[i]`.
pub fn check_bindings(
    lookups: &[FeatureLookup],
    functions: &[OnDemandFeature],
    params: &[Vec<String>],
) -> Result<(), DomainError> {
    let all = output_names(lookups, functions);
    let mut defined: BTreeSet<String> = output_names(lookups, &[]).into_iter().collect();
    for (f, names) in functions.iter().zip(params) {
        if let Some(p) = names.iter().find(|p| !f.bindings.contains_key(*p)) {
            return Err(invalid(format!(
                "parameter {p} of {} is not bound",
                f.function
            )));
        }
        if let Some(extra) = f.bindings.keys().find(|b| !names.contains(b)) {
            return Err(invalid(format!("{} has no parameter {extra}", f.function)));
        }
        for source in f.bindings.values() {
            if all.contains(source) && !defined.contains(source) {
                return Err(invalid(format!(
                    "{} uses output {source} before it is computed",
                    f.function
                )));
            }
        }
        defined.insert(f.output_name.clone());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lookup(features: &[&str]) -> FeatureLookup {
        FeatureLookup {
            table: "c.s.customers".into(),
            table_id: Uuid::nil(),
            lookup_key: vec!["customer_id".into()],
            features: features.iter().map(|f| f.to_string()).collect(),
            rename: BTreeMap::new(),
        }
    }

    fn function(output: &str, bindings: &[(&str, &str)]) -> OnDemandFeature {
        OnDemandFeature {
            function: "c.s.ratio".into(),
            function_id: Uuid::nil(),
            bindings: bindings
                .iter()
                .map(|(p, s)| (p.to_string(), s.to_string()))
                .collect(),
            output_name: output.into(),
        }
    }

    #[test]
    fn outputs_are_renamed_features_then_functions() {
        let mut l = lookup(&["spend", "visits"]);
        l.rename.insert("spend".into(), "spend_30d".into());
        let f = function("ratio", &[("a", "spend_30d"), ("b", "visits")]);
        assert!(check_spec(std::slice::from_ref(&l), std::slice::from_ref(&f)).is_ok());
        assert_eq!(
            output_names(std::slice::from_ref(&l), std::slice::from_ref(&f)),
            vec!["spend_30d", "visits", "ratio"]
        );
        let params = vec![vec!["a".to_string(), "b".to_string()]];
        assert!(check_bindings(&[l], &[f], &params).is_ok());
    }

    #[test]
    fn refuses_bad_shapes() {
        assert!(check_spec(&[], &[]).is_err());
        assert!(check_spec(&[lookup(&[])], &[]).is_err());
        assert!(check_spec(&[lookup(&["a", "a"])], &[]).is_err());
        let mut l = lookup(&["a"]);
        l.rename.insert("b".into(), "x".into());
        assert!(check_spec(&[l], &[]).is_err(), "renames an unknown feature");
        let mut l = lookup(&["a"]);
        l.lookup_key.clear();
        assert!(check_spec(&[l], &[]).is_err());
        let dup = [lookup(&["a"]), lookup(&["a"])];
        assert!(check_spec(&dup, &[]).is_err(), "duplicate output");
        assert!(check_spec(&[lookup(&["a"])], &[function("a", &[])]).is_err());
        assert!(check_spec(&[], &[function("1x", &[])]).is_err());
        assert!(check_field("field", "bad-name").is_err());
    }

    #[test]
    fn bindings_cover_every_parameter_in_order() {
        let l = [lookup(&["spend"])];
        let first = function("x", &[("a", "y")]);
        let second = function("y", &[("a", "spend")]);
        let params = vec![vec!["a".to_string()], vec!["a".to_string()]];
        let err = check_bindings(&l, &[first, second.clone()], &params).unwrap_err();
        assert!(err.to_string().contains("before it is computed"), "{err}");
        let unbound = function("z", &[]);
        assert!(check_bindings(&l, &[unbound], &params[..1]).is_err());
        let extra = function("z", &[("a", "spend"), ("b", "spend")]);
        assert!(check_bindings(&l, &[extra], &params[..1]).is_err());
        assert!(check_bindings(&l, &[second], &params[..1]).is_ok());
    }
}
