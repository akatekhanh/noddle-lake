"use client";

import { Braces, Columns3, Folder, Gauge, Library, Lock, MessageSquareText, Play, Square, Table2, TextSelect, Type, Variable, type LucideIcon } from "lucide-react";
import { useEffect, useId, useImperativeHandle, useLayoutEffect, useMemo, useRef, useState, type ReactNode, type Ref } from "react";
import { Button } from "@/components/kit";
import { useAccessResolver } from "../access/use-table-access";
import type { AccessSummary } from "./codemirror/access-lint";
import type { SqlEditorInstance } from "./codemirror/create-editor";
import { AccessBadge } from "./access-badge";
import { AiCostBadge } from "./ai-cost-badge";
import { aiCallsIn } from "./ai-functions";
import { tokenize } from "./sql-lexer";
import { runnableText, splitStatements, statementAt } from "./statements";
import type { Defaults, SuggestionKind } from "./suggestions";
import { useCatalogMetadata } from "./use-catalog-metadata";

/** What the workbench can do with the editor from outside. */
export type SqlEditorHandle = {
  /** Inserts `text` at the cursor (over the selection); false while the editor is still loading. */
  insert: (text: string) => boolean;
  /** Inserts `text` after the selection (at the cursor), on a line of its own; false while loading. */
  insertAfter: (text: string) => boolean;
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
  /** The selected text changed (empty: none). */
  onSelect?: (selected: string) => void;
  /** Shows "Explain" next to "Run selection" (the SQL assistant). */
  onExplain?: (selected: string) => void;
  /** More toolbar buttons, before the badges (the assistant toggle). */
  actions?: ReactNode;
};

const IS_MAC = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform);
const NO_DEFAULTS: Defaults = { catalog: "", schema: "" };
const DEFAULT_PLACEHOLDER = "SELECT * FROM my_mart LIMIT 100";
const ICONS: Record<SuggestionKind, LucideIcon> = {
  catalog: Library,
  schema: Folder,
  table: Table2,
  column: Columns3,
  measure: Gauge,
  keyword: Type,
  function: Braces,
  argument: Variable,
};
const KBD = "rounded border border-border px-1 font-mono text-[11px]";
const NO_ISSUES: AccessSummary = { errors: 0, warnings: 0, messages: [] };

/**
 * SQL editor on CodeMirror 6 (ADR-033), loaded as its own chunk. Cmd/Ctrl+Enter
 * runs the selection, else the statement at the cursor (statements split on
 * top-level semicolons); names complete from the catalog as you type a name
 * or a dot, or on Ctrl+Space. Undo, multi-cursor, folding, search (Cmd/Ctrl+F)
 * and bracket matching come from CodeMirror. Tables the caller cannot
 * resolve or use are marked as they type (access cues); Run still sends the
 * statement - the server decides - and shows how many cues there are.
 */
export function SqlEditor({ value, onChange, onRun, onCancel, running, cancelling = false, hint, placeholder, editorRef, defaults = NO_DEFAULTS, ready = true, onSelect, onExplain, actions }: Props) {
  const host = useRef<HTMLDivElement>(null);
  const icons = useRef<HTMLDivElement>(null);
  const editor = useRef<SqlEditorInstance | null>(null);
  const hintId = useId();
  const [loaded, setLoaded] = useState(false);
  const [cursor, setCursor] = useState(0);
  const [selection, setSelection] = useState("");
  const catalog = useCatalogMetadata();
  const resolve = useAccessResolver();
  const [access, setAccess] = useState<AccessSummary>(NO_ISSUES);

  const statements = useMemo(() => splitStatements(value, tokenize(value)), [value]);
  const current = statementAt(statements, cursor);
  const canRun = ready && !running;
  // AI functions in what Run would send (strings and comments do not count).
  const runnable = runnableText(statements, cursor, selection);
  const aiCalls = useMemo(() => aiCallsIn(tokenize(runnable)), [runnable]);

  // The editor is created once; its callbacks read the latest props through this ref.
  const latest = useRef({ value, placeholder, defaults, onChange, onRun, canRun, onSelect });
  useLayoutEffect(() => {
    latest.current = { value, placeholder, defaults, onChange, onRun, canRun, onSelect };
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
            latest.current.onSelect?.(selected);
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
          access: {
            context: () => {
              const { defaults: d } = latest.current;
              return d.marts ? null : { catalog: d.catalog, schema: d.schema };
            },
            resolve,
            onSummary: setAccess,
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
  }, [catalog, hintId, resolve]);

  // A new default catalog or schema changes what short names mean (marts: no cues at all).
  const lintKey = defaults.marts ? "marts" : `${defaults.catalog}.${defaults.schema}`;
  useEffect(() => editor.current?.relint(), [lintKey, loaded]);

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
      insertAfter: (text) => {
        const view = editor.current?.view;
        if (!view) return false;
        const at = view.state.selection.main.to;
        const prefix = at === 0 || view.state.sliceDoc(at - 1, at) === "\n" ? "" : "\n";
        view.dispatch({ changes: { from: at, insert: prefix + text }, selection: { anchor: at + prefix.length + text.length }, scrollIntoView: true, userEvent: "input.paste" });
        view.focus();
        return true;
      },
      focus: () => editor.current?.focus(),
    }),
    [],
  );

  const run = () => {
    if (canRun && runnable !== "") onRun(runnable);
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
          <Lock data-kind="locked" aria-hidden />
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
          {selection.trim() && onExplain ? (
            <Button icon={MessageSquareText} onClick={() => onExplain(selection.trim())}>
              Explain
            </Button>
          ) : null}
          {actions}
          <AiCostBadge functions={aiCalls} marts={Boolean(defaults.marts)} />
          {defaults.marts ? null : <AccessBadge summary={access} />}
          <Button variant="primary" icon={Play} loading={running} disabled={value.trim() === "" || !ready} onClick={run}>
            Run
          </Button>
        </div>
      </div>
    </div>
  );
}
