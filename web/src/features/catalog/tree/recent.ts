"use client";

import { useCallback, useMemo } from "react";
import { usePersistentValue } from "@/components/kit";
import type { TreeNodeInfo } from "./tree-node";

// The last few nodes opened (explore) or inserted (sql) in the catalog tree,
// per workspace and mode, in localStorage. Names only - never data.

export const RECENT_MAX = 5;

function parse(raw: string | null): TreeNodeInfo[] {
  if (!raw) return [];
  try {
    const value: unknown = JSON.parse(raw);
    return Array.isArray(value) ? value.filter((n): n is TreeNodeInfo => typeof n?.id === "string" && typeof n?.fullName === "string") : [];
  } catch {
    return [];
  }
}

/** Puts `node` first, without duplicates, capped at RECENT_MAX. */
export function withRecent(list: TreeNodeInfo[], node: TreeNodeInfo): TreeNodeInfo[] {
  return [node, ...list.filter((n) => n.id !== node.id)].slice(0, RECENT_MAX);
}

export function useRecentNodes(scope: string) {
  const [raw, setRaw] = usePersistentValue(`lake.catalog-tree.recent.${scope}`);
  const recent = useMemo(() => parse(raw), [raw]);
  const remember = useCallback(
    (node: TreeNodeInfo) => {
      if (node.kind === "column") return;
      setRaw(JSON.stringify(withRecent(recent, node)));
    },
    [recent, setRaw],
  );
  const clear = useCallback(() => setRaw("[]"), [setRaw]);
  return { recent, remember, clear };
}
