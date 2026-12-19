import type { DashboardFilter, Dataset, Definition, Page, Position, Widget, WidgetType } from "../api";
import { placeNew } from "../grid";
import { DEFAULT_SIZE, IDENTIFIER, nextId, widgetIds } from "../model";

// Pure edits of a draft definition (the editor's state). Each returns a new
// definition; the server checks the result again on save.

export function setDataset(def: Definition, previousName: string | null, next: Dataset): Definition {
  const exists = previousName !== null && def.datasets.some((d) => d.name === previousName);
  const datasets = exists ? def.datasets.map((d) => (d.name === previousName ? next : d)) : [...def.datasets, next];
  if (!exists || previousName === next.name) return { ...def, datasets };
  // A rename follows into widgets and filters.
  const rename = (n: string | null | undefined) => (n === previousName ? next.name : n);
  return {
    ...def,
    datasets,
    pages: def.pages.map((p) => ({ ...p, widgets: p.widgets.map((w) => ({ ...w, dataset: rename(w.dataset) })) })),
    filters: (def.filters ?? []).map((f) => ({ ...f, datasets: f.datasets.map((n) => rename(n) ?? n) })),
  };
}

/** Removes a dataset with its widgets and its place in filters (filters left with no dataset go too). */
export function removeDataset(def: Definition, name: string): Definition {
  return {
    ...def,
    datasets: def.datasets.filter((d) => d.name !== name),
    pages: def.pages.map((p) => ({ ...p, widgets: p.widgets.filter((w) => w.dataset !== name) })),
    filters: (def.filters ?? []).map((f) => ({ ...f, datasets: f.datasets.filter((n) => n !== name) })).filter((f) => f.datasets.length > 0),
  };
}

export function newDataset(def: Definition): Dataset {
  return { name: nextId("dataset", def.datasets.map((d) => d.name)), sql: "SELECT 1 AS value", parameters: [] };
}

function mapPage(def: Definition, pageId: string, fn: (p: Page) => Page): Definition {
  return { ...def, pages: def.pages.map((p) => (p.id === pageId ? fn(p) : p)) };
}

/** A new widget of `type` placed under the page's widgets. */
export function addWidget(def: Definition, pageId: string, type: WidgetType, dataset: string | null): { def: Definition; widget: Widget } {
  const page = def.pages.find((p) => p.id === pageId) ?? def.pages[0]!;
  const widget: Widget = {
    id: nextId("widget", widgetIds(def)),
    type,
    dataset: type === "text" ? null : dataset,
    encodings: { x: null, y: [], color: null, agg: "none", columns: [] },
    text: type === "text" ? "" : null,
    position: placeNew(page.widgets, DEFAULT_SIZE[type]),
  };
  return { def: mapPage(def, page.id, (p) => ({ ...p, widgets: [...p.widgets, widget] })), widget };
}

export function updateWidget(def: Definition, widget: Widget): Definition {
  return { ...def, pages: def.pages.map((p) => ({ ...p, widgets: p.widgets.map((w) => (w.id === widget.id ? widget : w)) })) };
}

export function moveWidget(def: Definition, id: string, position: Position): Definition {
  return { ...def, pages: def.pages.map((p) => ({ ...p, widgets: p.widgets.map((w) => (w.id === id ? { ...w, position } : w)) })) };
}

export function removeWidget(def: Definition, id: string): Definition {
  return { ...def, pages: def.pages.map((p) => ({ ...p, widgets: p.widgets.filter((w) => w.id !== id) })) };
}

export function addPage(def: Definition): { def: Definition; page: Page } {
  const id = nextId("page", def.pages.map((p) => p.id));
  const page: Page = { id, title: `Page ${def.pages.length + 1}`, widgets: [] };
  return { def: { ...def, pages: [...def.pages, page] }, page };
}

export function renamePage(def: Definition, id: string, title: string): Definition {
  return mapPage(def, id, (p) => ({ ...p, title }));
}

/** Removes a page; the last page stays (a dashboard has at least one). */
export function removePage(def: Definition, id: string): Definition {
  if (def.pages.length <= 1) return def;
  return { ...def, pages: def.pages.filter((p) => p.id !== id) };
}

export function setFilter(def: Definition, previousId: string | null, next: DashboardFilter): Definition {
  const filters = def.filters ?? [];
  const exists = previousId !== null && filters.some((f) => f.id === previousId);
  return { ...def, filters: exists ? filters.map((f) => (f.id === previousId ? next : f)) : [...filters, next] };
}

export function removeFilter(def: Definition, id: string): Definition {
  return { ...def, filters: (def.filters ?? []).filter((f) => f.id !== id) };
}

/**
 * What the server would refuse, said before saving: names that are not
 * identifiers, references to unknown datasets or parameters. Empty when the
 * draft looks valid.
 */
export function draftProblems(def: Definition): string[] {
  const problems: string[] = [];
  if (!def.title.trim()) problems.push("The dashboard needs a title.");
  const names = new Set<string>();
  for (const d of def.datasets) {
    if (!IDENTIFIER.test(d.name)) problems.push(`Dataset name "${d.name}" must be an identifier (letters, digits, underscores).`);
    if (names.has(d.name)) problems.push(`Dataset name "${d.name}" is used twice.`);
    names.add(d.name);
    if (!d.sql.trim()) problems.push(`Dataset ${d.name} has no SQL.`);
    for (const p of d.parameters ?? []) {
      if (!IDENTIFIER.test(p.name)) problems.push(`Parameter "${p.name}" of ${d.name} must be an identifier.`);
    }
  }
  for (const p of def.pages) {
    for (const w of p.widgets) {
      if (w.type !== "text" && (!w.dataset || !names.has(w.dataset))) problems.push(`Widget ${w.title || w.id} needs a dataset.`);
    }
  }
  for (const f of def.filters ?? []) {
    const target = f.kind === "field" ? f.column : f.parameter;
    if (!target || !IDENTIFIER.test(target)) problems.push(`Filter ${f.title || f.id} needs a ${f.kind === "field" ? "column" : "parameter"} name.`);
    if (f.datasets.length === 0) problems.push(`Filter ${f.title || f.id} targets no dataset.`);
    for (const n of f.datasets) {
      const d = def.datasets.find((x) => x.name === n);
      if (!d) problems.push(`Filter ${f.title || f.id} targets unknown dataset ${n}.`);
      else if (f.kind === "parameter" && !(d.parameters ?? []).some((p) => p.name === f.parameter)) {
        problems.push(`Dataset ${n} declares no parameter ${f.parameter ?? ""} for filter ${f.title || f.id}.`);
      }
    }
  }
  return problems;
}
