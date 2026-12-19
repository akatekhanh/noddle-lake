"use client";

import { Play, Plus, Replace } from "lucide-react";
import { useState } from "react";
import { Button, Dialog, ErrorBanner } from "@/components/kit";
import { lineDiff, segments } from "./assistant-model";
import type { AssistantTurn } from "./use-assistant";

/** What a proposed statement can do in the editor; every one is a user click. */
export type SqlActions = {
  /** The editor's selection (empty: none), what "Replace" replaces. */
  selection: string;
  /** The editor's whole text, what "Replace all" replaces. */
  current: string;
  onInsert: (sql: string) => void;
  onReplace: (sql: string) => void;
  onRun: (sql: string) => void;
};

const DIFF_CLASS = { same: "text-muted", removed: "bg-destructive/10 text-foreground", added: "bg-accent-soft text-foreground" };
const DIFF_MARK = { same: " ", removed: "-", added: "+" };

/** The replacement as a line diff, confirmed before anything changes. */
function DiffPreview({ before, after, scope, onConfirm, onClose }: { before: string; after: string; scope: string; onConfirm: () => void; onClose: () => void }) {
  const lines = lineDiff(before, after);
  return (
    <Dialog
      open
      onOpenChange={(open) => (open ? undefined : onClose())}
      size="lg"
      icon={Replace}
      title={`Replace ${scope}`}
      description="Removed lines are marked -, added lines +. Nothing changes until you replace."
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            Cancel
          </Button>
          <Button
            variant="primary"
            icon={Replace}
            onClick={() => {
              onConfirm();
              onClose();
            }}
          >
            Replace
          </Button>
        </>
      }
    >
      <pre aria-label="Proposed change" className="max-h-80 overflow-auto rounded-md border border-border bg-surface py-1 font-mono text-[12px] leading-5">
        {lines.map((line, i) => (
          <div key={i} data-diff={line.kind} className={`px-2 whitespace-pre ${DIFF_CLASS[line.kind]}`}>
            {DIFF_MARK[line.kind]} {line.text}
          </div>
        ))}
      </pre>
    </Dialog>
  );
}

function SqlBlock({ sql, ready, actions }: { sql: string; ready: boolean; actions: SqlActions }) {
  const [previewing, setPreviewing] = useState(false);
  const scope = actions.selection.trim() ? "selection" : "all";
  return (
    <figure className="flex flex-col gap-1">
      <pre aria-label="Proposed SQL" className="overflow-x-auto rounded-md border border-border bg-surface px-2 py-1.5 font-mono text-[12px] leading-5 whitespace-pre text-foreground">
        {sql}
      </pre>
      {ready ? (
        <figcaption className="flex flex-wrap gap-1">
          <Button size="xs" icon={Plus} onClick={() => actions.onInsert(sql)}>
            Insert
          </Button>
          <Button size="xs" icon={Replace} onClick={() => setPreviewing(true)}>
            {scope === "selection" ? "Replace selection" : "Replace all"}
          </Button>
          <Button size="xs" icon={Play} onClick={() => actions.onRun(sql)} tooltip="Runs it in a new query tab on the current target">
            Run
          </Button>
        </figcaption>
      ) : null}
      {previewing ? (
        <DiffPreview
          before={scope === "selection" ? actions.selection : actions.current}
          after={sql}
          scope={scope === "selection" ? "selection" : "the editor's SQL"}
          onConfirm={() => actions.onReplace(sql)}
          onClose={() => setPreviewing(false)}
        />
      ) : null}
    </figure>
  );
}

/** A grounding note: which tables the answer could see, or that it saw none. */
function Grounding({ turn }: { turn: AssistantTurn }) {
  const context = turn.context;
  if (!context || turn.mode === "complete") return null;
  const used = turn.done?.tables_used ?? [];
  const text =
    context.grounding === "unavailable" || context.grounded.length === 0
      ? "No table metadata was available to the assistant; check table and column names."
      : `Grounded in ${context.grounded.length} table${context.grounded.length === 1 ? "" : "s"} you can browse${used.length ? `; reads ${used.join(", ")}` : ""}.`;
  return (
    <p className="text-[11px] text-muted" title={context.grounded.join("\n")}>
      {text}
      {context.grounding === "partial" ? " Some metadata could not be read." : null}
    </p>
  );
}

/** One assistant answer: text, SQL blocks with their actions, the grounding note and any error. */
export function AssistantAnswer({ turn, actions }: { turn: AssistantTurn; actions: SqlActions }) {
  const parts = segments(turn.content);
  return (
    <div className="flex flex-col gap-1.5">
      {parts.length === 0 && turn.streaming ? <p className="text-[13px] text-muted">Thinking...</p> : null}
      {parts.map((part, i) =>
        part.kind === "sql" ? (
          <SqlBlock key={i} sql={part.text} ready={!turn.streaming && part.text.trim() !== ""} actions={actions} />
        ) : (
          <p key={i} className="text-[13px] whitespace-pre-wrap text-foreground">
            {part.text}
          </p>
        ),
      )}
      {turn.stopped ? <p className="text-[11px] text-muted">Stopped.</p> : null}
      {turn.error ? <ErrorBanner error={turn.error} /> : null}
      {turn.streaming ? null : <Grounding turn={turn} />}
    </div>
  );
}
