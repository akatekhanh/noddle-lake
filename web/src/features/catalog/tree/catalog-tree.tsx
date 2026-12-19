"use client";

import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { CatalogNode } from "./tree-branches";
import type { TreeMode } from "./tree-context";
import { TreeItem } from "./tree-item";
import { TreeShell, type SelectedPath } from "./tree-shell";

type Props = {
  /** explore (Catalog explorer, the default) or sql (SQL editor side panel). */
  mode?: TreeMode;
  /** The securable shown in the detail pane (explore); its path is expanded. */
  selected?: SelectedPath;
  navigate: (href: string) => void;
  /** Inserts a name at the editor's cursor (sql mode). */
  onInsert?: (text: string) => void;
};

/**
 * Catalog > schema > typed folders > table / view / volume / function /
 * model (> column in sql mode) browser of the Catalog explorer: lazy and
 * server-paged per level, keyboard navigable, searchable (every loaded
 * node; a dotted "catalog.schema.table" opens that path, and a catalog name
 * not loaded yet is looked up on the server), with Pinned and Recent on top
 * and the catalogs in Lakehouse, Databases, Foreign and System sections.
 */
export function CatalogTree({ mode = "explore", selected = {}, navigate, onInsert }: Props) {
  const { root } = useWorkspaceRoute();
  return (
    <TreeShell
      mode={mode}
      selected={selected}
      navigate={navigate}
      onInsert={onInsert}
      queryHref={mode === "explore" ? (table) => `${root}/sql?table=${encodeURIComponent(table)}` : undefined}
      renderCatalog={(row, { tabStop, reach }) => <CatalogNode key={row.name} row={row} tabStop={tabStop} under={reach.under} />}
      renderRecent={(node, tabStop) => <TreeItem key={node.id} node={node} level={1} expandable={false} tabStop={tabStop} />}
    />
  );
}
