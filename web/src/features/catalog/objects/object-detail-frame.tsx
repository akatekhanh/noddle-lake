"use client";

import type { LucideIcon } from "lucide-react";
import { Trash2 } from "lucide-react";
import Link from "next/link";
import { useRouter } from "next/navigation";
import { useState, type ReactNode } from "react";
import { Button, ConfirmDialog, PageHeader, Skeleton, Tabs, useToast, type TabItem } from "@/components/kit";
import { useHolds } from "@/features/permissions/queries";
import type { SecurableType } from "@/lib/api/types";
import { fullName as joinName, type ObjectKind } from "../paths";
import { QueryFailure } from "../shared/query-state";
import { useDetailTab } from "../shared/use-detail-tab";
import { useCatalogHref } from "../use-catalog-href";
import { useDeleteObject } from "./queries";

/** The metastore securable type of each schema-object kind (business-spec securables). */
export const SECURABLE_OF: Record<ObjectKind, SecurableType> = { volume: "volume", function: "function", model: "registered_model" };

const NOUN: Record<ObjectKind, string> = { volume: "Volume", function: "Function", model: "Model" };

type Query = { isError: boolean; error: unknown; refetch: () => unknown; data?: { owner?: string; comment?: string | null } };

type Props<T extends string> = {
  kind: ObjectKind;
  catalog: string;
  schema: string;
  name: string;
  icon: LucideIcon;
  query: Query;
  /** Reading the object needs this (shown on PERMISSION_DENIED). */
  privilege: string;
  tabs: readonly T[];
  items: TabItem[];
  facts?: ReactNode;
  /** TabPanels, one per tab. */
  children: ReactNode;
};

/** Header, tabs and delete (MANAGE) shared by the volume, function and model pages. */
export function ObjectDetailFrame<T extends string>({ kind, catalog, schema, name, icon, query, privilege, tabs, items, facts, children }: Props<T>) {
  const [tab, setTab] = useDetailTab(tabs, tabs[0]!);
  const full = joinName(catalog, schema, name);
  const catalogHref = useCatalogHref();
  const canDelete = useHolds(SECURABLE_OF[kind], full, "MANAGE");
  const [deleting, setDeleting] = useState(false);
  const remove = useDeleteObject(kind, catalog, schema);
  const router = useRouter();
  const { toast } = useToast();
  const eyebrow = (
    <>
      {NOUN[kind]} in{" "}
      <Link href={catalogHref(catalog, schema)} className="underline decoration-border underline-offset-2 hover:decoration-accent">
        {catalog}.{schema}
      </Link>
    </>
  );

  if (query.isError) {
    return (
      <>
        <PageHeader title={name} icon={icon} eyebrow={eyebrow} />
        <QueryFailure error={query.error} onRetry={() => void query.refetch()} what={NOUN[kind].toLowerCase()} privilege={privilege} />
      </>
    );
  }

  return (
    <>
      <PageHeader
        title={name}
        icon={icon}
        eyebrow={eyebrow}
        description={query.data?.comment}
        facts={
          query.data ? (
            <>
              <span>
                Owner <span className="font-medium text-ink">{query.data.owner ?? "-"}</span>
              </span>
              {facts}
            </>
          ) : (
            <Skeleton className="h-4 w-32" />
          )
        }
        actions={
          canDelete ? (
            <Button size="sm" variant="ghost" icon={Trash2} onClick={() => setDeleting(true)}>
              Delete
            </Button>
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
