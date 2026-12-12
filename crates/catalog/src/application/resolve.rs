//! Name resolution shared by the services (404 when a level is missing).

use lake_kernel::application::{AppError, AppResult, Missing};
use lake_kernel::domain::Name;

use crate::domain::{Catalog, Metastore, Schema, Table, TableFullName};
use crate::ports::CatalogUnitOfWork;

pub async fn metastore(uow: &mut dyn CatalogUnitOfWork) -> AppResult<Metastore> {
    uow.catalogs()
        .metastore()
        .await?
        .ok_or_else(|| AppError::not_found(Missing::Metastore, "for this account"))
}

pub async fn catalog(uow: &mut dyn CatalogUnitOfWork, name: &str) -> AppResult<Catalog> {
    let ms = metastore(uow).await?;
    let name = Name::parse(name)?;
    uow.catalogs()
        .catalog_by_name(ms.id, name.as_str())
        .await?
        .ok_or_else(|| AppError::not_found(Missing::Catalog, &name))
}

pub async fn schema(
    uow: &mut dyn CatalogUnitOfWork,
    catalog_name: &str,
    schema_name: &str,
) -> AppResult<(Catalog, Schema)> {
    let c = catalog(uow, catalog_name).await?;
    let name = Name::parse(schema_name)?;
    let s = uow
        .catalogs()
        .schema_by_name(c.id, name.as_str())
        .await?
        .ok_or_else(|| AppError::not_found(Missing::Schema, format!("{catalog_name}.{name}")))?;
    Ok((c, s))
}

pub async fn table(
    uow: &mut dyn CatalogUnitOfWork,
    catalog_name: &str,
    schema_name: &str,
    table_name: &str,
    include_staged: bool,
) -> AppResult<(Catalog, Schema, Table)> {
    let (c, s) = schema(uow, catalog_name, schema_name).await?;
    let name = Name::parse(table_name)?;
    let t = uow
        .tables()
        .table_by_name(s.id, name.as_str(), include_staged)
        .await?
        .ok_or_else(|| {
            AppError::not_found(
                Missing::Table,
                format!("{catalog_name}.{schema_name}.{name}"),
            )
        })?;
    Ok((c, s, t))
}

/// A table by its parsed three-level name.
pub async fn table_by_name(
    uow: &mut dyn CatalogUnitOfWork,
    name: &TableFullName,
    include_staged: bool,
) -> AppResult<(Catalog, Schema, Table)> {
    table(
        uow,
        name.catalog.as_str(),
        name.schema.as_str(),
        name.table.as_str(),
        include_staged,
    )
    .await
}
