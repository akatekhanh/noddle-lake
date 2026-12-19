"use client";

import { ArrowRightToLine, Copy, ExternalLink, Play } from "lucide-react";
import { createContext, useContext, type ReactNode } from "react";
import { RowAction, RowMenu } from "@/features/catalog/tree/tree-actions";
import { useTree } from "@/features/catalog/tree/tree-context";
import { moreActions } from "@/features/catalog/tree/tree-item";
import type { TreeNodeInfo } from "@/features/catalog/tree/tree-node";
import { TreeRow } from "@/features/catalog/tree/tree-row";

/** What the SQL page does with a table beyond inserting its name: a new tab with `select * from` it. */
export const SqlTreeActions = createContext<{ query?: (fullName: string) => void }>({});

type Props = {
  node: TreeNodeInfo;
  level: number;
  expandable: boolean;
  /** Muted right-hand detail: a column's type. */
  detail?: string;
  columnType?: string;
  /** Muted row (the system catalog). */
  muted?: boolean;
  /**
   * Why the caller may not use this node's data (browse only, no SELECT):
   * the row is muted, its icon faded with a lock, and Insert / Query are
   * shown disabled with this reason (access_cues: disabled, never hidden).
   */
  locked?: string | null;
  /** The node can open a `select * from` tab (tables and views). */
  queryable?: boolean;
  /** The pointer or focus reached the row (lazy access lookups). */
  onNotice?: () => void;
  tabStop?: boolean;
  match?: string;
  children?: ReactNode;
};

/**
 * One node of the SQL editor's catalog tree: the shared TreeRow with the
 * editor's behaviour and access cues. Keys: Enter expands or inserts a
 * leaf, Shift+Enter inserts, Right/Left expand and collapse, Cmd/Ctrl+C
 * copies the name. Hover actions: Insert, Query (tables), Copy, Open in
 * Catalog explorer, and a "more" menu (pin catalogs, copy the short name).
 */
export function SqlTreeItem({ node, level, expandable, detail, columnType, muted = false, locked = null, queryable = false, onNotice, tabStop = false, match, children }: Props) {
  const tree = useTree();
  const { query } = useContext(SqlTreeActions);
  const expanded = expandable && tree.isExpanded(node.id);

  const insert = () => {
    if (locked) return;
    tree.activate(node);
    tree.remember(node);
    tree.insert?.(node.fullName);
  };
  const primary = () => {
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
      dim={muted || !!locked}
      locked={!!locked}
      reason={locked}
      detail={detail}
      columnType={columnType}
      match={match}
      tabStop={tabStop}
      data={{ "data-locked": locked ? "" : undefined }}
      onActivate={primary}
      onShiftEnter={insert}
      onDoubleClick={expandable ? insert : undefined}
      onNotice={onNotice}
      actions={(reasonId) => (
        <>
          <RowAction label={`Insert ${node.fullName}`} icon={ArrowRightToLine} onClick={insert} disabledReason={locked} reasonId={reasonId} />
          {queryable && query ? (
            <RowAction label={`Query ${node.fullName}`} icon={Play} onClick={() => query(node.fullName)} disabledReason={locked} reasonId={reasonId} />
          ) : null}
          <RowAction label={`Copy ${node.fullName}`} icon={Copy} onClick={() => tree.copy(node.fullName)} />
          {node.href ? <RowAction label={`Open ${node.fullName} in Catalog explorer`} icon={ExternalLink} onClick={() => tree.navigate(node.href!)} /> : null}
          {node.kind === "column" ? null : <RowMenu label={`More actions for ${node.fullName}`} items={moreActions(tree, node, { browseOnly: !!locked, explorer: false })} />}
        </>
      )}
    >
      {children}
    </TreeRow>
  );
}
