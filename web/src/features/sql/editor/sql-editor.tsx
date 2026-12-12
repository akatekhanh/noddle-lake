"use client";

import { Play, Square, TextSelect } from "lucide-react";
import { useId, useImperativeHandle, useLayoutEffect, useMemo, useRef, useState, type ChangeEvent, type KeyboardEvent, type Ref } from "react";
import { Button, cn } from "@/components/kit";
import { CompletionList, optionId } from "./completion-list";
import { HighlightLayer } from "./highlight-layer";
import { tokenize } from "./sql-lexer";
import { lineSpan, splitStatements, statementAt } from "./statements";
import type { Defaults } from "./suggestions";
import { useSqlCompletion } from "./use-sql-completion";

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
  textareaRef?: Ref<HTMLTextAreaElement>;
  /** The tab's default catalog and schema, for completing unqualified names. */
  defaults?: Defaults;
  /** False while the target is not known yet (warehouses loading): Run waits. */
  ready?: boolean;
};

const IS_MAC = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform);
const LINE = 20;
const PAD = 8;
const TEXT = "m-0 border-0 px-2 py-2 font-mono text-[13px] leading-5 whitespace-pre [tab-size:4]";
const NO_DEFAULTS: Defaults = { catalog: "", schema: "" };

/** Width of the completion list (Tailwind w-72). */
const LIST_WIDTH = 288;
let charWidthCache = 0;

/** Width of one character of the editor font, measured once (positions the completion list). */
function charWidthIn(container: HTMLElement | null): number {
  if (charWidthCache > 0 || !container) return charWidthCache || 7.8;
  const probe = document.createElement("span");
  probe.className = TEXT;
  probe.style.cssText = "position:absolute;visibility:hidden;padding:0";
  probe.textContent = "0".repeat(20);
  container.appendChild(probe);
  const width = probe.getBoundingClientRect().width / 20;
  probe.remove();
  if (width > 0) charWidthCache = width;
  return width > 0 ? width : 7.8;
}

/**
 * SQL editor: a transparent textarea over a highlighted copy of its text,
 * with line numbers. Cmd/Ctrl+Enter runs the selection, else the statement
 * at the cursor (statements split on top-level semicolons); names complete
 * from the catalog as you type a name or a dot, or on Ctrl+Space.
 */
