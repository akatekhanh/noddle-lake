"use client";

import { Braces, Columns3, Folder, Library, Play, Square, Table2, TextSelect, Type, type LucideIcon } from "lucide-react";
import { useEffect, useId, useImperativeHandle, useLayoutEffect, useMemo, useRef, useState, type Ref } from "react";
import { Button } from "@/components/kit";
import type { SqlEditorInstance } from "./codemirror/create-editor";
import { tokenize } from "./sql-lexer";
import { runnableText, splitStatements, statementAt } from "./statements";
import type { Defaults, SuggestionKind } from "./suggestions";
import { useCatalogMetadata } from "./use-catalog-metadata";

/** What the workbench can do with the editor from outside. */
export type SqlEditorHandle = {
  /** Inserts `text` at the cursor (over the selection); false while the editor is still loading. */
  insert: (text: string) => boolean;
  focus: () => void;
};

type Props = {
  value: string;
  onChange: (value: string) => void;
  /** Runs `text`: the selection, the statement at the cursor, or the only statement. */
  onRun: (text: string) => void;
  onCancel?: () => void;
  running: boolean;
  cancelling?: boolean;
  /** One line under the editor saying what runs where. */
  hint: string;
  placeholder?: string;
  editorRef?: Ref<SqlEditorHandle>;
  /** The tab's default catalog and schema, for completing unqualified names. */
  defaults?: Defaults;
  /** False while the target is not known yet (warehouses loading): Run waits. */
  ready?: boolean;
};

const IS_MAC = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform);
const NO_DEFAULTS: Defaults = { catalog: "", schema: "" };
const DEFAULT_PLACEHOLDER = "SELECT * FROM my_mart LIMIT 100";
const ICONS: Record<SuggestionKind, LucideIcon> = {
  catalog: Library,
  schema: Folder,
  table: Table2,
  column: Columns3,
  keyword: Type,
  function: Braces,
};
const KBD = "rounded border border-border px-1 font-mono text-[11px]";

/**
 * SQL editor on CodeMirror 6 (ADR-033), loaded as its own chunk. Cmd/Ctrl+Enter
 * runs the selection, else the statement at the cursor (statements split on
 * top-level semicolons); names complete from the catalog as you type a name
 * or a dot, or on Ctrl+Space. Undo, multi-cursor, folding, search (Cmd/Ctrl+F)
 * and bracket matching come from CodeMirror.
 */
export function SqlEditor({ value, onChange, onRun, onCancel, running, cancelling = false, hint, placeholder, editorRef, defaults = NO_DEFAULTS, ready = true }: Props) {
  const host = useRef<HTMLDivElement>(null);
  const icons = useRef<HTMLDivElement>(null);
  const editor = useRef<SqlEditorInstance | null>(null);
  const hintId = useId();
  const [loaded, setLoaded] = useState(false);
  const [cursor, setCursor] = useState(0);
  const [selection, setSelection] = useState("");
  const catalog = useCatalogMetadata();

  const statements = useMemo(() => splitStatements(value, tokenize(value)), [value]);
  const current = statementAt(statements, cursor);
  const canRun = ready && !running;

  // The editor is created once; its callbacks read the latest props through this ref.
  const latest = useRef({ value, placeholder, defaults, onChange, onRun, canRun });
  useLayoutEffect(() => {
    latest.current = { value, placeholder, defaults, onChange, onRun, canRun };
  });

  useEffect(() => {
    let cancelled = false;
    let created: SqlEditorInstance | null = null;
    void import("./codemirror/create-editor").then(({ createSqlEditor }) => {
      if (cancelled || !host.current) return;
      const now = latest.current;
      created = createSqlEditor(
        host.current,
        { doc: now.value, placeholder: now.placeholder ?? DEFAULT_PLACEHOLDER, label: "SQL", id: "sql-editor", describedBy: hintId },
        {
          onDoc: (text) => latest.current.onChange(text),
          onSelection: (at, selected) => {
            setCursor(at);
            setSelection(selected);
          },
          onRun: (text) => {
            if (latest.current.canRun) latest.current.onRun(text);
          },
          completion: {
            defaults: () => latest.current.defaults,
            metadata: catalog.metadata,
            load: catalog.load,
            icon: (kind) => icons.current?.querySelector(`[data-kind="${kind}"]`)?.cloneNode(true) ?? null,
          },
        },
      );
      editor.current = created;
      setLoaded(true);
    });
    return () => {
      cancelled = true;
      created?.destroy();
      editor.current = null;
    };
  }, [catalog, hintId]);

  // Text changed from outside (schema browser insert without the editor, a restored tab).
  useEffect(() => editor.current?.setDoc(value), [value, loaded]);
  useEffect(() => editor.current?.setPlaceholder(placeholder ?? DEFAULT_PLACEHOLDER), [placeholder, loaded]);

  useImperativeHandle(
    editorRef,
    () => ({
      insert: (text) => {
        if (!editor.current) return false;
        editor.current.insert(text);
        return true;
      },
      focus: () => editor.current?.focus(),
    }),
    [],
  );

  const run = () => {
    const text = runnableText(statements, cursor, selection);
    if (canRun && text !== "") onRun(text);
  };

  const position = statements.length > 1 && current ? `Statement ${statements.indexOf(current) + 1} of ${statements.length}` : null;

  return (
    <div className="flex flex-col gap-2">
      <div className="relative min-w-0">
        <div ref={host} className="min-w-0" />
        {loaded ? null : (
          <pre aria-hidden className="m-0 min-h-40 overflow-hidden rounded-md border border-border bg-surface py-2 pr-2 pl-12 font-mono text-[13px] leading-5 whitespace-pre text-muted">
            {value || placeholder || DEFAULT_PLACEHOLDER}
          </pre>
        )}
        {/* Icon templates the completion list clones (kit icons, never rendered here). */}
        <div ref={icons} hidden>
          {Object.entries(ICONS).map(([kind, Icon]) => (
            <Icon key={kind} data-kind={kind} aria-hidden />
          ))}
        </div>
      </div>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <p id={hintId} className="text-xs text-muted">
          {hint} <kbd className={KBD}>{IS_MAC ? "Cmd" : "Ctrl"}+Enter</kbd> runs{" "}
          {selection.trim() ? "the selection" : statements.length > 1 ? "the statement at the cursor" : "it"};{" "}
          <kbd className={KBD}>Ctrl+Space</kbd> suggests names, <kbd className={KBD}>{IS_MAC ? "Cmd" : "Ctrl"}+F</kbd> searches.
          {position ? <span className="ml-1 text-ink">{position}.</span> : null}
        </p>
        <div className="flex items-center gap-2">
          {running && onCancel ? (
            <Button icon={Square} loading={cancelling} onClick={onCancel}>
              Cancel
            </Button>
          ) : null}
          {selection.trim() ? (
            <Button icon={TextSelect} disabled={running || !ready} onClick={() => onRun(selection.trim())}>
              Run selection
            </Button>
          ) : null}
          <Button variant="primary" icon={Play} loading={running} disabled={value.trim() === "" || !ready} onClick={run}>
            Run
          </Button>
        </div>
      </div>
    </div>
  );
}
