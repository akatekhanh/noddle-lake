"use client";

import { Boxes, MoveRight, Plus, Tag, X } from "lucide-react";
import { useState } from "react";
import { Button, Card, Chip, ConfirmDialog, DataTable, EmptyState, StatusPill, TabPanel, useToast, type Column } from "@/components/kit";
import { PermissionsPanel } from "@/features/permissions/permissions-panel";
import { useHolds } from "@/features/permissions/queries";
import { formatTimestamp } from "@/lib/format";
import type { ModelAlias, ModelVersion, ModelVersionStatus } from "@/lib/api/types";
import { fullName } from "../paths";
import { AliasDialog } from "./alias-dialog";
import { CreateVersionDialog } from "./create-version-dialog";
import { auditFacts, FactsCard } from "./facts";
import { ObjectDetailFrame } from "./object-detail-frame";
import { useDeleteModelAlias, useModel, useModelVersions } from "./queries";

const TABS = ["versions", "details", "permissions"] as const;

const STATUS: Record<ModelVersionStatus, { status: string; label: string }> = {
  READY: { status: "ready", label: "Ready" },
  PENDING_REGISTRATION: { status: "pending", label: "Pending registration" },
  FAILED_REGISTRATION: { status: "failed", label: "Failed registration" },
};

function versionColumns(aliases: ModelAlias[]): Column<ModelVersion>[] {
  return [
    {
      id: "version",
      header: "Version",
      numeric: true,
      cell: (row) => <span className="font-medium text-ink">{row.version}</span>,
      sortValue: (row) => row.version,
      flags: (row) => aliases.filter((a) => a.version_num === row.version).map((a) => `@${a.alias_name}`),
    },
    { id: "status", header: "Status", cell: (row) => <StatusPill status={STATUS[row.status].status} label={STATUS[row.status].label} /> },
    { id: "source", header: "Source", flex: true, cell: (row) => <span className="font-mono text-xs break-all">{row.source ?? "-"}</span> },
    { id: "by", header: "Created by", cell: (row) => row.created_by ?? "-", hideBelow: "sm" },
    { id: "created", header: "Created", numeric: true, cell: (row) => formatTimestamp(row.created_at), sortValue: (row) => row.created_at ?? 0, hideBelow: "md" },
  ];
}

/**
 * A registered model: versions with status, aliases (set / move / remove, MANAGE),
 * new versions (CREATE MODEL VERSION), details and grants.
 */
