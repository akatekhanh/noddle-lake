import { columnKind, isNumericType } from "@/features/dashboards/aggregate";
import type { Widget } from "@/features/dashboards/api";
import type { ServingEndpoint } from "@/lib/api/endpoints/ai";
import { describeError, isApiError } from "@/lib/api/errors";
import type { QueryResult } from "@/lib/gateway/run-query";
import type { QaChart, QaDefinition, QaLevel, QaSpace, QaSpaceSummary } from "./api";

// The qa_space ACL ladder and what each level allows in the console
// (business-spec workspace_objects qa_space), the shape a new space starts
// from, the chart an answer shows, and why the question box is disabled.

export const LADDER: QaLevel[] = ["CAN_VIEW", "CAN_RUN", "CAN_EDIT", "CAN_MANAGE", "IS_OWNER"];

export function atLeast(level: QaLevel | null | undefined, wanted: QaLevel): boolean {
  return level != null && LADDER.indexOf(level) >= LADDER.indexOf(wanted);
}

/** The caller's level: the server's answer, else ownership. */
export function callerLevel(s: Pick<QaSpace | QaSpaceSummary, "owner" | "caller_level">, me: string): QaLevel | null {
  if (s.caller_level) return s.caller_level;
  return s.owner === me ? "IS_OWNER" : null;
}

/** What a level lets the caller do (the API stays the authority). */
export function abilities(level: QaLevel | null) {
  return {
    view: atLeast(level, "CAN_VIEW"),
    ask: atLeast(level, "CAN_RUN"),
    curate: atLeast(level, "CAN_EDIT"),
    share: atLeast(level, "CAN_MANAGE"),
    remove: atLeast(level, "CAN_MANAGE"),
  };
}

/** The disabled-with-reason copy for an action the level lacks (web_app.access_cues). */
export function needs(level: QaLevel, action: string): string {
  return `${action} needs ${level} on this space.`;
}

export function newDefinition(title = ""): QaDefinition {
  return {
    title,
    description: null,
    warehouse_id: null,
    chat_endpoint: null,
    assets: [],
    instructions: null,
    trusted_queries: [],
    sample_questions: [],
    benchmarks: [],
  };
}

/** A three-part name (catalog.schema.name), each part non-empty and without spaces. */
export const FULL_NAME = /^[^\s.]+\.[^\s.]+\.[^\s.]+$/;
/** A parameter name the SQL names as :name. */
export const PARAM_NAME = /^[A-Za-z_][A-Za-z0-9_]{0,63}$/;

/** Problems that would make the metastore refuse the definition, shown before saving. */
export function definitionProblems(def: QaDefinition): string[] {
  const out: string[] = [];
  const title = def.title.trim();
  if (title.length === 0 || title.length > 200) out.push("The title must have 1 to 200 characters.");
  for (const a of def.assets ?? []) if (!FULL_NAME.test(a.full_name)) out.push(`Asset ${a.full_name || "(empty)"} is not catalog.schema.name.`);
  (def.trusted_queries ?? []).forEach((q, i) => {
    if (!q.question.trim() || !q.sql.trim()) out.push(`Trusted query ${i + 1} needs a question and SQL.`);
    for (const p of q.parameters ?? []) if (!PARAM_NAME.test(p.name)) out.push(`Trusted query ${i + 1}: parameter ${p.name || "(empty)"} is not an identifier.`);
  });
  (def.benchmarks ?? []).forEach((b, i) => {
    if (!b.question.trim() || !b.expected_sql.trim()) out.push(`Benchmark ${i + 1} needs a question and expected SQL.`);
  });
  return out;
}

/** The definition with trimmed text and empty optional fields as null. */
export function cleanDefinition(def: QaDefinition): QaDefinition {
  const opt = (v: string | null | undefined) => (v && v.trim() ? v : null);
  return {
    ...def,
    title: def.title.trim(),
    description: opt(def.description),
    instructions: opt(def.instructions),
    assets: (def.assets ?? []).map((a) => ({ ...a, full_name: a.full_name.trim() })),
    sample_questions: (def.sample_questions ?? []).map((q) => q.trim()).filter(Boolean),
  };
}

