import type { Dashboard, DashboardLevel, DashboardSummary, Definition, Widget, WidgetType } from "./api";

// The dashboard ACL ladder and what each level allows in the console
// (business-spec workspace_objects dashboard), plus the shapes a new
// dashboard, page or widget starts from.

export const LADDER: DashboardLevel[] = ["CAN_VIEW", "CAN_RUN", "CAN_EDIT", "CAN_MANAGE", "IS_OWNER"];

export function atLeast(level: DashboardLevel | null | undefined, wanted: DashboardLevel): boolean {
  return level != null && LADDER.indexOf(level) >= LADDER.indexOf(wanted);
}

/** The caller's level: the server's answer, else ownership. */
export function callerLevel(d: Pick<Dashboard | DashboardSummary, "owner" | "caller_level">, me: string): DashboardLevel | null {
  if (d.caller_level) return d.caller_level;
  return d.owner === me ? "IS_OWNER" : null;
}

/** What a level lets the caller do (the API stays the authority). */
export function abilities(level: DashboardLevel | null) {
  return {
    view: atLeast(level, "CAN_VIEW"),
    seeDraft: atLeast(level, "CAN_RUN"),
    edit: atLeast(level, "CAN_EDIT"),
    publish: atLeast(level, "CAN_EDIT"),
    share: atLeast(level, "CAN_MANAGE"),
    remove: atLeast(level, "CAN_MANAGE"),
  };
}

export type Abilities = ReturnType<typeof abilities>;

/** The disabled-with-reason copy for an action the level lacks (web_app.access_cues). */
export function needs(level: DashboardLevel, action: string): string {
  return `${action} needs ${level} on this dashboard.`;
}

export const WIDGET_LABEL: Record<WidgetType, string> = {
  kpi: "Counter",
  line: "Line",
  bar: "Bar",
  area: "Area",
  pie: "Pie",
  table: "Table",
  text: "Text",
};

export const WIDGET_TYPES: WidgetType[] = ["kpi", "line", "bar", "area", "pie", "table", "text"];

/** Default cell size per widget type on the 12-column grid. */
export const DEFAULT_SIZE: Record<WidgetType, { w: number; h: number }> = {
  kpi: { w: 3, h: 3 },
  line: { w: 6, h: 6 },
  bar: { w: 6, h: 6 },
  area: { w: 6, h: 6 },
  pie: { w: 4, h: 6 },
  table: { w: 12, h: 6 },
  text: { w: 4, h: 2 },
};

/** The draft a new dashboard starts with: one empty page. */
export function newDefinition(title = "Untitled dashboard"): Definition {
  return { title, datasets: [], pages: [{ id: "page_1", title: "Page 1", widgets: [] }], filters: [], refresh: null };
}

/** The first `<prefix>_<n>` not in `taken` (ids are server-checked identifiers). */
export function nextId(prefix: string, taken: Iterable<string>): string {
  const used = new Set(taken);
  for (let n = 1; ; n += 1) {
    const id = `${prefix}_${n}`;
    if (!used.has(id)) return id;
  }
}

export function widgetIds(d: Definition): string[] {
  return d.pages.flatMap((p) => p.widgets.map((w) => w.id));
}

/** A widget's display title: its own, else type and dataset. */
export function widgetTitle(w: Widget): string {
  if (w.title) return w.title;
  if (w.type === "text") return "Text";
  return w.dataset ? `${WIDGET_LABEL[w.type]} of ${w.dataset}` : WIDGET_LABEL[w.type];
}

/** Turns a free title into an identifier-shaped name (`Daily sales` -> `daily_sales`). */
export function toIdentifier(raw: string, fallback = "dataset"): string {
  const cleaned = raw
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9_]+/g, "_")
    .replace(/^_+|_+$/g, "")
    .slice(0, 64);
  if (!cleaned) return fallback;
  return /^[a-z_]/.test(cleaned) ? cleaned : `_${cleaned}`.slice(0, 64);
}

export const IDENTIFIER = /^[A-Za-z_][A-Za-z0-9_]{0,63}$/;