export function ModelDetail({ catalog, schema, model }: { catalog: string; schema: string; model: string }) {
  const name = fullName(catalog, schema, model);
  const info = useModel(name);
  const versions = useModelVersions(name);
  const canVersion = useHolds("registered_model", name, "CREATE MODEL VERSION");
  const canManage = useHolds("registered_model", name, "MANAGE");
  const [creating, setCreating] = useState(false);
  const [aliasing, setAliasing] = useState<{ alias: string } | null>(null);
  const [removing, setRemoving] = useState<string | null>(null);
  const removeAlias = useDeleteModelAlias(name);
  const { toast } = useToast();
  const data = info.data;
  const aliases = data?.aliases ?? [];

  return (
    <ObjectDetailFrame
      kind="model"
      catalog={catalog}
      schema={schema}
      name={model}
      icon={Boxes}
      query={info}
      privilege="EXECUTE (or READ METADATA), with USE SCHEMA and USE CATALOG"
      tabs={TABS}
      items={[
        { value: "versions", label: "Versions", count: versions.data?.length },
        { value: "details", label: "Details" },
        { value: "permissions", label: "Permissions" },
      ]}
    >
      <TabPanel value="versions">
        <div className="flex flex-col gap-4">
          <Card
            title="Aliases"
            description="Load the model by alias to follow whichever version it points at."
            actions={
              canManage ? (
                <Button size="sm" icon={Tag} onClick={() => setAliasing({ alias: "" })}>
                  Set alias
                </Button>
              ) : null
            }
          >
            {aliases.length === 0 ? (
              <p className="text-xs text-muted">No aliases yet.{canManage ? "" : " Holders of MANAGE on the model set them."}</p>
            ) : (
              <ul aria-label="Aliases" className="flex flex-col divide-y divide-border">
                {aliases.map((alias) => (
                  <li key={alias.alias_name} className="flex items-center justify-between gap-2 py-1.5 text-[13px]">
                    <span className="flex items-center gap-2">
                      <Chip tone="outline" mono>
                        @{alias.alias_name}
                      </Chip>
                      <span className="text-muted">version {alias.version_num}</span>
                    </span>
                    {canManage ? (
                      <span className="flex items-center gap-1">
                        <Button size="sm" variant="ghost" icon={MoveRight} onClick={() => setAliasing({ alias: alias.alias_name ?? "" })} aria-label={`Move @${alias.alias_name}`}>
                          Move
                        </Button>
                        <Button size="sm" variant="ghost" icon={X} onClick={() => setRemoving(alias.alias_name ?? null)} aria-label={`Remove @${alias.alias_name}`}>
                          Remove
                        </Button>
                      </span>
                    ) : null}
                  </li>
                ))}
              </ul>
            )}
          </Card>
          <Card
            title="Versions"
            description="Newest first. A version is usable once its files are finalized (Ready)."
            actions={
              canVersion ? (
                <Button size="sm" variant="primary" icon={Plus} onClick={() => setCreating(true)}>
                  New version
                </Button>
              ) : null
            }
            flush
          >
            <DataTable
              aria-label={`Versions of ${name}`}
              urlPrefix="v_"
              columns={versionColumns(aliases)}
              rows={versions.data}
              rowKey={(row) => String(row.version)}
              error={versions.error}
              onRetry={() => void versions.refetch()}
              defaultSort={{ id: "version", desc: true }}
              empty={
                <EmptyState
                  kind="no-data"
                  compact
                  title="No versions"
                  description="Register a version from model artifacts; it needs CREATE MODEL VERSION on this model."
                />
              }
            />
          </Card>
        </div>
      </TabPanel>
      <TabPanel value="details">
        {data ? (
          <FactsCard
            facts={[
              { label: "Full name", value: data.full_name ?? name, mono: true },
              { label: "Storage location", value: data.storage_location ?? "-", mono: true },
              { label: "Owner", value: data.owner },
              ...auditFacts(data),
            ]}
          />
        ) : null}
      </TabPanel>
      <TabPanel value="permissions">
        <PermissionsPanel type="registered_model" fullName={name} owner={data?.owner} />
      </TabPanel>
      <CreateVersionDialog model={name} storageLocation={data?.storage_location} open={creating} onOpenChange={setCreating} />
      <ConfirmDialog
        open={removing !== null}
        onOpenChange={(open) => {
          if (!open) {
            setRemoving(null);
            removeAlias.reset();
          }
        }}
        title="Remove alias"
        description={
          <>
            Removes <span className="font-mono text-ink">@{removing}</span>; the version stays. Serving endpoints and code that load the model by this alias stop
            resolving it.
          </>
        }
        confirmLabel="Remove alias"
        pending={removeAlias.isPending}
        error={removeAlias.error}
        onConfirm={() =>
          removing &&
          removeAlias.mutate(removing, {
            onSuccess: () => {
              toast({ title: `Alias @${removing} removed from ${name}.` });
              setRemoving(null);
            },
          })
        }
      />
      {aliasing ? (
        <AliasDialog
          key={aliasing.alias}
          model={name}
          aliases={aliases}
          versions={versions.data ?? []}
          initialAlias={aliasing.alias}
          open
          onOpenChange={(open) => !open && setAliasing(null)}
        />
      ) : null}
    </ObjectDetailFrame>
  );
}
