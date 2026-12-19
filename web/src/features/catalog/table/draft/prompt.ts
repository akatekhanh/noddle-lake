import type { ChatMessage } from "@/lib/gateway/ai-gateway";
import type { ColumnInfo, TableInfo } from "@/lib/api/types";
import type { UpdateTable } from "@/lib/api/endpoints/catalog";

// "Draft descriptions" (phase 14, business-spec catalog_search.drafted_comments):
// the prompt template, the answer parser and the per-column diff. The
// template lives here, in the console, so the AI gateway stays a plain
// OpenAI-compatible surface; the prompt carries M1 metadata only, plus a
// few sample values when the caller ticked them (read by the caller's own
// warehouse statement). Nothing is saved until the caller accepts it.

/** Columns sent in one draft; wider tables get the first ones. */
export const MAX_DRAFT_COLUMNS = 150;
/** Longest comment the API takes (updateTable). */
export const MAX_COMMENT = 4096;
/** Sample values per column and characters per value. */
export const SAMPLES_PER_COLUMN = 3;
export const SAMPLE_CHARS = 60;

export type DraftInput = {
  table: Pick<TableInfo, "name" | "catalog_name" | "schema_name" | "table_type" | "comment" | "columns">;
  /** Column name -> a few distinct values (only when the caller asked for them). */
  samples?: Record<string, string[]>;
};

const SYSTEM = [
  "You write descriptions for entries of a data catalog.",
  "Use only the information given: names, types, existing comments and, when present, sample values.",
  "Do not invent business rules, owners, units or values that the input does not show.",
  "Table description: one or two plain sentences on what a row is and what the table is for.",
  "Column descriptions: one short sentence each, at most 120 characters, no trailing period needed.",
  "Keep the meaning of an existing comment; reword it only when it is unclear.",
  "When a column's purpose is unclear, describe what its name and type show.",
  "Write in English. No marketing language.",
  'Answer with JSON only, no prose and no code fences: {"table": "...", "columns": {"<column name>": "..."}}.',
].join(" ");

type Named<T> = T & { name: string };

/** The columns that have a name (ColumnInfo.name is optional in the API). */
function named<T extends { name?: string }>(columns: readonly T[] | undefined): Named<T>[] {
  return (columns ?? []).filter((c): c is Named<T> => typeof c.name === "string" && c.name !== "");
}

/** The chat messages of one draft. */
export function draftMessages({ table, samples }: DraftInput): ChatMessage[] {
  const columns = named(table.columns)
    .slice(0, MAX_DRAFT_COLUMNS)
    .map((c) => ({
      name: c.name,
      type: c.type_text,
      ...(c.comment ? { comment: c.comment } : {}),
      ...(samples?.[c.name]?.length ? { sample_values: samples[c.name] } : {}),
    }));
  const input = {
    table: `${table.catalog_name}.${table.schema_name}.${table.name}`,
    table_type: table.table_type,
    ...(table.comment ? { comment: table.comment } : {}),
    columns,
  };
  return [
    { role: "system", content: SYSTEM },
    { role: "user", content: JSON.stringify(input) },
  ];
}

export type Draft = { table: string | null; columns: Record<string, string> };

export class DraftFormatError extends Error {
  readonly title = "The model's answer could not be read";
  constructor() {
    super("The endpoint did not answer with the JSON the draft asks for. Try again, or pick an endpoint with a chat model that follows instructions.");
    this.name = "DraftFormatError";
  }
}

function clean(text: unknown): string | null {
  if (typeof text !== "string") return null;
  const t = text.replace(/\s+/g, " ").trim().slice(0, MAX_COMMENT);
  return t || null;
}

/**
 * The draft in a model's answer: the first JSON object in it (code fences
 * and stray prose tolerated). Column keys are matched to `columns` exactly,
 * else case-insensitively; unknown keys are dropped.
 */
export function parseDraft(answer: string, columnInfos: readonly Pick<ColumnInfo, "name">[]): Draft {
  const columns = named(columnInfos);
  const start = answer.indexOf("{");
  const end = answer.lastIndexOf("}");
  if (start < 0 || end <= start) throw new DraftFormatError();
  let raw: unknown;
  try {
    raw = JSON.parse(answer.slice(start, end + 1));
  } catch {
    throw new DraftFormatError();
  }
  if (!raw || typeof raw !== "object") throw new DraftFormatError();
  const body = raw as { table?: unknown; columns?: unknown };
  const out: Draft = { table: clean(body.table), columns: {} };
  if (body.columns && typeof body.columns === "object") {
    const byLower = new Map(columns.map((c) => [c.name.toLowerCase(), c.name]));
    for (const [key, value] of Object.entries(body.columns as Record<string, unknown>)) {
      const name = columns.some((c) => c.name === key) ? key : byLower.get(key.toLowerCase());
      const text = clean(value);
      if (name && text) out.columns[name] = text;
    }
  }
  return out;
}

/** The row key of the table's own comment in the diff. */
export const TABLE_ROW = "\u0000table";

/** One proposed change: the current text and the draft's, editable before saving. */
export type DraftRow = { key: string; label: string; type?: string; current: string; proposed: string };

/** The rows where the draft differs from the current comment (table first, then columns in order). */
export function diffRows(table: Pick<TableInfo, "comment" | "columns">, draft: Draft): DraftRow[] {
  const rows: DraftRow[] = [];
  const current = (table.comment ?? "").trim();
  if (draft.table && draft.table !== current) rows.push({ key: TABLE_ROW, label: "Table", current, proposed: draft.table });
  for (const c of named(table.columns)) {
    const proposed = draft.columns[c.name];
    const now = (c.comment ?? "").trim();
    if (proposed && proposed !== now) rows.push({ key: c.name, label: c.name, type: c.type_text, current: now, proposed });
  }
  return rows;
}

/** The updateTable body of the accepted rows (with their edited text); null when nothing is accepted. */
export function acceptedBody(rows: readonly DraftRow[], accepted: ReadonlySet<string>, edits: Readonly<Record<string, string>>): UpdateTable | null {
  const text = (row: DraftRow) => (edits[row.key] ?? row.proposed).trim().slice(0, MAX_COMMENT);
  const chosen = rows.filter((r) => accepted.has(r.key) && text(r) !== r.current);
  if (chosen.length === 0) return null;
  const table = chosen.find((r) => r.key === TABLE_ROW);
  const columns = chosen.filter((r) => r.key !== TABLE_ROW).map((r) => ({ name: r.key, comment: text(r) }));
  return { ...(table ? { comment: text(table) } : {}), ...(columns.length ? { columns } : {}) };
}

/** Distinct, short, non-null values per column from a sample result. */
export function samplesFrom(columns: readonly { name: string }[], rows: readonly unknown[][]): Record<string, string[]> {
  const out: Record<string, string[]> = {};
  columns.forEach((col, i) => {
    const seen: string[] = [];
    for (const row of rows) {
      const v = row[i];
      if (v === null || v === undefined || v === "") continue;
      const s = (typeof v === "object" ? JSON.stringify(v) : String(v)).slice(0, SAMPLE_CHARS);
      if (!seen.includes(s)) seen.push(s);
      if (seen.length >= SAMPLES_PER_COLUMN) break;
    }
    if (seen.length) out[col.name] = seen;
  });
  return out;
}
