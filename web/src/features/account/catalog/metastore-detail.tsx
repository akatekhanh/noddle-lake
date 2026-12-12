"use client";

import { ChevronLeft, Library, Pencil } from "lucide-react";
import Link from "next/link";
import { useState, type ReactNode } from "react";
import { Button, Card, ErrorBanner, PageBody, PageHeader, Skeleton, TabPanel, Tabs } from "@/components/kit";
import { useDetailTab } from "@/features/catalog/shared/use-detail-tab";
import { MetastorePermissions } from "@/features/permissions/metastore-permissions";
import { formatTimestamp } from "@/lib/format";
import type { MetastoreInfo } from "@/lib/api/types";
import { useMetastore } from "../queries";
import { ChangeAdminDialog } from "./change-admin-dialog";
import { ExternalAccessCard } from "./external-access-card";
import { ExternalDataPanel } from "./external/external-data-panel";

const TABS = ["overview", "external", "permissions"] as const;

/**
 * /account/catalog/<id>: one metastore - facts, metastore admin, external
 * access, assigned workspaces (Overview), storage credentials, external
 * locations, connections and service credentials (External data,
 * ?tab=external) and its grants (Permissions, ?tab=permissions).
 */
export function MetastoreDetail({ id }: { id: string }) {
  const metastore = useMetastore(id);
  const [tab, setTab] = useDetailTab(TABS, "overview");
  const back = (
    <Link href="/account/catalog" className="inline-flex items-center gap-1 text-xs text-muted hover:text-foreground">
      <ChevronLeft aria-hidden className="size-3.5" />
      Catalog
    </Link>
  );
  if (metastore.isPending) {
    return (
      <PageBody>
        <Skeleton className="h-8 w-64" />
      </PageBody>
    );
  }
  if (!metastore.data) {
    return (
      <PageBody>
        <PageHeader title="Metastore" icon={Library} eyebrow={back} />
        <ErrorBanner error={metastore.error} onRetry={() => void metastore.refetch()} />
      </PageBody>
    );
  }
  const data = metastore.data;
  return (
    <PageBody>
      <PageHeader
        title={data.name}
        icon={Library}
        eyebrow={back}
        description="Catalogs, grants and lineage of every workspace attached to this metastore live here."
        facts={
          <>
            <span>Region {data.region ?? "-"}</span>
            <span>Admin {data.owner}</span>
          </>
        }
      />
      <Tabs
        aria-label="Metastore sections"
        value={tab}
        onValueChange={setTab}
        items={[
          { value: "overview", label: "Overview" },
          { value: "external", label: "External data" },
          { value: "permissions", label: "Permissions" },
        ]}
      >
        <TabPanel value="overview">
          <div className="grid gap-4 lg:grid-cols-2">
            <Overview metastore={data} />
            <div className="flex flex-col gap-4">
              <ExternalAccessCard metastore={data} />
              <WorkspacesCard metastore={data} />
            </div>
          </div>
        </TabPanel>
        <TabPanel value="external">
          <ExternalDataPanel workspaces={data.workspaces} />
        </TabPanel>
        <TabPanel value="permissions">
          <MetastorePermissions metastoreId={data.metastore_id} owner={data.owner} />
        </TabPanel>
      </Tabs>
    </PageBody>
  );
}

function Fact({ label, children, mono = false }: { label: string; children: ReactNode; mono?: boolean }) {
  return (
    <div className="contents">
      <dt className="text-xs text-muted">{label}</dt>
      <dd className={mono ? "font-mono text-xs break-all text-foreground" : "text-[13px] break-words text-foreground"}>{children}</dd>
    </div>
  );
}

function Overview({ metastore }: { metastore: MetastoreInfo }) {
  const [changing, setChanging] = useState(false);
  return (
    <Card
      title="Overview"
      actions={
        <Button size="sm" icon={Pencil} onClick={() => setChanging(true)}>
          Change admin
        </Button>
      }
    >
      <dl className="grid grid-cols-1 gap-x-6 gap-y-2.5 sm:grid-cols-[max-content_1fr]">
        <Fact label="Metastore id" mono>
          {metastore.metastore_id}
        </Fact>
        <Fact label="Region">{metastore.region ?? "-"}</Fact>
        <Fact label="Storage root" mono>
          {metastore.storage_root}
        </Fact>
        <Fact label="Metastore admin">{metastore.owner}</Fact>
        <Fact label="Catalogs">{metastore.catalog_count ?? "-"}</Fact>
        <Fact label="Created">{metastore.created_at ? `${formatTimestamp(metastore.created_at)}${metastore.created_by ? ` by ${metastore.created_by}` : ""}` : "-"}</Fact>
        {metastore.updated_at ? <Fact label="Updated">{formatTimestamp(metastore.updated_at)}</Fact> : null}
      </dl>
      <p className="mt-3 text-xs text-muted">
        The metastore admin manages grants and ownership of every securable in it, and creates catalogs. It reads no data unless granted.
      </p>
      <ChangeAdminDialog metastore={metastore} open={changing} onOpenChange={setChanging} />
    </Card>
  );
}

function WorkspacesCard({ metastore }: { metastore: MetastoreInfo }) {
  return (
    <Card title="Assigned workspaces" description="Every workspace attached to this metastore sees its catalogs, subject to bindings and grants.">
      {metastore.workspaces.length === 0 ? (
        <p className="text-xs text-muted">No workspace is attached yet.</p>
      ) : (
        <ul aria-label="Assigned workspaces" className="flex flex-col divide-y divide-border">
          {metastore.workspaces.map((workspace) => (
            <li key={workspace.id} className="flex items-center justify-between gap-2 py-1.5 text-[13px]">
              <span className="break-all text-foreground">{workspace.name}</span>
              <Link
                href={`/account/workspaces?drawer=${encodeURIComponent(workspace.id)}`}
                aria-label={`Members of ${workspace.name}`}
                className="shrink-0 text-xs font-medium text-accent underline decoration-accent/40 underline-offset-4 hover:decoration-accent"
              >
                Members
              </Link>
            </li>
          ))}
        </ul>
      )}
    </Card>
  );
}
