"use client";

import { TreeShell } from "@/features/catalog/tree/tree-shell";
import { SqlCatalogNode } from "./sql-tree-branches";
import { SqlTreeActions, SqlTreeItem } from "./sql-tree-item";

type Props = {
  navigate: (href: string) => void;
  /** Inserts a name at the editor's cursor. */
  onInsert: (text: string) => void;
  /** Opens a new query tab reading the table. */
  onQuery?: (fullName: string) => void;
};

/**
 * The SQL editor's catalog browser: the catalog tree's frame in sql mode
 * (same sections, search, dotted-path filter, Pinned, Recent and server
 * lookup of a catalog by name) with access cues (architecture.yaml
 * web_app.access_cues.sql_editor) - browse-only objects and tables without
 * SELECT are muted with a lock, and their Insert and Query actions are
 * disabled with the reason.
 */
export function SqlTree({ navigate, onInsert, onQuery }: Props) {
  return (
    <SqlTreeActions.Provider value={{ query: onQuery }}>
      <TreeShell
        mode="sql"
        navigate={navigate}
        onInsert={onInsert}
        renderCatalog={(row, { tabStop, reach }) => <SqlCatalogNode key={row.name} row={row} tabStop={tabStop} under={reach.under} />}
        renderRecent={(node, tabStop) => <SqlTreeItem key={node.id} node={node} level={1} expandable={false} tabStop={tabStop} />}
      />
    </SqlTreeActions.Provider>
  );
}
