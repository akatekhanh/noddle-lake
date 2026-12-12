"use client";

import { createContext, useContext } from "react";
import type { TreeNodeInfo } from "./tree-node";

/**
 * What the tree is for. "explore": the Catalog explorer - a click opens the
 * node's page. "sql": the SQL editor's side panel - a click expands, Enter or
 * double click on a leaf (and the Insert action on any node) inserts its name
 * at the editor's cursor; columns show under tables.
 */
export type TreeMode = "explore" | "sql";

export type TreeState = {
  mode: TreeMode;
  isExpanded: (id: string) => boolean;
  setExpanded: (id: string, expanded: boolean) => void;
  /** Lower-cased filter text; empty when not filtering. */
  filter: string;
  /** The filter's dotted parts ("demo.sales" -> [demo, sales]) when it names a path, else null. */
  path: string[] | null;
  selectedId: string | null;
  /** Opens a node's page (explore mode, or "Open in Catalog explorer"). */
  navigate: (href: string) => void;
  /** Inserts text at the editor's cursor (sql mode). */
  insert?: (text: string) => void;
  /** Marks a node as the active one (sql mode). */
  activate: (node: TreeNodeInfo) => void;
  /** Adds a node to the Recent section (opened in explore, inserted in sql). */
  remember: (node: TreeNodeInfo) => void;
  copy: (text: string) => void;
};

export const TreeContext = createContext<TreeState | null>(null);

export function useTree(): TreeState {
  const state = useContext(TreeContext);
  if (!state) throw new Error("useTree must be used inside <CatalogTree>");
  return state;
}

export const nodeId = {
  catalog: (catalog: string) => `c:${catalog}`,
  schema: (catalog: string, schema: string) => `s:${catalog}.${schema}`,
  table: (catalog: string, schema: string, table: string) => `t:${catalog}.${schema}.${table}`,
  object: (kind: string, catalog: string, schema: string, name: string) => `${kind}:${catalog}.${schema}.${name}`,
  column: (table: string, column: string) => `col:${table}.${column}`,
};

/**
 * Whether a node at `level` (1 catalog, 2 schema, 3 object) shows under the
 * filter: a plain filter matches any level and keeps open nodes (so matches
 * inside stay reachable); a dotted path filter matches part by part.
 */
export function visibleUnder(tree: Pick<TreeState, "filter" | "path">, level: number, name: string, expanded: boolean): boolean {
  if (tree.filter === "") return true;
  const lower = name.toLowerCase();
  if (tree.path) {
    const part = tree.path[level - 1];
    if (part === undefined) return true;
    return level < tree.path.length ? lower === part : lower.includes(part);
  }
  return expanded || lower.includes(tree.filter);
}

/** Kept for callers of the old name: a plain-filter visibility check. */
export function visibleUnderFilter(name: string, filter: string, expanded: boolean): boolean {
  return visibleUnder({ filter, path: null }, 1, name, expanded);
}
