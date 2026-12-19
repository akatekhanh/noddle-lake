"use client";

import { Trash2 } from "lucide-react";
import { useRouter } from "next/navigation";
import { useState, type ReactNode } from "react";
import { ConfirmDialog, PageHeader, Skeleton, Tabs, useToast, type TabItem } from "@/components/kit";
import { CopyButton, GatedButton, PrincipalChip } from "@/components/patterns";
import { useAccess, type Access } from "@/features/permissions/use-access";
import type { SecurableType } from "@/lib/api/types";
import { fullName as joinName, type ObjectKind } from "../paths";
import { QueryFailure } from "../shared/query-state";
import { ObjectTitle } from "../shared/object-title";
import { YourAccessFact } from "../shared/your-access";
import { useDetailTab } from "../shared/use-detail-tab";
import { useCatalogHref } from "../use-catalog-href";
import { useDeleteObject } from "./queries";

/** The metastore securable type of each schema-object kind (business-spec securables). */
export const SECURABLE_OF: Record<ObjectKind, SecurableType> = { volume: "volume", function: "function", model: "registered_model" };

const NOUN: Record<ObjectKind, string> = { volume: "Volume", function: "Function", model: "Model" };

type Query = { isError: boolean; error: unknown; refetch: () => unknown; data?: { owner?: string; comment?: string | null; browse_only?: boolean } };

type Props<T extends string> = {
  kind: ObjectKind;
  catalog: string;
  schema: string;
  name: string;
  query: Query;
  /** Reading the object needs this (shown on PERMISSION_DENIED). */
  privilege: string;
  tabs: readonly T[];
  items: TabItem[];
  facts?: ReactNode;
  /** TabPanels, one per tab. */
  children: ReactNode;
};

/**
 * The caller's access to a schema object (getEffectivePermissions of the
 * object, cached per securable, so the frame and the page share one call).
 * A model version has no grants of its own: its model's access is its access.
 */
export function useObjectAccess(kind: ObjectKind, full: string, data?: Query["data"]): Access {
  return useAccess(SECURABLE_OF[kind], full, { owner: data?.owner, browseOnly: data?.browse_only });
}

/** The tooltip of an action the caller lacks `privilege` for: what is missing, then whom to ask. */
export function gateReason(access: Access, privilege: string): string {
  return `${access.missing(privilege) ?? ""}${access.known ? ` ${access.ask}` : ""}`;
}

/**
 * Header ("Your access" chips), tabs and delete shared by the volume,
 * function and model pages. Delete needs MANAGE: without it the button is
 * disabled with the reason (architecture.yaml#web_app.access_cues).
 */
export function ObjectDetailFrame<T extends string>({ kind, catalog, schema, name, query, privilege, tabs, items, facts, children }: Props<T>) {
  const [tab, setTab] = useDetailTab(tabs, tabs[0]!);
  const full = joinName(catalog, schema, name);
  const catalogHref = useCatalogHref();
  const access = useObjectAccess(kind, full, query.data);
  const [deleting, setDeleting] = useState(false);
  const remove = useDeleteObject(kind, catalog, schema);
  const router = useRouter();
  const { toast } = useToast();
  const crumbs = [
    { label: "Catalog", href: catalogHref() },
    { label: catalog, href: catalogHref(catalog) },
    { label: schema, href: catalogHref(catalog, schema) },
    { label: name },
  ];
  const title = <ObjectTitle kind={kind} name={name} browseOnly={query.data?.browse_only} />;

  if (query.isError) {
    return (
      <>
        <PageHeader title={title} breadcrumbs={crumbs} />
        <QueryFailure error={query.error} onRetry={() => void query.refetch()} what={NOUN[kind].toLowerCase()} privilege={privilege} securable={full} type={SECURABLE_OF[kind]} />
      </>
    );
  }

  return (
    <>
      <PageHeader
        title={title}
        breadcrumbs={crumbs}
        badges={<CopyButton value={full} label="Copy full name" />}
        description={query.data?.comment}
        facts={
          query.data ? (
            <>
              <span className="inline-flex items-center gap-1">
                {NOUN[kind]} · Owner <PrincipalChip name={query.data.owner ?? "-"} />
              </span>
              {facts}
              <YourAccessFact access={access} />
            </>
          ) : (
            <Skeleton className="h-4 w-32" />
          )
        }
        actions={
          query.data ? (
            <GatedButton allowed={access.can.manage} checking={access.loading} reason={gateReason(access, "MANAGE")} size="sm" variant="ghost" icon={Trash2} onClick={() => setDeleting(true)}>
              Delete
            </GatedButton>
          ) : null
        }
      />
      <Tabs aria-label={`${NOUN[kind]} sections`} value={tab} onValueChange={setTab} items={items}>
        {children}
      </Tabs>
      <ConfirmDialog
        open={deleting}
        onOpenChange={(open) => {
          setDeleting(open);
          if (!open) remove.reset();
        }}
        title={`Delete ${NOUN[kind].toLowerCase()}`}
        description={
          <>
            Deletes <span className="font-mono text-xs">{full}</span> and every grant on it.
            {kind === "volume" ? " A managed volume's files are deleted too; an external volume's files stay where they are." : null}
            {kind === "model" ? " Every version and alias goes with it." : null}
          </>
        }
        confirmLabel="Delete"
        pending={remove.isPending}
        error={remove.error}
        onConfirm={() =>
          remove.mutate(full, {
            onSuccess: () => {
              toast({ title: `${NOUN[kind]} ${full} deleted.` });
              setDeleting(false);
              router.push(catalogHref(catalog, schema));
            },
          })
        }
      />
    </>
  );
}