// Charts ----------------------------------------------------------------------

function widget(type: Widget["type"], x: string | null, y: string, title: string): Widget {
  return { id: "answer", type, title, dataset: "answer", encodings: { x, y: [y], agg: "none" }, position: { x: 0, y: 0, w: 12, h: 6 } };
}

/**
 * The chart an answer shows, as a dashboards widget: the gateway's hint
 * when its columns exist in the result, else the first non-numeric column
 * as x and the first numeric one as y (a line over time, else bars; a
 * counter for one number). Null: the table alone.
 */
export function answerChart(result: QueryResult, hint: QaChart | null, title: string): Widget | null {
  const names = new Set(result.columns.map((c) => c.name));
  if (hint) {
    if (hint.type === "table") return null;
    const y = hint.y ?? null;
    const x = hint.x ?? null;
    const needsX = hint.type !== "kpi";
    if (y && names.has(y) && (!needsX || (x && names.has(x)))) return widget(hint.type, needsX ? x : null, y, title);
  }
  if (result.rows.length === 0) return null;
  const y = result.columns.find((c) => isNumericType(c.type));
  if (!y) return null;
  const x = result.columns.find((c) => !isNumericType(c.type));
  if (!x) return result.rows.length === 1 && result.columns.length === 1 ? widget("kpi", null, y.name, title) : null;
  return widget(columnKind(x.type) === "time" ? "line" : "bar", x.name, y.name, title);
}

// Asking ----------------------------------------------------------------------

const QUERY_LEVELS = new Set(["CAN_QUERY", "CAN_MANAGE"]);

/**
 * Why the question box is disabled, or null: CAN_RUN on the space first;
 * then, when known, the chat endpoint (the space's, else the workspace's
 * default) and CAN_QUERY on it. Unknown facts never block - the gateway's
 * refusal is shown as a cue instead.
 */
export function askBlock(opts: { level: QaLevel | null; endpoint: string | null | undefined; defaultKnown: boolean; endpoints: readonly ServingEndpoint[] | undefined }): string | null {
  if (!atLeast(opts.level, "CAN_RUN")) return "Asking needs CAN_RUN on this space. Ask its owner to share it with you.";
  if (!opts.endpoint) {
    return opts.defaultKnown ? "This space has no chat endpoint and the workspace has no chat default. A workspace admin sets one in Settings > AI functions." : null;
  }
  if (!opts.endpoints) return null;
  const found = opts.endpoints.find((e) => e.name === opts.endpoint);
  if (!found || !QUERY_LEVELS.has(found.caller_level ?? "")) {
    return `Asking needs CAN_QUERY on the serving endpoint ${opts.endpoint}. Ask its owner or a workspace admin for access.`;
  }
  return null;
}

/** A refused question (the gateway's JSON error) as a cue, never a raw error. */
export function refusalCue(error: unknown): { title: string; detail: string } {
  if (isApiError(error)) {
    switch (error.code) {
      case "PERMISSION_DENIED":
        return { title: "You cannot ask this space", detail: error.detail || "Asking needs CAN_RUN on the space and CAN_QUERY on its chat endpoint." };
      case "FAILED_PRECONDITION":
        return { title: "No chat endpoint", detail: error.detail || "This space has no chat endpoint and the workspace has no chat default." };
      case "RESOURCE_EXHAUSTED":
        return { title: "Rate limit reached", detail: error.detail || "The chat endpoint's rate limit is used up. Try again shortly." };
      case "NOT_FOUND":
        return { title: "Not found", detail: "The space or the conversation no longer exists, or it was not shared with you." };
      default:
    }
  }
  return describeError(error);
}
