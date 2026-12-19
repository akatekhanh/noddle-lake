import type { ChatMessage } from "@/lib/gateway/ai-gateway";
import type { Agg, Encodings, WidgetType } from "./api";

// "Suggest a chart" (business-spec dashboards): only the dataset's column
// names and types (M1) go to the workspace's default chat endpoint, from
// the browser through the AI gateway as the caller. The answer is a
// proposal: parsed defensively, every field checked against the columns,
// and applied only when the editor accepts it.

export type ColumnInfo = { name: string; type: string };
export type Suggestion = { type: Exclude<WidgetType, "text">; title: string; encodings: Encodings };

const TYPES: Suggestion["type"][] = ["kpi", "line", "bar", "area", "pie", "table"];
const AGGS: Agg[] = ["none", "sum", "avg", "count", "min", "max"];

export function suggestMessages(dataset: string, columns: ColumnInfo[]): ChatMessage[] {
  const list = columns.map((c) => `- ${c.name}: ${c.type}`).join("\n");
  return [
    {
      role: "system",
      content:
        "You pick one chart for a table of query results. Answer with a single JSON object and nothing else: " +
        '{"type": "kpi" | "line" | "bar" | "area" | "pie" | "table", "title": string, "x": column or null, ' +
        '"y": [columns], "color": column or null, "agg": "none" | "sum" | "avg" | "count" | "min" | "max"}. ' +
        "Use only the column names given. Prefer line for a date or time x, bar for categories, kpi for a single number.",
    },
    { role: "user", content: `Dataset ${dataset} has these columns:\n${list}` },
  ];
}

/** The first {...} object in `text` (models often wrap JSON in prose or code fences). */
function firstObject(text: string): unknown {
  const start = text.indexOf("{");
  const end = text.lastIndexOf("}");
  if (start < 0 || end <= start) return null;
  try {
    return JSON.parse(text.slice(start, end + 1));
  } catch {
    return null;
  }
}

/** The model's answer as a widget proposal, or null when it is unusable. Unknown columns are dropped. */
export function parseSuggestion(text: string, columns: ColumnInfo[]): Suggestion | null {
  const raw = firstObject(text) as Record<string, unknown> | null;
  if (!raw || typeof raw !== "object") return null;
  const type = TYPES.find((t) => t === raw.type);
  if (!type) return null;
  const names = new Set(columns.map((c) => c.name));
  const column = (v: unknown) => (typeof v === "string" && names.has(v) ? v : null);
  const y = (Array.isArray(raw.y) ? raw.y : [raw.y]).map(column).filter((v): v is string => v !== null).slice(0, 8);
  const agg = AGGS.find((a) => a === raw.agg) ?? "none";
  const x = column(raw.x);
  if (type !== "table" && type !== "kpi" && !x) return null;
  if (type !== "table" && y.length === 0 && agg !== "count") return null;
  const title = typeof raw.title === "string" ? raw.title.slice(0, 200) : "";
  return { type, title, encodings: { x, y, color: column(raw.color), agg, columns: [] } };
}
