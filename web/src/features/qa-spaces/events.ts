import type { QaChart, QaFeedback, QaMessage, QaParameter } from "./api";

// askQaSpace's text/event-stream (openapi QaEvent): `event:` names the type
// and `data:` carries its JSON - status and context first, then sql, result
// and chart when the answer has SQL, then done (or error at any point).
// parseQaEvents splits a buffer into events; reduceAnswer folds them into
// one answer as the chat view shows it. Both are pure.

export type QaStatusState = "matching" | "grounding" | "generating";
export type QaGrounding = "ok" | "partial" | "unavailable" | "trusted";
export type QaContextData = { endpoint?: string | null; grounded: string[]; grounding: QaGrounding };
export type QaSqlData = { sql: string; trusted: boolean; trusted_question?: string | null; parameters: QaParameter[]; tables_used: string[] };
export type QaResultData = { fetch: "browser"; warehouse_id?: string | null; max_rows: number };
export type QaDoneData = { message_id: string; status: QaMessage["status"]; explanation?: string | null };
export type QaErrorData = { error_code: string; message: string };

export type QaEvent =
  | { type: "status"; data: { state: QaStatusState } }
  | { type: "context"; data: QaContextData }
  | { type: "sql"; data: QaSqlData }
  | { type: "result"; data: QaResultData }
  | { type: "chart"; data: QaChart }
  | { type: "done"; data: QaDoneData }
  | { type: "error"; data: QaErrorData };

const TYPES = new Set<QaEvent["type"]>(["status", "context", "sql", "result", "chart", "done", "error"]);

/** Every complete named event in `buffer`; the incomplete tail comes back as `rest`. Unknown and malformed events are skipped. */
export function parseQaEvents(buffer: string): { events: QaEvent[]; rest: string } {
  const blocks = buffer.replace(/\r\n/g, "\n").split("\n\n");
  const rest = blocks.pop() ?? "";
  const events: QaEvent[] = [];
  for (const block of blocks) {
    let type = "message";
    const data: string[] = [];
    for (const line of block.split("\n")) {
      if (line.startsWith("event:")) type = line.slice(6).trim();
      else if (line.startsWith("data:")) data.push(line.slice(5).replace(/^ /, ""));
    }
    if (!TYPES.has(type as QaEvent["type"]) || data.length === 0) continue;
    try {
      events.push({ type, data: JSON.parse(data.join("\n")) } as QaEvent);
    } catch {
      // A malformed event is skipped; the stream goes on.
    }
  }
  return { events, rest };
}

/** Where the browser runs the answer's SQL (the result event, or the space's warehouse for an old answer). */
export type AnswerFetch = { warehouseId: string | null; maxRows: number };

/** One question and its answer as the chat view shows it, streaming or loaded. */
export type Answer = {
  /** Stable key in the list: the message id once known, else a local one. */
  key: string;
  messageId: string | null;
  question: string;
  streaming: boolean;
  state: QaStatusState | null;
  context: QaContextData | null;
  sql: string | null;
  trusted: boolean;
  trustedQuestion: string | null;
  parameters: QaParameter[];
  tablesUsed: string[];
  fetch: AnswerFetch | null;
  chart: QaChart | null;
  status: QaMessage["status"] | null;
  explanation: string | null;
  error: QaErrorData | null;
  feedback: QaFeedback | null;
  /** Live answers run their SQL on the result event; loaded ones only on request (results are never stored). */
  autoRun: boolean;
};

/** A question just sent, before any event. */
export function startAnswer(key: string, question: string): Answer {
  return {
    key,
    messageId: null,
    question,
    streaming: true,
    state: null,
    context: null,
    sql: null,
    trusted: false,
    trustedQuestion: null,
    parameters: [],
    tablesUsed: [],
    fetch: null,
    chart: null,
    status: null,
    explanation: null,
    error: null,
    feedback: null,
    autoRun: true,
  };
}

/** Folds one event into the answer. An error ends it as failed, whatever came before. */
export function reduceAnswer(answer: Answer, event: QaEvent): Answer {
  switch (event.type) {
    case "status":
      return { ...answer, state: event.data.state };
    case "context":
      return { ...answer, context: event.data };
    case "sql":
      return {
        ...answer,
        sql: event.data.sql,
        trusted: event.data.trusted,
        trustedQuestion: event.data.trusted_question ?? null,
        parameters: event.data.parameters ?? [],
        tablesUsed: event.data.tables_used ?? [],
      };
    case "result":
      return { ...answer, fetch: { warehouseId: event.data.warehouse_id ?? null, maxRows: event.data.max_rows } };
    case "chart":
      return { ...answer, chart: event.data };
    case "done":
      if (answer.error) return { ...answer, streaming: false, messageId: event.data.message_id };
      return { ...answer, streaming: false, state: null, messageId: event.data.message_id, status: event.data.status, explanation: event.data.explanation ?? null };
    case "error":
      return { ...answer, streaming: false, state: null, status: "failed", error: event.data };
    default:
      return answer;
  }
}

/** The stream ended without done or error. */
export function endAnswer(answer: Answer): Answer {
  if (!answer.streaming) return answer;
  return reduceAnswer(answer, { type: "error", data: { error_code: "TEMPORARILY_UNAVAILABLE", message: "The answer stopped before it finished. Ask again." } });
}

/** A stored message of a loaded conversation; its SQL runs on the space's warehouse when asked to. */
export function answerFromMessage(m: QaMessage, fetch: AnswerFetch): Answer {
  return {
    key: m.id,
    messageId: m.id,
    question: m.question,
    streaming: false,
    state: null,
    context: null,
    sql: m.sql ?? null,
    trusted: m.trusted,
    trustedQuestion: m.trusted_question ?? null,
    parameters: m.parameters ?? [],
    tablesUsed: m.tables_used ?? [],
    fetch: m.sql ? fetch : null,
    chart: m.chart ?? null,
    status: m.status,
    explanation: m.explanation ?? null,
    error: m.status === "failed" ? { error_code: "FAILED", message: m.error_message ?? "The answer failed." } : null,
    feedback: m.feedback ?? null,
    autoRun: false,
  };
}

/**
 * The stored messages of a conversation followed by the answers asked in
 * this view. A live answer replaces its stored copy (same message id); one
 * that ended without an id (an error mid-answer) hides the newest stored
 * message with its question, so it is not shown twice.
 */
export function mergeAnswers(stored: readonly QaMessage[], live: readonly Answer[], fetch: AnswerFetch): Answer[] {
  const ids = new Set(live.map((a) => a.messageId).filter((id): id is string => id !== null));
  const unmatched = live.filter((a) => a.messageId === null && !a.streaming).map((a) => a.question);
  const kept = stored.filter((m) => !ids.has(m.id));
  for (const question of unmatched) {
    const at = kept.map((m) => m.question).lastIndexOf(question);
    if (at >= 0) kept.splice(at, 1);
  }
  return [...kept.map((m) => answerFromMessage(m, fetch)), ...live];
}
