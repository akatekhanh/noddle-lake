"use client";

import * as Tooltip from "@radix-ui/react-tooltip";
import { ChevronRight, FolderClosed, FolderOpen } from "lucide-react";
import { useEffect, useId, useRef, type CSSProperties, type KeyboardEvent, type ReactNode } from "react";
import { cn } from "@/components/kit";
import { ObjectIcon } from "@/components/patterns";
import { TypeGlyph } from "@/features/sql/results/type-icon";
import { Highlight } from "./highlight";
import { parentPath, useTree } from "./tree-context";
import { firstChildItem, parentItem } from "./tree-keyboard";
import { iconKind, KIND_LABEL, type TreeNodeInfo } from "./tree-node";

// The row both trees draw (Catalog explorer and SQL schema browser): indent,
// chevron, the node's ObjectIcon in its tint, the name with the filter
// match marked, a muted detail on the right (a column's type, a filter
// match's path, a folder's count), and hover actions. Children sit in a
// group with a guide line under the chevron.

/** Pixels per level, and the row's left padding. */
export const INDENT = 12;
const PAD = 6;
export const indentOf = (level: number) => (level - 1) * INDENT + PAD;
/** Left offset of a note (loading, empty) at `level`: lined up with the icon. */
export const noteIndent = (level: number) => indentOf(level) + 22;

/** A group's guide line, under its parent's chevron (a palette colour, no extra markup). */
function guide(level: number): CSSProperties {
  return {
    backgroundImage: "linear-gradient(var(--color-border), var(--color-border))",
    backgroundSize: "1px 100%",
    backgroundPosition: `${indentOf(level) + 7.5}px 0`,
    backgroundRepeat: "no-repeat",
  };
}

type Props = {
  node: TreeNodeInfo;
  level: number;
  expandable: boolean;
  /** Muted row text (the system catalog, browse-only or locked rows). */
  dim?: boolean;
  /** The icon's lock cue: reduced opacity and a lock badge. */
  locked?: boolean;
  /** Why the caller may not use the data; the row's description and tooltip. */
  reason?: string | null;
  /** Muted right-hand detail (a column's type, a folder's count). */
  detail?: string;
  /** Column type for the data-type glyph (column rows). */
  columnType?: string;
  /** Part of the name to mark (the filter); defaults to the tree's filter. */
  match?: string;
  /** The first item takes the tab stop when nothing is selected. */
  tabStop?: boolean;
  /** Hover actions; receives the id of the reason element. */
  actions?: (reasonId: string) => ReactNode;
  /** Click and Enter. */
  onActivate: () => void;
  onShiftEnter?: () => void;
  onDoubleClick?: () => void;
  /** The pointer or focus reached the row (lazy lookups). */
  onNotice?: () => void;
  /** data-* attributes for the item. */
  data?: Record<`data-${string}`, string | undefined>;
  children?: ReactNode;
};

function Tip({ node, detail, reason }: { node: TreeNodeInfo; detail?: string; reason?: string | null }) {
  const kind = iconKind(node.kind);
  return (
    <Tooltip.Portal>
      <Tooltip.Content side="right" sideOffset={10} collisionPadding={8} className="z-50 flex max-w-80 flex-col gap-1 rounded-md bg-ink px-2.5 py-2 text-xs text-surface shadow-pop">
        <span className="flex items-center gap-1.5 text-surface/70">
          {kind ? <ObjectIcon kind={kind} tile size="sm" /> : null}
          {detail ?? KIND_LABEL[node.kind]}
        </span>
        <span className="font-mono break-all">{node.fullName}</span>
        {node.owner ? <span className="text-surface/70">Owner {node.owner}</span> : null}
        {node.comment ? <span className="line-clamp-3 text-surface/90">{node.comment}</span> : null}
        {reason ? <span className="border-t border-surface/20 pt-1 text-surface/80">{reason}</span> : null}
      </Tooltip.Content>
    </Tooltip.Portal>
  );
}

