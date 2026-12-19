"use client";

import { Eraser, Send, Sparkles, Square, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { Button, ErrorBanner, IconTile, Kbd, Skeleton, Textarea } from "@/components/kit";
import { useWorkspaceProduct, useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { useServingEndpoints } from "@/features/ai/queries";
import { useAiFunctionSettings } from "@/features/settings/ai-functions/queries";
import { AssistantAnswer, type SqlActions } from "./assistant-answer";
import type { AssistantRequest } from "./assistant-client";
import { assistantBlock, parseInput, slashSuggestions } from "./assistant-model";
import { useAssistant } from "./use-assistant";

/** An ask started outside the panel: "Fix with assistant" on an error, "Explain" on a selection. */
export type AssistantAsk = { id: number; mode: "fix" | "explain"; sql: string; error?: string };

export type AssistantPanelProps = {
  /** The tab's SQL and the editor's selection (empty: none). */
  editorSql: string;
  selection: string;
  /** The tab's default catalog and schema (empty: none). */
  catalog: string;
  schema: string;
  /** The error of the tab's last failed run, for /fix. */
  lastError: string | null;
  pending: AssistantAsk | null;
  actions: Pick<SqlActions, "onInsert" | "onReplace" | "onRun">;
  onClose: () => void;
};

/**
 * The SQL editor's assistant (business-spec ai.sql_assistant): a side
 * panel that chats with the workspace's chat default endpoint through the
 * AI gateway as the caller, grounded in the tables the caller may browse.
 * Proposed SQL is inserted, replaces the selection after a diff preview,
 * or runs - each only on the user's click. Shown disabled with the reason
 * without the AI platform, a chat default or CAN_QUERY on it.
 */
export function AssistantPanel(props: AssistantPanelProps) {
  const products = useWorkspaceProduct();
  const aiEnabled = products?.enabled.includes("ai") ?? false;
  return (
    <section aria-label="Assistant" className="flex h-full min-h-0 flex-col gap-3 p-3">
      <header className="flex items-center gap-2">
        <IconTile icon={Sparkles} size="sm" />
        <h2 className="flex-1 text-sm font-semibold text-ink">Assistant</h2>
        <Button size="xs" variant="ghost" iconOnly icon={X} aria-label="Close assistant" onClick={props.onClose} />
      </header>
      {aiEnabled ? <Conversation {...props} /> : <Blocked reason={assistantBlock({ aiEnabled, chatEndpoint: null, endpoints: [] }) ?? ""} />}
    </section>
  );
}

function Blocked({ reason }: { reason: string }) {
  return (
    <p role="note" className="rounded-md border border-border bg-subtle px-3 py-2 text-xs text-foreground">
      {reason}
    </p>
  );
}

function Conversation({ editorSql, selection, catalog, schema, lastError, pending, actions }: AssistantPanelProps) {
  const { workspace } = useWorkspaceRoute();
  const settings = useAiFunctionSettings(workspace.id);
  const endpoints = useServingEndpoints();
  const chat = useAssistant(workspace.name);
  const [draft, setDraft] = useState("");
  const [hint, setHint] = useState<string | null>(null);
  const chatEndpoint = settings.data?.chat_endpoint ?? null;
  const loading = settings.isPending || endpoints.isPending;
  const failure = settings.error ?? endpoints.error;
  const block = loading || failure ? null : assistantBlock({ aiEnabled: true, chatEndpoint, endpoints: endpoints.data });
  const usable = !loading && !failure && block === null && chatEndpoint !== null;

  const context: AssistantRequest["context"] = { ...(catalog ? { catalog } : {}), ...(schema ? { schema } : {}) };
  const scoped = selection.trim() || editorSql.trim();

  const ask = (label: string, request: Omit<AssistantRequest, "endpoint" | "context">) => {
    if (!chatEndpoint) return;
    setHint(null);
    void chat.ask(label, { ...request, context, endpoint: chatEndpoint });
  };

  /** The composer's text: a slash command, else a chat question about the editor's SQL. */
  const send = () => {
    const text = draft.trim();
    if (!usable || chat.streaming || text === "") return;
    const { mode, rest } = parseInput(text);
    if ((mode === "fix" || mode === "explain" || mode === "optimize") && !scoped) return setHint("Write or select a statement in the editor first.");
    if (mode === "fix" && !(rest || lastError)) return setHint("Run the statement first, or describe the problem after /fix.");
    if ((mode === "generate" || mode === "chat") && !rest) return setHint("Say what the query should return, e.g. /generate top 10 customers by revenue.");
    setDraft("");
    if (mode === "fix") ask(text, { mode, sql: scoped, error_message: rest || lastError || "" });
    else if (mode === "explain" || mode === "optimize") ask(text, { mode, sql: scoped });
    else if (mode === "generate") ask(text, { mode, question: rest });
    else ask(text, { mode: "chat", question: rest, ...(editorSql.trim() ? { sql: editorSql } : {}) });
  };

  // Asks from outside the panel, each once, when the assistant is usable.
  // Sent from a timer (not the effect body); it is marked done only once
  // sent, so a strict-mode re-run of the effect still sends it once.
  const handled = useRef<number | null>(null);
  useEffect(() => {
    if (!pending || !usable || handled.current === pending.id) return;
    const timer = setTimeout(() => {
      handled.current = pending.id;
      if (pending.mode === "fix") ask(`Fix with assistant: ${firstLine(pending.error ?? "")}`, { mode: "fix", sql: pending.sql, error_message: pending.error ?? "" });
      else ask("Explain the selection", { mode: "explain", sql: pending.sql });
    }, 0);
    return () => clearTimeout(timer);
    // `ask` reads the latest render's state; re-running on its identity would repeat the ask.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pending, usable]);

  if (loading) return <Skeleton className="h-40 w-full" />;
  if (failure) return <ErrorBanner error={failure} onRetry={() => void (settings.error ? settings.refetch() : endpoints.refetch())} />;
  if (block) return <Blocked reason={block} />;

  const sqlActions: SqlActions = { ...actions, selection, current: editorSql };
  const suggestions = slashSuggestions(draft);
  return (
    <div className="flex min-h-0 flex-1 flex-col gap-3">
      <div className="flex items-center justify-between gap-2 text-[11px] text-muted">
        <span>
          Answers from <span className="font-medium text-foreground">{chatEndpoint}</span>; never run by themselves.
        </span>
        <Button size="xs" variant="ghost" icon={Eraser} onClick={chat.clear} disabled={chat.turns.length === 0}>
          Clear
        </Button>
      </div>
      {chat.turns.length === 0 ? (
        <p className="text-xs text-muted">Ask about your data, or type / for /fix, /explain, /optimize and /generate. The assistant sees only tables you can browse - names, types and comments, never rows.</p>
      ) : (
        <ol aria-label="Assistant conversation" aria-live="polite" className="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto">
          {chat.turns.map((turn) => (
            <li key={turn.id} aria-label={turn.role === "user" ? "You" : "Assistant"} className={turn.role === "user" ? "self-end max-w-[90%]" : "w-full"}>
              {turn.role === "user" ? (
                <p className="rounded-lg bg-ink px-3 py-1.5 text-[13px] whitespace-pre-wrap text-surface">{turn.content}</p>
              ) : (
                <AssistantAnswer turn={turn} actions={sqlActions} />
              )}
            </li>
          ))}
        </ol>
      )}
      <form
        className="flex flex-col gap-1.5"
        onSubmit={(event) => {
          event.preventDefault();
          send();
        }}
      >
        <label htmlFor="assistant-message" className="sr-only">
          Message to the assistant
        </label>
        <Textarea
          id="assistant-message"
          rows={3}
          value={draft}
          autoFocus
          placeholder="Ask, or type / for commands. Enter sends, Shift+Enter adds a line."
          onChange={(e) => {
            setDraft(e.target.value);
            setHint(null);
          }}
          onKeyDown={(event) => {
            if (event.key === "Enter" && !event.shiftKey) {
              event.preventDefault();
              send();
            }
          }}
        />
        {suggestions.length > 0 ? (
          <ul aria-label="Commands" className="flex flex-col rounded-md border border-border bg-surface py-1">
            {suggestions.map((c) => (
              <li key={c.name}>
                <button type="button" className="flex w-full gap-2 px-2 py-1 text-left text-xs hover:bg-subtle" onClick={() => setDraft(`/${c.name} `)}>
                  <span className="font-mono text-ink">/{c.name}</span>
                  <span className="text-muted">{c.hint}</span>
                </button>
              </li>
            ))}
          </ul>
        ) : null}
        {hint ? (
          <p role="status" className="text-xs text-muted">
            {hint}
          </p>
        ) : null}
        <div className="flex items-center justify-end gap-2">
          <span className="mr-auto text-[11px] text-muted">
            <Kbd keys={["Mod", "I"]} /> toggles
          </span>
          {chat.streaming ? (
            <Button size="sm" icon={Square} onClick={chat.stop}>
              Stop
            </Button>
          ) : null}
          <Button size="sm" type="submit" variant="primary" icon={Send} disabled={chat.streaming || draft.trim() === ""}>
            Send
          </Button>
        </div>
      </form>
    </div>
  );
}

function firstLine(text: string): string {
  const line = text.split("\n")[0] ?? "";
  return line.length > 80 ? `${line.slice(0, 80)}...` : line;
}
