"use client";

import { createContext, useContext } from "react";

export type TreeState = {
  isExpanded: (id: string) => boolean;
  setExpanded: (id: string, expanded: boolean) => void;
  /** Lower-cased filter text; empty when not filtering. */
  filter: string;
  selectedId: string | null;
  navigate: (href: string) => void;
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
};

/** A node shows while filtering when its name matches or it is open (so matches inside stay reachable). */
export function visibleUnderFilter(name: string, filter: string, expanded: boolean): boolean {
  return filter === "" || expanded || name.toLowerCase().includes(filter);
}
