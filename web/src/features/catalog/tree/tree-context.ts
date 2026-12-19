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

/** Loaded nodes with a filter match below them (catalog names, "catalog.schema" names). */
export type TreeHits = { catalogs: ReadonlySet<string>; schemas: ReadonlySet<string> };

export const NO_HITS: TreeHits = { catalogs: new Set(), schemas: new Set() };

export type TreeState = {
  mode: TreeMode;
  isExpanded: (id: string) => boolean;
  setExpanded: (id: string, expanded: boolean) => void;
  /** Lower-cased filter text; empty when not filtering. */
  filter: string;
  /** The filter's dotted parts ("demo.sales" -> [demo, sales]) when it names a path, else null. */
  path: string[] | null;
  /** Loaded nodes whose descendants match a plain filter. */
  hits: TreeHits;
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
  /** Pinned catalogs (per user and workspace). */
  isPinned: (catalog: string) => boolean;
  togglePin: (node: TreeNodeInfo) => void;
  /** The SQL editor's link for a table's sample query (explore mode's "Query in SQL editor"). */
  queryHref?: (fullName: string) => string;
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
  folder: (kind: string, catalog: string, schema: string) => `f:${kind}:${catalog}.${schema}`,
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

/** A node's standing under the filter: shown or not, and whether its children are shown whole. */
export type Reach = { visible: boolean; under: boolean };

export const OPEN_REACH: Reach = { visible: true, under: false };

/**
 * Filter reach of a node at `level` (1 catalog, 2 schema, 3 object):
 * - no filter: everything shows;
 * - dotted path: part by part (visibleUnder);
 * - plain filter: the node shows when its name matches, a loaded
 *   descendant matches (`hit`), or an ancestor matched (`under`) - so
 *   expanding a matching catalog lists all its schemas.
 */
export function reach(tree: Pick<TreeState, "filter" | "path">, level: number, name: string, under: boolean, hit: boolean): Reach {
  if (tree.filter === "") return OPEN_REACH;
  if (tree.path) return { visible: visibleUnder(tree, level, name, false), under: false };
  const matched = name.toLowerCase().includes(tree.filter);
  return { visible: under || matched || hit, under: under || matched };
}

/** The parent path shown next to a filter match ("demo.sales" for demo.sales.orders). */
export function parentPath(fullName: string): string {
  const at = fullName.lastIndexOf(".");
  return at > 0 ? fullName.slice(0, at) : "";
}
