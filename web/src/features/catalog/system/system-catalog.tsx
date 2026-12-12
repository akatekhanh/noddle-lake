"use client";

import { Lock } from "lucide-react";
import { Chip } from "@/components/kit";
import { contract } from "@/generated/contract";
import { message } from "@/lib/api/errors";
import type { CatalogInfo } from "@/lib/api/types";
import { useCatalog } from "../queries";

// The system catalog (business-spec system_catalog): read-only for every
// caller. The explorer hides what the server would refuse there - create
// schema, policies, isolation and bindings - and offers only the grantable
// privileges. The server refuses the rest regardless.

/** Privileges that may be granted on the system catalog or anything in it. */
export const SYSTEM_GRANTABLE: readonly string[] = contract.systemCatalog.grantable;

export function isSystemCatalog(info: CatalogInfo | undefined): boolean {
  return info?.catalog_type === "SYSTEM_CATALOG";
}

/** Whether `catalog` is the system catalog (false until getCatalog answers). */
export function useIsSystemCatalog(catalog: string): boolean {
  return useSystemCatalogState(catalog).system;
}

/** `settled` once getCatalog has answered or failed, so callers can wait before calls the system catalog refuses. */
export function useSystemCatalogState(catalog: string): { system: boolean; settled: boolean } {
  const info = useCatalog(catalog);
  return { system: isSystemCatalog(info.data), settled: !info.isPending };
}

/** business-spec copy system_catalog_read_only without its error-code prefix, as a sentence. */
export function systemReadOnlyText(): string {
  const text = message("system_catalog_read_only").replace(/^[A-Z_]+:\s*/, "");
  return text.charAt(0).toUpperCase() + text.slice(1);
}

export function SystemChip() {
  return <Chip tone="accent">System</Chip>;
}

/** Read-only notice under the header of the system catalog and everything in it. */
export function SystemCatalogNote() {
  return (
    <div role="note" className="mb-4 flex items-start gap-2 rounded-md border border-border bg-subtle px-3 py-2 text-xs text-foreground">
      <Lock aria-hidden className="mt-0.5 size-3.5 shrink-0 text-ink" />
      <p>
        <span className="font-medium text-ink">{systemReadOnlyText()}</span> Only the platform&apos;s export jobs write it, and it takes no row
        filter or column mask. Grants are limited to {SYSTEM_GRANTABLE.join(", ")}.
      </p>
    </div>
  );
}
