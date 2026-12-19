"use client";

import { Sparkles } from "lucide-react";
import { useCallback, useEffect, useRef, useState, type RefObject } from "react";
import { Kbd } from "@/components/kit";
import { GatedButton } from "@/components/patterns";
import { useWorkspaceProduct } from "@/consoles/workspace/workspace-context";
import type { SqlEditorHandle } from "../editor/sql-editor";
import { AssistantPanel, type AssistantAsk } from "./assistant-panel";

type Options = {
  editor: RefObject<SqlEditorHandle | null>;
  /** The active tab's id, SQL, default catalog and schema. */
  tabId: string;
  sql: string;
  catalog: string;
  schema: string;
  /** The error of the tab's last failed run (null: none), for /fix. */
  lastError: string | null;
  /** Replaces the tab's whole SQL. */
  onReplaceAll: (sql: string) => void;
  /** Runs `sql` in a new query tab - only ever on the user's click. */
  onRun: (sql: string) => void;
};

/** True for Cmd+I (Ctrl+I elsewhere) without other modifiers. */
export function isToggleKey(e: Pick<KeyboardEvent, "key" | "metaKey" | "ctrlKey" | "shiftKey" | "altKey">): boolean {
  return (e.metaKey || e.ctrlKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "i";
}

/**
 * The SQL workbench's assistant: the toolbar toggle (Cmd+I), "Explain" on a
 * selection, "Fix with assistant" on a failed statement, and the side
 * panel. The toggle is disabled with the reason without the AI platform.
 */
export function useSqlAssistant({ editor, tabId, sql, catalog, schema, lastError, onReplaceAll, onRun }: Options) {
  const products = useWorkspaceProduct();
  const aiEnabled = products?.enabled.includes("ai") ?? false;
  // Until the workspace's products load, the toggle says it is checking rather than "needs the AI platform".
  const checking = products?.known === false;
  const [open, setOpen] = useState(false);
  // The selection of the active tab's editor (a tab switch recreates the editor).
  const [selected, setSelected] = useState({ tab: tabId, text: "" });
  const selection = selected.tab === tabId ? selected.text : "";
  const [pending, setPending] = useState<AssistantAsk | null>(null);
  const asks = useRef(0);

  useEffect(() => {
    if (!aiEnabled) return;
    const onKey = (e: KeyboardEvent) => {
      if (!isToggleKey(e)) return;
      e.preventDefault();
      e.stopPropagation();
      setOpen((v) => !v);
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [aiEnabled]);

  const start = useCallback((ask: Omit<AssistantAsk, "id">) => {
    asks.current += 1;
    setPending({ ...ask, id: asks.current });
    setOpen(true);
  }, []);

  const explain = useCallback((selected: string) => start({ mode: "explain", sql: selected }), [start]);
  const fix = useCallback((failed: string, error: string) => start({ mode: "fix", sql: failed, error }), [start]);

  const toggle = (
    <GatedButton
      allowed={aiEnabled}
      checking={checking}
      reason="The SQL assistant needs the AI platform in this workspace."
      icon={Sparkles}
      aria-pressed={open}
      onClick={() => setOpen((v) => !v)}
      tooltip={
        <span className="flex items-center gap-1">
          Assistant <Kbd keys={["Mod", "I"]} inverted />
        </span>
      }
    >
      Assistant
    </GatedButton>
  );

  const panel =
    open && aiEnabled ? (
      <aside aria-label="SQL assistant" className="shrink-0 border-t border-border bg-surface md:w-96 md:border-t-0 md:border-l">
        <div className="md:sticky md:top-0 md:flex md:h-dvh md:flex-col">
          <AssistantPanel
            editorSql={sql}
            selection={selection}
            catalog={catalog}
            schema={schema}
            lastError={lastError}
            pending={pending}
            actions={{
              onInsert: (text) => {
                if (!editor.current?.insertAfter(text)) onReplaceAll(sql.trim() ? `${sql}\n${text}` : text);
              },
              onReplace: (text) => {
                if (selection.trim() && editor.current?.insert(text)) return;
                onReplaceAll(text);
              },
              onRun,
            }}
            onClose={() => setOpen(false)}
          />
        </div>
      </aside>
    ) : null;

  return {
    toggle,
    panel,
    onSelect: (text: string) => setSelected({ tab: tabId, text }),
    explain: aiEnabled ? explain : undefined,
    fix: aiEnabled ? fix : undefined,
  };
}
