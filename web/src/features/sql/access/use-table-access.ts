"use client";

import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useMemo } from "react";
import type { TableInfo } from "@/lib/api/types";
import { accessOf, createAccessResolver, effectiveTableQuery, type AccessResolver, type TableAccess } from "./table-access";

/** The access resolver over the console's query client (stable per client). */
export function useAccessResolver(): AccessResolver {
  const client = useQueryClient();
  return useMemo(() => createAccessResolver(client), [client]);
}

/**
 * A listed table's access for the schema browser: browse-only from the
 * listing itself; otherwise the caller's effective permissions, fetched
 * once `enabled` (the row is shown under an expanded schema, or hovered)
 * through the shared, bounded lookup queue.
 */
export function useListedTableAccess(table: Pick<TableInfo, "owner" | "browse_only">, fullName: string, enabled: boolean): TableAccess {
  const browseOnly = table.browse_only === true;
  const effective = useQuery({ ...effectiveTableQuery(fullName), enabled: enabled && !browseOnly });
  return accessOf(table, fullName, effective.data);
}
