"use client";

import { ChevronRight, type LucideIcon } from "lucide-react";
import { useEffect, useRef, type KeyboardEvent, type ReactNode } from "react";
import { cn } from "@/components/kit";
import { Highlight } from "./highlight";
import { firstChildItem, parentItem } from "./tree-keyboard";
import { useTree } from "./tree-context";

type Props = {
  id: string;
  level: number;
  label: string;
  icon: LucideIcon;
  href: string;
  /** Catalog and schema nodes have children loaded on expand. */
  expandable: boolean;
  /** The first item takes the tab stop when nothing is selected. */
  tabStop?: boolean;
  children?: ReactNode;
};

export function TreeItem({ id, level, label, icon: Icon, href, expandable, tabStop = false, children }: Props) {
  const tree = useTree();
  const expanded = expandable && tree.isExpanded(id);
  const selected = tree.selectedId === id;
  const groupId = `${id}-group`;
  const row = useRef<HTMLDivElement>(null);

  // Keep the selected node in view in long trees.
  useEffect(() => {
    if (selected) row.current?.scrollIntoView({ block: "nearest" });
  }, [selected]);

  const open = () => {
    if (expandable && !expanded) tree.setExpanded(id, true);
    tree.navigate(href);
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const item = event.currentTarget;
    if (event.key === "Enter") {
      event.preventDefault();
      open();
    } else if (event.key === "ArrowRight" && expandable) {
      event.preventDefault();
      if (!expanded) tree.setExpanded(id, true);
      else firstChildItem(item)?.focus();
    } else if (event.key === "ArrowLeft") {
      event.preventDefault();
      if (expanded) tree.setExpanded(id, false);
      else parentItem(item)?.focus();
    }
  };

  return (
    <li role="none">
      <div
        ref={row}
        role="treeitem"
        aria-level={level}
        aria-expanded={expandable ? expanded : undefined}
        aria-selected={selected}
        aria-owns={expanded ? groupId : undefined}
        aria-label={label}
        tabIndex={selected || (tabStop && tree.selectedId === null) ? 0 : -1}
        data-tree-id={id}
        onKeyDown={onKeyDown}
        onClick={open}
        style={{ paddingLeft: `${(level - 1) * 14 + 4}px` }}
        className={cn(
          "flex h-7 cursor-pointer items-center gap-1 rounded-md pr-2 text-[13px] text-foreground select-none hover:bg-parchment focus-visible:outline-2 focus-visible:-outline-offset-2",
          selected && "bg-parchment font-medium text-ink",
        )}
      >
        {expandable ? (
          <button
            type="button"
            tabIndex={-1}
            aria-hidden
            onClick={(event) => {
              event.stopPropagation();
              tree.setExpanded(id, !expanded);
            }}
            className="flex size-5 shrink-0 items-center justify-center rounded hover:bg-ink/10"
          >
            <ChevronRight aria-hidden className={cn("size-3.5 text-ink transition-transform", expanded && "rotate-90")} />
          </button>
        ) : (
          <span aria-hidden className="size-5 shrink-0" />
        )}
        <Icon aria-hidden className={cn("size-3.5 shrink-0", selected ? "text-ochre-deep" : "text-ink")} />
        <span className="truncate">
          <Highlight text={label} match={tree.filter} />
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