export function SqlEditor({ value, onChange, onRun, onCancel, running, cancelling = false, hint, placeholder, textareaRef, defaults = NO_DEFAULTS, ready = true }: Props) {
  const area = useRef<HTMLTextAreaElement>(null);
  const layer = useRef<HTMLPreElement>(null);
  const gutter = useRef<HTMLDivElement>(null);
  const listId = useId();
  useImperativeHandle(textareaRef, () => area.current!, []);

  const [cursor, setCursor] = useState(0);
  const [selection, setSelection] = useState("");
  // Scroll offsets, box height and character width, read in event handlers for placing the completion list.
  const [box, setBox] = useState({ top: 0, left: 0, height: 160, width: 0, charWidth: 7.8 });
  const measure = (element: HTMLTextAreaElement) =>
    setBox({ top: element.scrollTop, left: element.scrollLeft, height: element.clientHeight, width: element.clientWidth, charWidth: charWidthIn(element.parentElement) });
  const pendingCursor = useRef<number | null>(null);

  const tokens = useMemo(() => tokenize(value), [value]);
  const statements = useMemo(() => splitStatements(value, tokens), [value, tokens]);
  const current = statementAt(statements, cursor);
  const lines = useMemo(() => value.split("\n").length, [value]);
  const span = current && statements.length > 1 ? lineSpan(value, current) : null;

  const completion = useSqlCompletion(defaults, ({ value: next, cursor: at }) => {
    pendingCursor.current = at;
    onChange(next);
  });

  useLayoutEffect(() => {
    const element = area.current;
    if (element && pendingCursor.current !== null) {
      element.setSelectionRange(pendingCursor.current, pendingCursor.current);
      setCursor(pendingCursor.current);
      pendingCursor.current = null;
    }
  }, [value]);

  /** What Run and Cmd/Ctrl+Enter run right now. */
  const runnable = () => {
    if (selection.trim()) return selection.trim();
    if (statements.length <= 1) return statements[0]?.text ?? "";
    return current?.text ?? "";
  };
  const run = () => {
    const text = runnable();
    if (ready && !running && text !== "") onRun(text);
  };

  const track = () => {
    const element = area.current;
    if (!element) return;
    setCursor(element.selectionStart);
    setSelection(element.value.slice(element.selectionStart, element.selectionEnd));
  };

  const onInput = (event: ChangeEvent<HTMLTextAreaElement>) => {
    const native = event.nativeEvent as InputEvent;
    const typed = native.inputType === "insertText" ? native.data : null;
    onChange(event.target.value);
    setCursor(event.target.selectionStart);
    setSelection("");
    completion.onEdited(event.target.value, event.target.selectionStart, typed);
    measure(event.target);
  };

  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
      event.preventDefault();
      completion.close();
      run();
      return;
    }
    if (event.key === " " && event.ctrlKey) measure(event.currentTarget);
    if (completion.onKeyDown(event)) return;
    // Moving the caret sideways leaves the name being completed.
    if (["ArrowLeft", "ArrowRight", "Home", "End", "PageUp", "PageDown"].includes(event.key)) completion.close();
  };

  const onScroll = () => {
    const element = area.current;
    if (!element) return;
    if (layer.current) {
      layer.current.scrollTop = element.scrollTop;
      layer.current.scrollLeft = element.scrollLeft;
    }
    if (gutter.current) gutter.current.scrollTop = element.scrollTop;
    measure(element);
  };

  const caret = (() => {
    const context = completion.context;
    if (!context) return { left: 0, top: 0, above: false };
    const before = value.slice(0, context.from);
    const line = before.split("\n").length - 1;
    const column = before.length - before.lastIndexOf("\n") - 1;
    const y = PAD + line * LINE - box.top;
    const above = y > box.height / 2;
    // Keep the list (w-72, at most the box less 1rem) inside the editor on narrow screens.
    const listWidth = Math.min(LIST_WIDTH, box.width - 16);
    const x = PAD + column * box.charWidth - box.left;
    const left = box.width > 0 ? Math.min(x, box.width - listWidth - 8) : x;
    return { left: Math.max(0, left), top: above ? y : y + LINE, above };
  })();

  const position = statements.length > 1 && current ? `Statement ${statements.indexOf(current) + 1} of ${statements.length}` : null;
  const activeOption = completion.visible && completion.items.length > 0 ? optionId(listId, completion.active) : undefined;

  return (
    <div className="flex flex-col gap-2">
      <label htmlFor="sql-editor" className="sr-only">
        SQL
      </label>
      <div className="flex rounded-md border border-border bg-surface focus-within:border-accent">
        <div ref={gutter} aria-hidden className="w-10 shrink-0 overflow-hidden rounded-l-md border-r border-border bg-subtle py-2 select-none">
          {Array.from({ length: lines }, (_, index) => (
            <div
              key={index}
              className={cn(
                "h-5 border-l-2 pr-2 text-right font-mono text-[11px] leading-5 text-muted tabular-nums",
                span && index >= span.first && index <= span.last ? "border-accent text-ink" : "border-transparent",
              )}
            >
              {index + 1}
            </div>
          ))}
        </div>
        <div className="relative min-w-0 flex-1">
          <HighlightLayer ref={layer} tokens={tokens} className={cn(TEXT, "pointer-events-none absolute inset-0 overflow-hidden text-foreground")} />
          <textarea
            id="sql-editor"
            ref={area}
            rows={8}
            wrap="off"
            spellCheck={false}
            autoCapitalize="off"
            autoCorrect="off"
            autoComplete="off"
            aria-autocomplete="list"
            aria-controls={completion.visible ? listId : undefined}
            aria-activedescendant={activeOption}
            placeholder={placeholder ?? "SELECT * FROM my_mart LIMIT 100"}
            value={value}
            onChange={onInput}
            onKeyDown={onKeyDown}
            onKeyUp={track}
            onSelect={track}
            onMouseUp={() => {
              completion.close();
              track();
            }}
            onScroll={onScroll}
            onBlur={completion.close}
            className={cn(
              TEXT,
              "relative block min-h-40 w-full resize-y overflow-auto bg-transparent text-transparent caret-ink outline-none placeholder:text-muted",
            )}
          />
          {completion.visible ? (
            <CompletionList
              id={listId}
              items={completion.items}
              active={completion.active}
              loading={completion.loading}
              position={caret}
              onPick={(item) => area.current && completion.accept(item, area.current.value, area.current.selectionStart)}
              onHover={completion.setActive}
            />
          ) : null}
        </div>
      </div>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <p className="text-xs text-muted">
          {hint} <kbd className="rounded border border-border px-1 font-mono text-[11px]">{IS_MAC ? "Cmd" : "Ctrl"}+Enter</kbd> runs{" "}
          {selection.trim() ? "the selection" : statements.length > 1 ? "the statement at the cursor" : "it"};{" "}
          <kbd className="rounded border border-border px-1 font-mono text-[11px]">Ctrl+Space</kbd> suggests names.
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
