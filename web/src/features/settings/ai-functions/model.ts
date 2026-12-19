import type { SelectOption } from "@/components/kit";
import type { AiFunctionSettings, UpdateAiFunctionSettings } from "@/lib/api/endpoints/ai-functions";
import type { ServingEndpoint } from "@/lib/api/endpoints/ai";

// The AI function defaults as a form (pure, for tests): which endpoint each
// SQL task function calls - its override, else the embedding default
// (ai_similarity) or the chat default (the others) - and the endpoint
// choices for each picker.

export type FunctionKind = "chat" | "embeddings";

/** The task functions, in the order the docs list them; ai_query names its endpoint itself. */
export const TASK_FUNCTIONS: { name: string; kind: FunctionKind }[] = [
  { name: "ai_gen", kind: "chat" },
  { name: "ai_classify", kind: "chat" },
  { name: "ai_extract", kind: "chat" },
  { name: "ai_summarize", kind: "chat" },
  { name: "ai_translate", kind: "chat" },
  { name: "ai_mask", kind: "chat" },
  { name: "ai_analyze_sentiment", kind: "chat" },
  { name: "ai_fix_grammar", kind: "chat" },
  { name: "ai_similarity", kind: "embeddings" },
];

/** Select value for "no default" / "use the workspace default" (Radix Select has no empty value). */
export const NONE = "__none__";

/** Form state: endpoint names, "" for none. */
export type Draft = { chat: string; embedding: string; overrides: Record<string, string> };

export function draftOf(settings: AiFunctionSettings | undefined): Draft {
  const overrides: Record<string, string> = {};
  for (const [fn, endpoint] of Object.entries(settings?.task_endpoints ?? {})) if (endpoint) overrides[fn] = endpoint;
  return { chat: settings?.chat_endpoint ?? "", embedding: settings?.embedding_endpoint ?? "", overrides };
}

/** The PUT body: a full replacement, unset defaults as null, no empty overrides. */
export function bodyOf(draft: Draft): UpdateAiFunctionSettings {
  const task_endpoints: Record<string, string> = {};
  for (const { name } of TASK_FUNCTIONS) if (draft.overrides[name]) task_endpoints[name] = draft.overrides[name]!;
  return { chat_endpoint: draft.chat || null, embedding_endpoint: draft.embedding || null, task_endpoints };
}

export function sameDraft(a: Draft, b: Draft): boolean {
  return JSON.stringify(bodyOf(a)) === JSON.stringify(bodyOf(b));
}

export type Effective = { endpoint: string; source: "override" | "default" } | null;

/** The endpoint a task function calls with these settings; null: it fails with FAILED_PRECONDITION. */
export function effectiveEndpoint(name: string, draft: Draft): Effective {
  const override = draft.overrides[name];
  if (override) return { endpoint: override, source: "override" };
  const kind = TASK_FUNCTIONS.find((f) => f.name === name)?.kind ?? "chat";
  const fallback = kind === "embeddings" ? draft.embedding : draft.chat;
  return fallback ? { endpoint: fallback, source: "default" } : null;
}

/** Tasks an endpoint's served entities declare; a registered model declares none. */
export function endpointTasks(endpoint: ServingEndpoint): string[] {
  const tasks = endpoint.config.served_entities.map((e) => e.external_model?.task).filter((t): t is NonNullable<typeof t> => Boolean(t));
  return [...new Set(tasks)];
}

/** Whether an endpoint can serve a kind of function: an embeddings endpoint for ai_similarity, any other for text; unknown fits both. */
export function fits(endpoint: ServingEndpoint, kind: FunctionKind): boolean {
  const tasks = endpointTasks(endpoint);
  if (tasks.length === 0) return true;
  return kind === "embeddings" ? tasks.includes("embeddings") : tasks.some((t) => t !== "embeddings");
}

function hintOf(endpoint: ServingEndpoint): string {
  const tasks = endpointTasks(endpoint);
  const task = tasks.length > 0 ? tasks.join(", ") : "model";
  return endpoint.state === "READY" ? task : `${task}, ${endpoint.state.toLowerCase().replace("_", " ")}`;
}

/**
 * Choices of one picker: the blank choice first ("No default" or "Workspace
 * default"), then the endpoints that fit, by name. The current value stays
 * selectable even when it is not listed (deleted, or not visible to you).
 */
export function endpointOptions(endpoints: ServingEndpoint[], kind: FunctionKind, current: string, blank: string): SelectOption[] {
  const fitting = endpoints.filter((e) => fits(e, kind)).sort((a, b) => a.name.localeCompare(b.name));
  const options: SelectOption[] = [{ value: NONE, label: blank }, ...fitting.map((e) => ({ value: e.name, label: e.name, hint: hintOf(e) }))];
  if (current && !fitting.some((e) => e.name === current)) {
    const listed = endpoints.find((e) => e.name === current);
    options.push({ value: current, label: current, hint: listed ? hintOf(listed) : "not listed" });
  }
  return options;
}
