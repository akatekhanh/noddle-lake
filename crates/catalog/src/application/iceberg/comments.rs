//! updateTable (phase 14): a table's comment and its columns' comments,
//! written as one Iceberg commit - the `comment` property and a new current
//! schema whose fields carry the docs - so engines reading the metadata see
//! the same text as the catalog. MODIFY on the table (its owner holds it).

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use iceberg::spec::{NestedField, Schema as IcebergSchema};
use iceberg::{TableRequirement, TableUpdate};

use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::Principal;

use super::tables::parse_metadata;
use super::{IcebergService, TableChange, iceberg_error};
use crate::application::access::{self, Target};
use crate::application::{foreign, resolve, system};
use crate::domain::{AccessPath, SecurableKind, Table, TableFullName};

/// Longest comment accepted, table or column (characters).
pub const MAX_COMMENT: usize = 4096;

/// How often a lost race with another commit is retried.
const ATTEMPTS: usize = 3;

/// What updateTable changes; an empty string clears a comment.
#[derive(Clone, Debug, Default)]
pub struct UpdateTable {
    pub comment: Option<String>,
    /// (column name, comment); names match exactly, else case-insensitively.
    pub columns: Vec<(String, String)>,
}

impl UpdateTable {
    fn validate(&self) -> AppResult<()> {
        if self.comment.is_none() && self.columns.is_empty() {
            return Err(AppError::invalid(
                "INVALID_PARAMETER_VALUE: give a comment or at least one column comment",
            ));
        }
        let too_long = self
            .comment
            .iter()
            .chain(self.columns.iter().map(|(_, c)| c))
            .any(|c| c.chars().count() > MAX_COMMENT);
        if too_long {
            return Err(AppError::invalid(format!(
                "INVALID_PARAMETER_VALUE: a comment is at most {MAX_COMMENT} characters"
            )));
        }
        Ok(())
    }
}

/// The index of column `name` among `fields`: exact, else case-insensitive.
fn column_index(fields: &[Arc<NestedField>], name: &str) -> AppResult<usize> {
    fields
        .iter()
        .position(|f| f.name == name)
        .or_else(|| {
            fields
                .iter()
                .position(|f| f.name.eq_ignore_ascii_case(name))
        })
        .ok_or_else(|| {
            AppError::invalid(format!(
                "INVALID_PARAMETER_VALUE: the table has no column {name}"
            ))
        })
}

fn text(comment: &str) -> Option<String> {
    let t = comment.trim();
    (!t.is_empty()).then(|| t.to_string())
}

/// Pure: the requirements and updates that apply `req` to `t`, or None when
/// nothing would change.
pub fn comment_change(t: &Table, req: &UpdateTable) -> AppResult<Option<TableChange>> {
    let metadata = parse_metadata(t)?;
    let mut updates = Vec::new();
    if let Some(comment) = &req.comment {
        let current = metadata.properties().get("comment").cloned();
        let next = text(comment);
        if current != next {
            updates.push(match next {
                Some(v) => TableUpdate::SetProperties {
                    updates: HashMap::from([("comment".to_string(), v)]),
                },
                None => TableUpdate::RemoveProperties {
                    removals: vec!["comment".to_string()],
                },
            });
        }
    }
    let schema = metadata.current_schema();
    let mut fields: Vec<Arc<NestedField>> = schema.as_struct().fields().to_vec();
    let mut wanted: BTreeMap<usize, Option<String>> = BTreeMap::new();
    for (name, comment) in &req.columns {
        wanted.insert(column_index(&fields, name)?, text(comment));
    }
    let mut changed = false;
    for (i, doc) in wanted {
        if let Some(f) = fields.get_mut(i).filter(|f| f.doc != doc) {
            let mut field = f.as_ref().clone();
            field.doc = doc;
            *f = Arc::new(field);
            changed = true;
        }
    }
    let mut requirements = vec![TableRequirement::UuidMatch {
        uuid: metadata.uuid(),
    }];
    if changed {
        let next = IcebergSchema::builder()
            .with_schema_id(schema.schema_id())
            .with_fields(fields)
            .with_identifier_field_ids(schema.identifier_field_ids())
            .build()
            .map_err(iceberg_error)?;
        requirements.push(TableRequirement::CurrentSchemaIdMatch {
            current_schema_id: schema.schema_id(),
        });
        updates.push(TableUpdate::AddSchema { schema: next });
        updates.push(TableUpdate::SetCurrentSchema { schema_id: -1 });
    }
    if updates.is_empty() {
        return Ok(None);
    }
    Ok(Some(TableChange {
        namespace: t.schema_name.clone(),
        table: t.name.clone(),
        requirements,
        updates,
    }))
}

impl IcebergService {
    /// updateTable: set the comments in one commit, retried when another
    /// commit wins the race; returns the table as it now is.
    pub async fn update_table(
        &self,
        p: &Principal,
        full_name: &str,
        req: UpdateTable,
    ) -> AppResult<Table> {
        let n = TableFullName::parse(full_name)?;
        let catalog = n.catalog.as_str();
        let (schema, table) = (n.schema.as_str(), n.table.as_str());
        let g = self.core.guard("updateTable", p).await?;
        req.validate()?;
        system::ensure_writable(catalog, p)?;
        for attempt in 1..=ATTEMPTS {
            let mut uow = self.core.begin(p.tenant).await?;
            let (_, _, t) = resolve::table(uow.as_mut(), catalog, schema, table, false).await?;
            drop(uow);
            let target = Target::of(SecurableKind::Table, t.id);
            access::require(&g, AccessPath::WriteTable, target).await?;
            foreign::ensure_writable_table(&t)?;
            let Some(change) = comment_change(&t, &req)? else {
                return Ok(t);
            };
            match self.commit_with(&g, catalog, vec![change]).await {
                Ok(_) => break,
                Err(AppError::CommitConflict(_)) if attempt < ATTEMPTS => continue,
                Err(e) => return Err(e),
            }
        }
        let mut uow = self.core.begin(p.tenant).await?;
        let (_, _, t) = resolve::table(uow.as_mut(), catalog, schema, table, false).await?;
        Ok(t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(comment: Option<&str>, columns: &[(&str, &str)]) -> UpdateTable {
        UpdateTable {
            comment: comment.map(String::from),
            columns: columns
                .iter()
                .map(|(n, c)| (n.to_string(), c.to_string()))
                .collect(),
        }
    }

    #[test]
    fn nothing_to_change_is_refused() {
        assert!(req(None, &[]).validate().is_err());
        assert!(req(Some(""), &[]).validate().is_ok());
        let long = "x".repeat(MAX_COMMENT + 1);
        assert!(req(Some(&long), &[]).validate().is_err());
        assert!(req(None, &[("a", &long)]).validate().is_err());
    }

    #[test]
    fn blank_text_clears() {
        assert_eq!(text("  "), None);
        assert_eq!(text(" Order id. "), Some("Order id.".into()));
    }
}
