"use client";

import { useCallback, useMemo } from "react";
import { usePersistentValue } from "@/components/kit";
import type { CatalogInfo } from "@/lib/api/types";
import { catalogNodeKind, type NodeKind } from "./tree-node";

// Local tree preferences in localStorage - names only, never data:
// pinned catalogs (per user and workspace, shared by both trees) and the
// collapsed root sections (per tree).

export type Pin = { name: string; kind: NodeKind };

function parseJson<T>(raw: string | null, ok: (value: unknown) => value is T, fallback: T): T {
  if (!raw) return fallback;
  try {
    const value: unknown = JSON.parse(raw);
    return ok(value) ? value : fallback;
  } catch {
    return fallback;
  }
}

const isPins = (value: unknown): value is Pin[] =>
  Array.isArray(value) && value.every((p) => typeof p?.name === "string" && typeof p?.kind === "string");

/** Pinned catalogs, in pin order. */
export function usePins(scope: string) {
  const [raw, setRaw] = usePersistentValue(`lake.catalog-tree.pins.${scope}`);
  const pins = useMemo(() => parseJson(raw, isPins, []), [raw]);
  const isPinned = useCallback((name: string) => pins.some((p) => p.name === name), [pins]);
  const toggle = useCallback(
    (pin: Pin) => setRaw(JSON.stringify(isPinned(pin.name) ? pins.filter((p) => p.name !== pin.name) : [...pins, pin])),
    [pins, isPinned, setRaw],
  );
  return { pins, isPinned, toggle };
}

export type SectionId = "pinned" | "recent" | "lakehouse" | "databases" | "foreign" | "system";

const isFlags = (value: unknown): value is Record<string, boolean> => typeof value === "object" && value !== null && !Array.isArray(value);

/** Collapsed root sections; `fallback` decides a section the user never toggled. */
export function useSectionState(scope: string) {
  const [raw, setRaw] = usePersistentValue(`lake.catalog-tree.sections.${scope}`);
  const flags = useMemo(() => parseJson(raw, isFlags, {}), [raw]);
  const isCollapsed = useCallback((id: SectionId, fallback: boolean) => flags[id] ?? fallback, [flags]);
  const setCollapsed = useCallback((id: SectionId, collapsed: boolean) => setRaw(JSON.stringify({ ...flags, [id]: collapsed })), [flags, setRaw]);
  return { isCollapsed, setCollapsed };
}

/** Root section of a catalog: Databases (instance catalogs), Foreign, System or Lakehouse. */
export function sectionOf(info: Pick<CatalogInfo, "catalog_type" | "connection_name" | "database_instance_id">): SectionId {
  const kind = catalogNodeKind(info);
  if (kind === "database") return "databases";
  if (kind === "foreign_catalog") return "foreign";
  if (kind === "system_catalog") return "system";
  return "lakehouse";
}

/** Databases fold away by default once there are more than this many. */
export const DATABASES_FOLD = 5;
