"use client";

import { useEffect, useState, type KeyboardEvent } from "react";
import { completionContext, type CompletionContext } from "./completion-context";
import { tokenize } from "./sql-lexer";
import { suggest, type Defaults, type Suggestion } from "./suggestions";
import { useCatalogMetadata } from "./use-catalog-metadata";

// Completion state of the SQL editor: when the popup opens (typing a name
// character or a dot, or Ctrl+Space), what it offers, keyboard navigation,
// and the text edit of accepting an item.

type Open = { context: CompletionContext; active: number };

/** Opens on a typed name character or dot; a bare word needs two letters outside a FROM clause. */
function worthOpening(context: CompletionContext): boolean {
  if (context.qualifiers.length > 0) return true;
  if (context.clause === "table") return true;
  return context.partial.length >= 2;
}

type Edit = { value: string; cursor: number };

export function useSqlCompletion(defaults: Defaults, apply: (edit: Edit) => void) {
  const { metadata, load } = useCatalogMetadata();
  const [open, setOpen] = useState<Open | null>(null);

  const result = open ? suggest(open.context, metadata, defaults) : null;
  const items = result?.items ?? [];
  const needsKey = JSON.stringify(result?.needs ?? []);
  const loading = (result?.needs.length ?? 0) > 0;
  const active = open ? Math.min(open.active, Math.max(0, items.length - 1)) : 0;

  useEffect(() => {
    const needs = JSON.parse(needsKey) as Parameters<typeof load>[0];
    if (needs.length > 0) load(needs);
  }, [needsKey, load]);

  const contextAt = (value: string, cursor: number) => completionContext(value, cursor, tokenize(value));

  /** After an edit: open, refresh or close the popup. `typed` is the inserted text of a typing input. */
  const onEdited = (value: string, cursor: number, typed: string | null) => {
    const startsList = typed !== null && typed.length === 1 && /[A-Za-z0-9_.$"]/.test(typed);
    if (!open && !startsList) return;
    const context = contextAt(value, cursor);
    if (!context || (!open && !worthOpening(context)) || (open && context.partial === "" && context.qualifiers.length === 0 && typed !== ".")) {
      setOpen(null);
      return;
    }
    setOpen({ context, active: 0 });
  };

  const accept = (item: Suggestion, value: string, cursor: number) => {
    if (!open) return;
    const from = open.context.from;
    apply({ value: `${value.slice(0, from)}${item.insert}${value.slice(cursor)}`, cursor: from + item.insert.length });
    setOpen(null);
  };

  /** Handles a key while the popup may be open; true when the key was used. */
  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>): boolean => {
    const target = event.currentTarget;
    if (event.key === " " && event.ctrlKey) {
      event.preventDefault();
      const context = contextAt(target.value, target.selectionStart);
      setOpen(context ? { context, active: 0 } : null);
      return true;
    }
    if (!open || items.length === 0 || event.metaKey || event.ctrlKey || event.altKey) {
      if (open && event.key === "Escape") {
        event.preventDefault();
        setOpen(null);
        return true;
      }
      return false;
    }
    switch (event.key) {
      case "ArrowDown":
      case "ArrowUp": {
        event.preventDefault();
        const step = event.key === "ArrowDown" ? 1 : -1;
        setOpen({ ...open, active: (active + step + items.length) % items.length });
        return true;
      }
      case "Enter":
      case "Tab":
        event.preventDefault();
        accept(items[active]!, target.value, target.selectionStart);
        return true;
      case "Escape":
        event.preventDefault();
        setOpen(null);
        return true;
      default:
        return false;
    }
  };

  return {
    visible: open !== null && (items.length > 0 || loading),
    context: open?.context ?? null,
    items,
    active,
    loading,
    setActive: (index: number) => open && setOpen({ ...open, active: index }),
    close: () => setOpen(null),
    onEdited,
    onKeyDown,
    accept,
  };
}
