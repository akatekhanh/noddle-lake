import type { QueryClient } from "@tanstack/react-query";
import { catalogKeys } from "@/features/catalog/queries";
import { BROWSE_ONLY_HINT } from "@/components/patterns";
import { askLine, deriveAccess } from "@/features/permissions/access";
import { permissionKeys } from "@/features/permissions/queries";
import { getTable } from "@/lib/api/endpoints/catalog";
import { getEffectivePermissions } from "@/lib/api/endpoints/permissions";
import { isApiError } from "@/lib/api/errors";
import type { EffectivePermissions, TableInfo } from "@/lib/api/types";
import { createLimiter } from "./limiter";

// What the caller may do with one table, for the SQL editor's cues
// (architecture.yaml web_app.access_cues). Read through the shared
// react-query cache - getTable under the catalog's key, getEffectivePermissions
// under the permissions feature's key - so the schema browser, the linter
// and the results pane ask the server once per table. The server stays the
// authority: these only mirror its answers, and "unknown" never raises a cue.

export type TableAccess =
  /** getTable answered NOT_FOUND: no such table, or the caller may not browse it. */
  | { kind: "missing"; fullName: string }
  /** Listed: whether the caller may read and write it (null = could not tell). */
  | { kind: "visible"; fullName: string; owner: string | null; browseOnly: boolean; select: boolean | null; modify: boolean | null }
  /** The lookup failed for another reason (network, unavailable): no cue. */
  | { kind: "unknown"; fullName: string };

/** Freshness of the answers (the server re-checks every statement anyway). */
export const ACCESS_STALE_MS = 60_000;
/** Lookups in flight at once (the linter and a schema expand share it). */
export const ACCESS_CONCURRENCY = 4;

const limit = createLimiter(ACCESS_CONCURRENCY);

/** Query options for the caller's effective permissions on a table, shared with useEffectivePermissions. */
export function effectiveTableQuery(fullName: string) {
  return {
    queryKey: permissionKeys.effective("table", fullName, ""),
    queryFn: () => limit(() => getEffectivePermissions("table", fullName)),
    staleTime: ACCESS_STALE_MS,
    retry: false,
  } as const;
}

/** Query options for a table's metadata, shared with the Catalog explorer. */
export function tableQuery(fullName: string) {
  return {
    queryKey: catalogKeys.table(fullName),
    queryFn: () => limit(() => getTable(fullName)),
    staleTime: ACCESS_STALE_MS,
    retry: false,
  } as const;
}

/**
 * Access from a listed table and (when known) the caller's effective
 * permissions on it, derived the way the Catalog explorer derives it
 * (features/permissions deriveAccess: ALL PRIVILEGES expanded, requirements
 * checked).
 */
export function accessOf(table: Pick<TableInfo, "owner" | "browse_only">, fullName: string, effective: EffectivePermissions | undefined): TableAccess {
  const browseOnly = table.browse_only === true;
  const facts = effective ? deriveAccess({ type: "table", fullName, effective, browseOnly }) : null;
  const select = browseOnly ? false : facts ? facts.can.select : null;
  const modify = browseOnly ? false : facts ? facts.can.modify : null;
  return { kind: "visible", fullName, owner: table.owner || null, browseOnly, select, modify };
}

/** Whether a table shows the "no data access" cue: browse only, or known to lack SELECT. */
export const lacksSelect = (access: TableAccess | undefined): boolean => access?.kind === "visible" && access.select === false;

export type AccessResolver = (fullName: string) => Promise<TableAccess>;

/**
 * A non-hook resolver over a query client, for the CodeMirror lint source
 * and the results pane. A NOT_FOUND answer is remembered for the stale time
 * (react-query does not cache errors), so typing does not ask again.
 */
export function createAccessResolver(client: QueryClient, now: () => number = Date.now): AccessResolver {
  const missing = new Map<string, number>();
  return async (fullName) => {
    const seen = missing.get(fullName);
    if (seen !== undefined && now() - seen < ACCESS_STALE_MS) return { kind: "missing", fullName };
    let table: TableInfo;
    try {
      table = await client.fetchQuery(tableQuery(fullName));
    } catch (error) {
      if (isApiError(error) && (error.code === "NOT_FOUND" || error.code === "PERMISSION_DENIED")) {
        missing.set(fullName, now());
        return { kind: "missing", fullName };
      }
      return { kind: "unknown", fullName };
    }
    missing.delete(fullName);
    if (table.browse_only) return accessOf(table, fullName, undefined);
    const effective = await client.fetchQuery(effectiveTableQuery(fullName)).catch(() => undefined);
    return accessOf(table, fullName, effective);
  };
}

/** The browse-only cue's sentence (the shared lock copy), with whom to ask. */
export function browseOnlyReason(owner: string | null | undefined, type: "catalog" | "schema" | "table"): string {
  return `${BROWSE_ONLY_HINT} ${askLine(owner ?? undefined, type)}`;
}

/** Why a table's data actions are disabled, or null when they are not (or it is not known yet). */
export function lockReason(access: TableAccess): string | null {
  if (access.kind !== "visible" || access.select !== false) return null;
  if (access.browseOnly) return browseOnlyReason(access.owner, "table");
  return `You don't have SELECT on this table. ${askLine(access.owner ?? undefined, "table")}`;
}
