"use client";

import { DatabaseBackup } from "lucide-react";
import Link from "next/link";
import { PageBody, PageHeader } from "@/components/kit";
import { workspaceRoot } from "@/consoles/workspace/areas";
import { contract } from "@/generated/contract";
import { useCurrentPrincipal } from "@/lib/api/queries";
import { SYSTEM_TABLES_POLL_MS, useSystemTables } from "../queries";
import { HowToCard } from "./how-to-card";
import { SystemTablesTable } from "./system-tables-table";

/**
 * /account/system-tables: the system catalog's tables (listSystemTables) with
 * their columns and export state, and how to grant and read them. Rows are
 * never shown here; reading them is an ordinary table read that needs SELECT.
 */
export function SystemTablesPage() {
  const system = useSystemTables();
  const me = useCurrentPrincipal();
  const catalog = system.data?.catalog ?? contract.systemCatalog.catalog;
  const workspace = me.data?.workspaces[0]?.name;
  const explorerHref = workspace ? `${workspaceRoot(workspace)}/catalog/${encodeURIComponent(catalog)}` : null;

  return (
    <PageBody>
      <PageHeader
        title="System tables"
        icon={DatabaseBackup}
        description={`The platform's own records as read-only Iceberg tables in the ${catalog} catalog, exported by system_export jobs. Refreshes every ${SYSTEM_TABLES_POLL_MS / 1000} s while this tab is visible.`}
        facts={
          explorerHref ? (
            <Link href={explorerHref} className="font-medium text-accent underline decoration-accent/40 underline-offset-4 hover:decoration-accent">
              Open the {catalog} catalog in {workspace}
            </Link>
          ) : null
        }
      />
      <div className="flex flex-col gap-4">
        <SystemTablesTable tables={system.data?.tables} error={system.error} onRetry={() => void system.refetch()} now={system.dataUpdatedAt} />
        <HowToCard catalog={catalog} table={system.data?.tables[0]?.full_name ?? `${catalog}.access.audit`} />
      </div>
    </PageBody>
  );
}
