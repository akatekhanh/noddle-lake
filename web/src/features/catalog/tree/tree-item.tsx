"use client";

import * as Tooltip from "@radix-ui/react-tooltip";
import { ArrowRightToLine, ChevronRight, Copy, ExternalLink } from "lucide-react";
import { useEffect, useRef, type KeyboardEvent, type MouseEvent, type ReactNode } from "react";
import { cn } from "@/components/kit";
import { TypeGlyph } from "@/features/sql/results/type-icon";
import { Highlight } from "./highlight";
import { useTree } from "./tree-context";
import { firstChildItem, parentItem } from "./tree-keyboard";
import { KIND_ICON, KIND_LABEL, type TreeNodeInfo } from "./tree-node";

type Props = {
  node: TreeNodeInfo;
  level: number;
  /** Catalog, schema and (in sql mode) table nodes have children loaded on expand. */
  expandable: boolean;
  /** Muted right-hand detail: a column's type. */
  detail?: string;
  /** Column type for the data-type icon (column nodes). */
  columnType?: string;
  /** Muted row (the system catalog). */
  muted?: boolean;
  /** The first item takes the tab stop when nothing is selected. */
  tabStop?: boolean;
  /** Part of the name to mark (the filter); defaults to the tree's filter. */
  match?: string;
  children?: ReactNode;
};

function Action({ label, icon: Icon, onClick }: { label: string; icon: typeof Copy; onClick: () => void }) {
  return (
    <button
      type="button"
      tabIndex={-1}
      aria-label={label}
      title={label}
      onClick={(event: MouseEvent) => {
        event.stopPropagation();
        onClick();
      }}
      className="flex size-6 items-center justify-center rounded text-muted hover:bg-border hover:text-ink"
    >
      <Icon aria-hidden className="size-3.5" />
    </button>
  );
}

/**
 * One node of the catalog tree: chevron, neutral type icon, sans-serif name
 * (cut to one line; the tooltip has the mono full name and the kind), a
 * muted detail on the right, and hover actions - Insert (sql mode), Copy
 * full name, Open in Catalog explorer (sql mode). Keys: Enter opens or
 * inserts, Shift+Enter inserts, Right/Left expand and collapse, Cmd/Ctrl+C
 * copies the full name.
 */
export function TreeItem({ node, level, expandable, detail, columnType, muted = false, tabStop = false, match, children }: Props) {
  const tree = useTree();
  const expanded = expandable && tree.isExpanded(node.id);
  const selected = tree.selectedId === node.id;
  const groupId = `${node.id}-group`;
  const row = useRef<HTMLDivElement>(null);
  const sql = tree.mode === "sql";

  // Keep the selected node in view in long trees.
  useEffect(() => {
    if (selected) row.current?.scrollIntoView({ block: "nearest" });
  }, [selected]);

  const insert = () => {
    tree.activate(node);
    tree.remember(node);
    tree.insert?.(node.fullName);
  };
  /** Click and Enter: open the page (explore), else expand or insert a leaf (sql). */
  const primary = () => {
    if (!sql) {
      if (expandable && !expanded) tree.setExpanded(node.id, true);
      tree.activate(node);
      tree.remember(node);
      if (node.href) tree.navigate(node.href);
      return;
    }
    if (expandable) {
      tree.setExpanded(node.id, !expanded);
      tree.activate(node);
    } else {
      insert();
    }
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const item = event.currentTarget;
    if (event.target !== item) return;
    if (event.key === "Enter") {
      event.preventDefault();
      if (event.shiftKey && sql) insert();
      else primary();
    } else if (event.key === "ArrowRight" && expandable) {
      event.preventDefault();
      if (!expanded) tree.setExpanded(node.id, true);
      else firstChildItem(item)?.focus();
    } else if (event.key === "ArrowLeft") {
      event.preventDefault();
      if (expanded) tree.setExpanded(node.id, false);
      else parentItem(item)?.focus();
    } else if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "c") {
      event.preventDefault();
      tree.copy(node.fullName);
    }
  };

  const Icon = node.kind === "column" ? null : KIND_ICON[node.kind];
  return (
    <li role="none">
      <div
        ref={row}
        role="treeitem"
        aria-level={level}
        aria-expanded={expandable ? expanded : undefined}
        aria-selected={selected}
        aria-owns={expanded ? groupId : undefined}
        aria-label={node.name}
        tabIndex={selected || (tabStop && tree.selectedId === null) ? 0 : -1}
        data-tree-id={node.id}
        data-kind={node.kind}
        onKeyDown={onKeyDown}
        onClick={primary}
        onDoubleClick={sql && expandable ? insert : undefined}
        style={{ paddingLeft: `${(level - 1) * 14 + 4}px` }}
        className={cn(
          "group relative flex h-7 cursor-pointer items-center gap-1.5 rounded-md pr-1 text-[13px] select-none focus-visible:outline-2 focus-visible:-outline-offset-2",
          selected ? "bg-accent-soft font-medium text-ink" : cn("hover:bg-subtle", muted ? "text-muted" : "text-foreground"),
        )}
      >
        {expandable ? (
          <span aria-hidden className="flex size-4 shrink-0 items-center justify-center">
            <ChevronRight className={cn("size-3.5 text-muted transition-transform", expanded && "rotate-90")} />
          </span>
        ) : (
          <span aria-hidden className="size-4 shrink-0" />
        )}
        {Icon ? (
          <Icon aria-hidden className={cn("size-3.5 shrink-0", selected ? "text-accent" : muted ? "text-muted" : "text-ink/70")} />
        ) : (
          <TypeGlyph type={columnType} className="size-3.5" />
        )}
        <Tooltip.Root>
          <Tooltip.Trigger asChild>
            <span className="min-w-0 flex-1 truncate">
              <Highlight text={node.name} match={match ?? tree.filter} />
            </span>
          </Tooltip.Trigger>
          <Tooltip.Portal>
            <Tooltip.Content side="right" sideOffset={8} className="z-50 max-w-md rounded bg-ink px-2 py-1 text-xs text-surface">
              <span className="font-mono break-all">{node.fullName}</span>
              <span className="ml-2 text-surface/70">{detail ?? KIND_LABEL[node.kind]}</span>
            </Tooltip.Content>
          </Tooltip.Portal>
        </Tooltip.Root>
        {detail ? (
          <span className="max-w-[40%] shrink-0 truncate font-mono text-[10px] text-muted group-focus-within:hidden group-hover:hidden">{detail}</span>
        ) : null}
        <span className="hidden shrink-0 items-center group-focus-within:flex group-hover:flex">
          {sql ? <Action label={`Insert ${node.fullName}`} icon={ArrowRightToLine} onClick={insert} /> : null}
          <Action label={`Copy ${node.fullName}`} icon={Copy} onClick={() => tree.copy(node.fullName)} />
          {sql && node.href ? <Action label={`Open ${node.fullName} in Catalog explorer`} icon={ExternalLink} onClick={() => tree.navigate(node.href!)} /> : null}
        </span>
      </div>
      {expanded ? (
        <ul role="group" id={groupId}>
          {children}
        </ul>
      ) : null}
    </li>
  );
}
