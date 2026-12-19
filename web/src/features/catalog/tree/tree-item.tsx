"use client";

import { ArrowRightToLine, Copy, ExternalLink, Pin, PinOff, SquareArrowOutUpRight, TerminalSquare } from "lucide-react";
import type { ReactNode } from "react";
import type { MenuAction } from "@/components/kit";
import { BROWSE_ONLY_HINT } from "@/components/patterns";
import { RowAction, RowMenu } from "./tree-actions";
import { useTree, type TreeState } from "./tree-context";
import type { TreeNodeInfo } from "./tree-node";
import { TreeRow } from "./tree-row";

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
  /**
   * Seen through BROWSE only (browse_only): muted, its icon faded with a
   * lock, the reason in the tooltip; still opens its metadata page, but
   * never inserts into the SQL editor (a data action).
   */
  browseOnly?: boolean;
  /** The first item takes the tab stop when nothing is selected. */
  tabStop?: boolean;
  /** Part of the name to mark (the filter); defaults to the tree's filter. */
  match?: string;
  children?: ReactNode;
};

const CATALOGS = new Set(["catalog", "database", "foreign_catalog", "system_catalog"]);
/** Kinds "Query in SQL editor" opens; a metric view opens on its dimensions and measures (sql/table-sample). */
const QUERYABLE = new Set(["table", "view", "materialized_view", "metric_view"]);

/** The "more" menu of a node: open, copy, query (tables), pin (catalogs). */
export function moreActions(tree: TreeState, node: TreeNodeInfo, opts: { browseOnly: boolean; explorer: boolean }): MenuAction[] {
  const items: MenuAction[] = [];
  if (node.href) {
    const href = node.href;
    items.push({ label: opts.explorer ? "Open" : "Open in Catalog explorer", icon: ExternalLink, onSelect: () => tree.navigate(href) });
    items.push({ label: "Open in new tab", icon: SquareArrowOutUpRight, onSelect: () => window.open(href, "_blank", "noopener") });
  }
  items.push({ label: "Copy full name", icon: Copy, onSelect: () => tree.copy(node.fullName), shortcut: ["Mod", "C"], separatorBefore: items.length > 0 });
  if (node.fullName !== node.name) items.push({ label: "Copy name", icon: Copy, onSelect: () => tree.copy(node.name) });
  if (tree.queryHref && QUERYABLE.has(node.kind)) {
    const href = tree.queryHref(node.fullName);
    items.push({
      label: opts.browseOnly ? "Query in SQL editor (browse only)" : "Query in SQL editor",
      icon: TerminalSquare,
      disabled: opts.browseOnly,
      onSelect: () => tree.navigate(href),
      separatorBefore: true,
    });
  }
  if (CATALOGS.has(node.kind)) {
    const pinned = tree.isPinned(node.name);
    items.push({ label: pinned ? "Unpin" : "Pin to top", icon: pinned ? PinOff : Pin, onSelect: () => tree.togglePin(node), separatorBefore: true });
  }
  return items;
}

/**
 * One node of the catalog tree (explore, and the tree's own sql mode): the
 * shared TreeRow with the explorer's behaviour. Click and Enter open the
 * page (explore) or expand / insert a leaf (sql); Shift+Enter inserts;
 * Right/Left expand and collapse; Cmd/Ctrl+C copies the full name. Hover
 * actions: Insert (sql), Copy, Open in Catalog explorer (sql) and a "more"
 * menu. A browse-only node is muted with a lock and never inserted
 * (architecture.yaml#web_app.access_cues).
 */
export function TreeItem({ node, level, expandable, detail, columnType, muted = false, browseOnly = false, tabStop = false, match, children }: Props) {
  const tree = useTree();
  const sql = tree.mode === "sql";
  const expanded = expandable && tree.isExpanded(node.id);
  const column = node.kind === "column";

  const insert = () => {
    if (browseOnly) return;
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

  return (
    <TreeRow
      node={node}
      level={level}
      expandable={expandable}
      dim={muted || browseOnly}
      locked={browseOnly}
      reason={browseOnly ? BROWSE_ONLY_HINT : null}
      detail={detail}
      columnType={columnType}
      match={match}
      tabStop={tabStop}
      data={{ "data-browse-only": browseOnly ? "true" : undefined }}
      onActivate={primary}
      onShiftEnter={sql ? insert : undefined}
      onDoubleClick={sql && expandable ? insert : undefined}
      actions={() => (
        <>
          {sql ? (
            <RowAction
              label={`Insert ${node.fullName}`}
              disabledLabel={`Cannot insert ${node.fullName}: browse only, no data access`}
              icon={ArrowRightToLine}
              onClick={insert}
              disabledReason={browseOnly ? BROWSE_ONLY_HINT : null}
            />
          ) : null}
          <RowAction label={`Copy ${node.fullName}`} icon={Copy} onClick={() => tree.copy(node.fullName)} />
          {sql && node.href ? <RowAction label={`Open ${node.fullName} in Catalog explorer`} icon={ExternalLink} onClick={() => tree.navigate(node.href!)} /> : null}
          {column ? null : <RowMenu label={`More actions for ${node.fullName}`} items={moreActions(tree, node, { browseOnly, explorer: !sql })} />}
        </>
      )}
    >
      {children}
    </TreeRow>
  );
}
