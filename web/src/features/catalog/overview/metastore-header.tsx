"use client";

import { Database, KeyRound } from "lucide-react";
import Link from "next/link";
import { useState } from "react";
import { Button, SlideOver } from "@/components/kit";
import { metastoreHref } from "@/features/account/catalog/paths";
import { MetastorePermissions } from "@/features/permissions/metastore-permissions";
import { useWorkspaceMetastore } from "./use-metastore";

/**
 * The metastore behind this workspace's catalogs, at the catalog root:
 * its name from getMetastoreSummary (any caller); region and admin, and a
 * link to the account console, for account admins only (getMetastore is
 * theirs); "Metastore permissions" for the metastore admin, who alone
 * grants CREATE CATALOG and the other metastore privileges. Quiet when the
 * calls fail - the catalogs below still work.
 */
export function MetastoreHeader() {
  const metastore = useWorkspaceMetastore();
  const [granting, setGranting] = useState(false);
  const { summary, detail } = metastore;
  if (!summary.data) return null;
  const name = summary.data.name ?? summary.data.metastore_id;
  return (
    <section aria-label="Metastore" className="mb-4 flex flex-wrap items-center gap-x-4 gap-y-1 rounded-lg border border-border bg-surface px-4 py-2.5 text-xs">
      <span className="flex min-w-0 items-center gap-2">
        <Database aria-hidden className="size-4 shrink-0 text-ink" />
        <span className="text-muted">Metastore</span>
        <span className="font-medium break-all text-ink">{name}</span>
      </span>
      {detail.data ? (
        <>
          <span className="text-muted">
            Region <span className="text-foreground">{detail.data.region ?? "-"}</span>
          </span>
          <span className="text-muted">
            Admin <span className="text-foreground">{detail.data.owner}</span>
          </span>
        </>
      ) : null}
      <span className="ml-auto flex items-center gap-3">
        {metastore.isAdmin ? (
          <Button size="sm" variant="ghost" icon={KeyRound} onClick={() => setGranting(true)}>
            Metastore permissions
          </Button>
        ) : null}
        {metastore.isAccountAdmin ? (
          <Link
            href={metastoreHref(summary.data.metastore_id)}
            className="font-medium text-accent underline decoration-accent/40 underline-offset-4 hover:decoration-accent"
          >
            Manage in account console
          </Link>
        ) : null}
      </span>
      {metastore.isAdmin ? (
        <SlideOver open={granting} onOpenChange={setGranting} title="Metastore permissions" subtitle={name}>
          <MetastorePermissions metastoreId={summary.data.metastore_id} owner={metastore.owner} />
        </SlideOver>
      ) : null}
    </section>
  );
}
