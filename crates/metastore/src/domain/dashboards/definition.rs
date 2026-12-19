//! The dashboard definition (openapi DashboardDefinition) and every rule
//! of business-spec dashboards that needs no lookup: names are
//! identifiers, references resolve, sizes stay bounded and the refresh
//! cron parses. The warehouse and the timezone are checked by the service.

use std::collections::BTreeSet;

use lake_kernel::domain::DomainError;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::domain::workflow::CronSchedule;

pub const MAX_TITLE_LEN: usize = 200;
const MAX_DESCRIPTION_LEN: usize = 2000;
const MAX_DATASETS: usize = 20;
const MAX_SQL_LEN: usize = 50_000;
const MAX_PARAMETERS: usize = 20;
const MAX_PAGES: usize = 10;
const MAX_WIDGETS: usize = 50;
const MAX_FILTERS: usize = 20;
const MAX_TEXT_LEN: usize = 4000;
const MAX_VALUE_LEN: usize = 1000;
const MAX_COLUMN_LEN: usize = 128;
const MAX_Y: usize = 8;
const MAX_COLUMNS: usize = 50;
const GRID_COLUMNS: i32 = 12;
const MAX_ROW: i32 = 199;
const MAX_HEIGHT: i32 = 24;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Definition {
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub warehouse_id: Option<Uuid>,
    #[serde(default)]
    pub datasets: Vec<Dataset>,
    pub pages: Vec<Page>,
    #[serde(default)]
    pub filters: Vec<Filter>,
    #[serde(default)]
    pub refresh: Option<Refresh>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Dataset {
    pub name: String,
    #[serde(default)]
    pub title: Option<String>,
    pub sql: String,
    #[serde(default)]
    pub catalog: Option<String>,
    #[serde(default)]
    pub schema: Option<String>,
    #[serde(default)]
    pub parameters: Vec<Parameter>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ParamType {
    String,
    Long,
    Double,
    Boolean,
    Date,
    Timestamp,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Parameter {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: ParamType,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub default: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Page {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub widgets: Vec<Widget>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WidgetType {
    Kpi,
    Line,
    Bar,
    Area,
    Pie,
    Table,
    Text,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Agg {
    #[default]
    None,
    Sum,
    Avg,
    Count,
    Min,
    Max,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Encodings {
    #[serde(default)]
    pub x: Option<String>,
    #[serde(default)]
    pub y: Vec<String>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub agg: Agg,
    #[serde(default)]
    pub columns: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Position {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Widget {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: WidgetType,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub dataset: Option<String>,
    #[serde(default)]
    pub encodings: Encodings,
    #[serde(default)]
    pub text: Option<String>,
    pub position: Position,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FilterKind {
    Field,
    Parameter,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Filter {
    pub id: String,
    #[serde(default)]
    pub title: Option<String>,
    pub kind: FilterKind,
    #[serde(default)]
    pub column: Option<String>,
    #[serde(default)]
    pub parameter: Option<String>,
    pub datasets: Vec<String>,
    #[serde(default)]
    pub default: Option<String>,
}

fn utc() -> String {
    "UTC".to_string()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Refresh {
    pub cron: String,
    #[serde(default = "utc")]
    pub timezone: String,
    #[serde(default)]
    pub paused: bool,
}

fn invalid(msg: impl Into<String>) -> DomainError {
    DomainError::Invalid(msg.into())
}

/// `[A-Za-z_][A-Za-z0-9_]*`, at most 64 characters: safe as a named
/// statement parameter and as a quoted column identifier.
pub fn is_identifier(s: &str) -> bool {
    let mut chars = s.chars();
    s.len() <= 64
        && chars
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn identifier(what: &str, s: &str) -> Result<(), DomainError> {
    if is_identifier(s) {
        return Ok(());
    }
    Err(invalid(format!(
        "{what} {s:?} must be an identifier ([A-Za-z_][A-Za-z0-9_]*, at most 64 characters)"
    )))
}

fn bounded(what: &str, s: Option<&str>, max: usize) -> Result<(), DomainError> {
    match s {
        Some(v) if v.chars().count() > max => {
            Err(invalid(format!("{what} is longer than {max} characters")))
        }
        _ => Ok(()),
    }
}

/// Each name once, as an identifier.
fn unique<'a>(what: &str, names: impl Iterator<Item = &'a str>) -> Result<(), DomainError> {
    let mut seen = BTreeSet::new();
    for n in names {
        identifier(what, n)?;
        if !seen.insert(n) {
            return Err(invalid(format!("{what} {n:?} is used twice")));
        }
    }
    Ok(())
}

impl Definition {
    /// Parse a request body and check it.
    pub fn parse(raw: serde_json::Value) -> Result<Self, DomainError> {
        let d: Definition = serde_json::from_value(raw)
            .map_err(|e| invalid(format!("the dashboard definition is malformed: {e}")))?;
        let d = d.normalized();
        d.validate()?;
        Ok(d)
    }

    /// The title trimmed.
    fn normalized(mut self) -> Self {
        self.title = self.title.trim().to_string();
        self
    }

    fn dataset(&self, name: &str) -> Option<&Dataset> {
        self.datasets.iter().find(|d| d.name == name)
    }

    pub fn validate(&self) -> Result<(), DomainError> {
        if self.title.is_empty() || self.title.chars().count() > MAX_TITLE_LEN {
            return Err(invalid(format!(
                "title must be 1 to {MAX_TITLE_LEN} characters"
            )));
        }
        bounded(
            "description",
            self.description.as_deref(),
            MAX_DESCRIPTION_LEN,
        )?;
        self.check_datasets()?;
        self.check_pages()?;
        self.check_filters()?;
        if let Some(r) = &self.refresh {
            CronSchedule::parse(&r.cron)?;
        }
        Ok(())
    }

    fn check_datasets(&self) -> Result<(), DomainError> {
        if self.datasets.len() > MAX_DATASETS {
            return Err(invalid(format!(
                "a dashboard has at most {MAX_DATASETS} datasets"
            )));
        }
        unique(
            "dataset name",
            self.datasets.iter().map(|d| d.name.as_str()),
        )?;
        for d in &self.datasets {
            if d.sql.trim().is_empty() || d.sql.chars().count() > MAX_SQL_LEN {
                return Err(invalid(format!(
                    "dataset {}: sql must be 1 to {MAX_SQL_LEN} characters",
                    d.name
                )));
            }
            if d.parameters.len() > MAX_PARAMETERS {
                return Err(invalid(format!(
                    "dataset {}: at most {MAX_PARAMETERS} parameters",
                    d.name
                )));
            }
            unique(
                "parameter name",
                d.parameters.iter().map(|p| p.name.as_str()),
            )?;
            for p in &d.parameters {
                bounded("a parameter default", p.default.as_deref(), MAX_VALUE_LEN)?;
            }
        }
        Ok(())
    }

    fn check_pages(&self) -> Result<(), DomainError> {
        if self.pages.is_empty() || self.pages.len() > MAX_PAGES {
            return Err(invalid(format!("a dashboard has 1 to {MAX_PAGES} pages")));
        }
        unique("page id", self.pages.iter().map(|p| p.id.as_str()))?;
        let widgets = self.pages.iter().flat_map(|p| &p.widgets);
        unique("widget id", widgets.map(|w| w.id.as_str()))?;
        for page in &self.pages {
            if page.title.trim().is_empty() || page.title.chars().count() > MAX_TITLE_LEN {
                return Err(invalid(format!(
                    "page {}: title must be 1 to {MAX_TITLE_LEN} characters",
                    page.id
                )));
            }
            if page.widgets.len() > MAX_WIDGETS {
                return Err(invalid(format!(
                    "page {}: at most {MAX_WIDGETS} widgets",
                    page.id
                )));
            }
            for w in &page.widgets {
                self.check_widget(w)?;
            }
        }
        Ok(())
    }

    fn check_widget(&self, w: &Widget) -> Result<(), DomainError> {
        let p = w.position;
        if !(0..GRID_COLUMNS).contains(&p.x)
            || !(1..=GRID_COLUMNS).contains(&p.w)
            || p.x + p.w > GRID_COLUMNS
            || !(0..=MAX_ROW).contains(&p.y)
            || !(1..=MAX_HEIGHT).contains(&p.h)
        {
            return Err(invalid(format!(
                "widget {}: position must fit the 12-column grid (x + w <= 12, h 1 to {MAX_HEIGHT})",
                w.id
            )));
        }
        bounded("a widget title", w.title.as_deref(), MAX_TITLE_LEN)?;
        bounded("a text widget", w.text.as_deref(), MAX_TEXT_LEN)?;
        if w.kind == WidgetType::Text {
            return Ok(());
        }
        match w.dataset.as_deref() {
            Some(name) if self.dataset(name).is_some() => {}
            Some(name) => {
                return Err(invalid(format!(
                    "widget {}: dataset {name:?} is not a dataset of this dashboard",
                    w.id
                )));
            }
            None => return Err(invalid(format!("widget {}: names no dataset", w.id))),
        }
        let e = &w.encodings;
        if e.y.len() > MAX_Y || e.columns.len() > MAX_COLUMNS {
            return Err(invalid(format!(
                "widget {}: at most {MAX_Y} y columns and {MAX_COLUMNS} table columns",
                w.id
            )));
        }
        let names = e.x.iter().chain(&e.y).chain(&e.color).chain(&e.columns);
        for c in names {
            if c.is_empty() || c.chars().count() > MAX_COLUMN_LEN {
                return Err(invalid(format!(
                    "widget {}: column names are 1 to {MAX_COLUMN_LEN} characters",
                    w.id
                )));
            }
        }
        Ok(())
    }

    fn check_filters(&self) -> Result<(), DomainError> {
        if self.filters.len() > MAX_FILTERS {
            return Err(invalid(format!(
                "a dashboard has at most {MAX_FILTERS} filters"
            )));
        }
        unique("filter id", self.filters.iter().map(|f| f.id.as_str()))?;
        for f in &self.filters {
            bounded("a filter title", f.title.as_deref(), MAX_TITLE_LEN)?;
            bounded("a filter default", f.default.as_deref(), MAX_VALUE_LEN)?;
            if f.datasets.is_empty() {
                return Err(invalid(format!("filter {}: names no dataset", f.id)));
            }
            let target = match f.kind {
                FilterKind::Field => ("column", f.column.as_deref()),
                FilterKind::Parameter => ("parameter", f.parameter.as_deref()),
            };
            let Some(name) = target.1 else {
                return Err(invalid(format!("filter {}: names no {}", f.id, target.0)));
            };
            identifier(&format!("filter {} {}", f.id, target.0), name)?;
            for ds in &f.datasets {
                let Some(d) = self.dataset(ds) else {
                    return Err(invalid(format!(
                        "filter {}: dataset {ds:?} is not a dataset of this dashboard",
                        f.id
                    )));
                };
                if f.kind == FilterKind::Parameter && !d.parameters.iter().any(|p| p.name == name) {
                    return Err(invalid(format!(
                        "filter {}: dataset {ds} declares no parameter {name}",
                        f.id
                    )));
                }
            }
        }
        Ok(())
    }
}