export function TreeRow(props: Props) {
  const { node, level, expandable, dim = false, locked = false, reason, detail, columnType, match, tabStop = false } = props;
  const { actions, onActivate, onShiftEnter, onDoubleClick, onNotice, data, children } = props;
  const tree = useTree();
  const expanded = expandable && tree.isExpanded(node.id);
  const selected = tree.selectedId === node.id;
  const groupId = `${node.id}-group`;
  const reasonId = useId();
  const row = useRef<HTMLDivElement>(null);
  const folder = node.kind === "folder";

  // Keep the selected node in view in long trees.
  useEffect(() => {
    if (selected) row.current?.scrollIntoView?.({ block: "nearest" });
  }, [selected]);

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const item = event.currentTarget;
    if (event.target !== item) return;
    if (event.key === "Enter") {
      event.preventDefault();
      if (event.shiftKey && onShiftEnter) onShiftEnter();
      else onActivate();
    } else if (event.key === "ArrowRight" && expandable) {
      event.preventDefault();
      if (!expanded) tree.setExpanded(node.id, true);
      else firstChildItem(item)?.focus();
    } else if (event.key === "ArrowLeft") {
      event.preventDefault();
      if (expanded) tree.setExpanded(node.id, false);
      else parentItem(item)?.focus();
    } else if (!folder && (event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "c") {
      event.preventDefault();
      tree.copy(node.fullName);
    }
  };

  // While filtering, a deep match shows where it lives.
  const matched = tree.filter !== "" && !tree.path && level > 1 && !folder && node.name.toLowerCase().includes(tree.filter);
  const trailing = detail ?? (matched ? parentPath(node.fullName) : undefined);
  const kind = iconKind(node.kind);
  const FolderIcon = expanded ? FolderOpen : FolderClosed;
  const name = (
    <span className="min-w-0 flex-1 truncate">
      <Highlight text={node.name} match={folder ? "" : (match ?? tree.filter)} />
    </span>
  );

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
        aria-describedby={reason ? reasonId : undefined}
        tabIndex={selected || (tabStop && tree.selectedId === null) ? 0 : -1}
        data-tree-id={node.id}
        data-kind={node.kind}
        {...data}
        onKeyDown={onKeyDown}
        onClick={onActivate}
        onDoubleClick={onDoubleClick}
        onPointerEnter={onNotice}
        onFocus={onNotice}
        style={{ paddingLeft: `${indentOf(level)}px` }}
        className={cn(
          "group relative flex h-7 cursor-pointer items-center gap-1.5 rounded-md pr-1 text-body select-none focus-visible:outline-2 focus-visible:-outline-offset-2",
          selected ? cn("bg-accent-soft font-medium", dim ? "text-muted" : "text-ink") : cn("hover:bg-subtle", dim ? "text-muted" : "text-foreground"),
          folder && "text-muted",
        )}
      >
        <span aria-hidden className="flex size-4 shrink-0 items-center justify-center">
          {expandable ? <ChevronRight className={cn("size-3.5 text-muted transition-transform motion-reduce:transition-none", expanded && "rotate-90")} /> : null}
        </span>
        {folder ? (
          <FolderIcon aria-hidden className="size-3.5 shrink-0 text-muted" />
        ) : kind === "column" ? (
          <TypeGlyph type={columnType} className="size-3.5" />
        ) : kind ? (
          <ObjectIcon kind={kind} size="sm" browseOnly={locked} />
        ) : null}
        {folder ? (
          name
        ) : (
          <Tooltip.Root>
            <Tooltip.Trigger asChild>{name}</Tooltip.Trigger>
            <Tip node={node} detail={detail} reason={reason} />
          </Tooltip.Root>
        )}
        {reason ? (
          <span id={reasonId} hidden>
            {reason}
          </span>
        ) : null}
        {trailing ? (
          <span
            className={cn(
              "max-w-[45%] shrink-0 truncate font-mono text-2xs text-muted group-focus-within:hidden group-hover:hidden",
              folder && "num rounded bg-subtle px-1 font-sans font-medium text-foreground",
            )}
          >
            {trailing}
          </span>
        ) : null}
        {actions ? (
          <span className="hidden shrink-0 items-center group-focus-within:flex group-hover:flex has-[[data-state=open]]:flex">{actions(reasonId)}</span>
        ) : null}
      </div>
      {expanded ? (
        <ul role="group" id={groupId} style={guide(level)}>
          {children}
        </ul>
      ) : null}
    </li>
  );
}
