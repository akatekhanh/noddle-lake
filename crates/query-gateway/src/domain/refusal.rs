//! The securables a refusal was about (openapi ErrorResponse.details and
//! Statement.error.details, G1): what a console needs to name the object
//! and the privilege to ask for, without guessing from the statement. The
//! message stays the business-spec copy; only names the statement itself
//! led to (its tables, its metric views and their sources) are listed.

use serde::{Deserialize, Serialize};

/// One securable a PERMISSION_DENIED (or NOT_FOUND) answer was about.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefusedSecurable {
    /// The business-spec securable type (`table`, `function`...).
    pub securable_type: String,
    /// Its full name (`catalog.schema.table`).
    pub full_name: String,
    /// The privilege the caller lacks on it.
    pub privilege: String,
}

impl RefusedSecurable {
    /// SELECT missing on a table (metric views are tables too).
    pub fn select_on(table: &str) -> Self {
        Self {
            securable_type: "table".into(),
            full_name: table.to_string(),
            privilege: "SELECT".into(),
        }
    }
}

/// Which of the statement's tables a catalog refusal of SELECT was about:
/// the only table it reads, else the one the engine's text names (the
/// catalog REST path `namespaces/<schema>/tables/<table>`, or
/// `<schema>.<table>`) when exactly one matches. None for a policy refusal
/// (a row filter or column mask: SELECT is held, the mart is the way in)
/// and whenever the table cannot be told for sure.
pub fn refused_table<'a>(detail: &str, tables: &'a [String]) -> Option<&'a str> {
    let text = detail.to_ascii_lowercase();
    if text.contains("row filter") || text.contains("column mask") {
        return None;
    }
    let mut distinct: Vec<&str> = tables.iter().map(String::as_str).collect();
    distinct.sort_unstable();
    distinct.dedup();
    if let [only] = distinct.as_slice() {
        return Some(only);
    }
    let named: Vec<&str> = distinct.into_iter().filter(|t| names(&text, t)).collect();
    match named.as_slice() {
        [one] => Some(one),
        _ => None,
    }
}

/// Whether the lowercased engine text names `catalog.schema.table`.
fn names(text: &str, table: &str) -> bool {
    let parts: Vec<String> = table.split('.').map(str::to_ascii_lowercase).collect();
    let [_, schema, name] = parts.as_slice() else {
        return false;
    };
    text.contains(&format!("namespaces/{schema}/tables/{name}"))
        || text.contains(&format!("{schema}.{name}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tables(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_only_table_read_is_the_refused_one() {
        let t = tables(&["main.hr.salaries", "main.hr.salaries"]);
        assert_eq!(
            refused_table("HTTP 403 PERMISSION_DENIED", &t),
            Some("main.hr.salaries")
        );
        assert_eq!(refused_table("HTTP 403", &[]), None);
    }

    #[test]
    fn among_several_the_engine_text_decides() {
        let t = tables(&["main.sales.orders", "main.hr.salaries"]);
        let rest = "HTTP 403 http://m/api/iceberg/v1/main/namespaces/hr/tables/salaries: PERMISSION_DENIED";
        assert_eq!(refused_table(rest, &t), Some("main.hr.salaries"));
        let dotted = "Forbidden: failed to load HR.Salaries";
        assert_eq!(refused_table(dotted, &t), Some("main.hr.salaries"));
        assert_eq!(refused_table("HTTP 403 PERMISSION_DENIED", &t), None);
        let both = "orders and salaries: sales.orders, hr.salaries";
        assert_eq!(refused_table(both, &t), None, "never a guess");
    }

    #[test]
    fn a_policy_refusal_names_no_privilege() {
        let t = tables(&["main.hr.salaries"]);
        let policy = "PERMISSION_DENIED: a row filter or column mask on this table applies to you";
        assert_eq!(refused_table(policy, &t), None);
    }

    #[test]
    fn select_on_a_table_serializes_as_the_contract_names_it() {
        let v = serde_json::to_value(RefusedSecurable::select_on("main.hr.salaries")).unwrap();
        assert_eq!(
            v,
            serde_json::json!({"securable_type": "table", "full_name": "main.hr.salaries", "privilege": "SELECT"})
        );
    }
}
