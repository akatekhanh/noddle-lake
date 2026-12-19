---
title: Dashboards
description: Build dashboards from SQL datasets on a SQL warehouse, with widgets on a grid, filters, a draft and a published version, and queries that always run as the viewer.
---

A **dashboard** is a workspace object: SQL **datasets**, **pages** of widgets on a 12-column grid, **filters**, and an optional refresh schedule. Editors change a **draft** and **publish** it; viewers see the published version. Every dataset query runs on the dashboard's SQL warehouse **as the viewer**, so each person sees exactly the rows their own grants, row filters and column masks allow. No level lends the owner's access.

## Who can do what

| Level | Allows |
| --- | --- |
| `CAN_VIEW` | See the published version and run its queries |
| `CAN_RUN` | Also see and run the draft, without changing it |
| `CAN_EDIT` | Also change the draft and publish it |
| `CAN_MANAGE` | Also change permissions and delete it |
| `IS_OWNER` | The creator; transfer ownership |

- Any workspace member with `SQL_ACCESS` or `WORKSPACE_ACCESS` can create a dashboard and becomes its owner. Listing and viewing needs any access entitlement, `CONSUMER_ACCESS` included.
- Workspace admins hold `CAN_MANAGE` on every dashboard.
- A caller without `CAN_VIEW` gets `NOT_FOUND` and never sees the dashboard listed.
- Every viewer also needs `CAN_USE` on the dashboard's warehouse and `SELECT` on what its datasets read.

Share a dashboard from its **Share** action, or through the permissions API with object type `dashboards` (`/api/1.0/lake/permissions/dashboards/{id}`).

## Build one

In **Dashboards**, create a dashboard and open the editor.

1. **Pick a SQL warehouse.** It must be a SQL warehouse of the workspace you hold `CAN_USE` on.
2. **Add datasets.** A dataset is a name and one read-only statement (at most 50,000 characters), with an optional default catalog and schema and up to 20 typed parameters (`string`, `long`, `double`, `boolean`, `date`, `timestamp`) that the SQL names as `:name`.
3. **Add widgets.** Types: `kpi`, `line`, `bar`, `area`, `pie`, `table` and `text`. A widget shows one dataset with encodings - the x column, up to 8 y columns, a color column that splits a series, and an aggregation (`none`, `sum`, `avg`, `count`, `min`, `max`). Place it on the page's 12-column grid; a page holds up to 50 widgets.
4. **Add filters.** A **field** filter narrows each target dataset to rows whose column equals the chosen value. A **parameter** filter sets one declared parameter of each target dataset.
5. **Publish.** Viewers see nothing of the draft until you publish, and later draft edits do not change what they see until the next publish.

**Suggest a chart** proposes a widget for a dataset. It sends only the dataset's column names and types to the workspace's chat default endpoint through the AI gateway as you (`CAN_QUERY` on that endpoint), and it is disabled with the reason when there is no default or no `CAN_QUERY`. The suggestion is applied only when you accept it.

The definition is checked when you save. Parameter and filter names must be identifiers, filters and widgets must name existing datasets and parameters, and the warehouse must be one you may use; otherwise the save is `INVALID_PARAMETER_VALUE`. Filter and parameter values always travel as bound statement parameters, never spliced into SQL text.

## Refresh schedule

A dashboard may carry a cron schedule with a timezone and a pause switch. It is validated on save and the next slot is shown. **It runs nothing yet**: a scheduled refresh will warm a data-plane result cache that does not exist yet. Opening the dashboard always runs its queries.

## Through the API

```sh
curl -s -X POST http://localhost:8480/api/1.0/lake/dashboards \
  -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  -d '{"title": "Sales",
       "warehouse_id": "<warehouse id>",
       "datasets": [{"name": "by_region",
                     "sql": "SELECT region, sum(amount) AS revenue FROM main.sales.orders WHERE ordered_at >= :since GROUP BY region",
                     "parameters": [{"name": "since", "type": "date", "default": "2026-01-01"}]}],
       "pages": [{"id": "p1", "title": "Overview",
                  "widgets": [{"id": "w1", "type": "bar", "dataset": "by_region",
                               "encodings": {"x": "region", "y": ["revenue"]},
                               "position": {"x": 0, "y": 0, "w": 6, "h": 4}}]}],
       "filters": [{"id": "f1", "kind": "parameter", "parameter": "since", "datasets": ["by_region"]}]}'
```

| Operation | Needs |
| --- | --- |
| `GET /api/1.0/lake/dashboards`, `GET .../dashboards/{id}` | `CAN_VIEW` (the draft is returned only from `CAN_RUN`) |
| `PUT .../dashboards/{id}` (replace the draft) | `CAN_EDIT` |
| `POST .../dashboards/{id}/publish` | `CAN_EDIT` |
| `DELETE .../dashboards/{id}` | `CAN_MANAGE` |

The control plane keeps only the definition. To show data, a client gets a data token and runs each dataset's SQL on the warehouse through the query gateway, as the console does.

## Where data lives

Dataset queries go from the browser straight to the query gateway of the workspace's data plane with a short-lived data token, then back to the browser. In hybrid and BYOC the rows stay in your account; the control plane never sees them. See [Dashboards and the query gateway](/guides/data-warehousing/dashboards-and-the-query-gateway/) for that request path.

## Next steps

- [Metric views](/guides/data-warehousing/metric-views/) - shared measures to build datasets on.
- [SQL editor](/guides/data-warehousing/sql-editor/) - write and test dataset SQL first.
- [Workspace permissions](/guides/admin/workspace-permissions/) - entitlements and the permissions API.
