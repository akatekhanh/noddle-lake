"use client";

import type { UseQueryResult } from "@tanstack/react-query";
import { Plus } from "lucide-react";
import { useState, type ReactNode } from "react";
import { Button, Card, Chip, DataTable, Toolbar, type Column } from "@/components/kit";
import { CopyButton, ListEmpty, NameCell, PrincipalChip, RelativeTime, useListShortcuts } from "@/components/patterns";
import { includesText } from "@/lib/format";
import type { Connection, ExternalLocation, ServiceCredential, StorageCredential } from "@/lib/api/types";
import { useUrlState } from "@/lib/url-state";
import { CreateConnectionDialog } from "./create-connection-dialog";
import { CreateExternalLocationDialog } from "./create-external-location-dialog";
import { CreateServiceCredentialDialog } from "./create-service-credential-dialog";
import { CreateStorageCredentialDialog } from "./create-storage-credential-dialog";
import { useConnections, useExternalLocations, useServiceCredentials, useStorageCredentials, type AttachedWorkspace, type ExternalKind } from "./queries";

/** ?item= names the securable open in the detail slide-over (?drawer= is the permissions explainer's). */
export const ITEM_PARAM = "item";

type Base = { name?: string; owner?: string; comment?: string | null; created_at?: number };

type FrameProps<T extends Base> = {
  kind: ExternalKind;
  label: string;
  query: UseQueryResult<T[]>;
  columns: Column<T>[];
  createLabel: string;
  empty: string;
  dialog: (open: boolean, onOpenChange: (open: boolean) => void, onCreated: (name: string) => void) => ReactNode;
};

function ExternalListFrame<T extends Base>({ kind, label, query, columns, createLabel, empty, dialog }: FrameProps<T>) {
  const { get, patch } = useUrlState();
  const [creating, setCreating] = useState(false);
  useListShortcuts({ onNew: () => setCreating(true) });
  const filter = get("q") ?? "";
  const rows = query.data?.filter((row) => includesText(row.name ?? "", filter) || includesText(row.comment ?? "", filter) || includesText(row.owner ?? "", filter));
  const create = (
    <Button size="sm" variant="primary" icon={Plus} onClick={() => setCreating(true)} aria-keyshortcuts="n">
      {createLabel}
    </Button>
  );
  return (
    <>
      <Toolbar search={{ value: filter, onChange: (value) => patch({ q: value, page: null }), placeholder: `Filter ${label.toLowerCase()} by name, owner or comment` }}>
        {create}
      </Toolbar>
      <Card flush>
        <DataTable
          aria-label={label}
          urlPrefix={`${kind}_`}
          columns={columns}
          rows={rows}
          rowKey={(row) => row.name ?? ""}
          error={query.error}
          onRetry={() => void query.refetch()}
          onRowClick={(row) => patch({ [ITEM_PARAM]: row.name ?? null }, "push")}
          activeKey={get(ITEM_PARAM)}
          rowActions={(row) => (row.name ? <CopyButton value={row.name} label={`Copy name ${row.name}`} /> : null)}
          defaultSort={{ id: "name", desc: false }}
          empty={<ListEmpty filtered={filter !== ""} noun={label.toLowerCase()} onClear={() => patch({ q: null })} description={empty} />}
        />
      </Card>
      {dialog(creating, setCreating, (name) => patch({ [ITEM_PARAM]: name }, "push"))}
    </>
  );
}

function name<T extends Base>(flags: (row: T) => string[] = () => []): Column<T> {
  return {
    id: "name",
    header: "Name",
    cell: (row) => <NameCell name={<span className="break-all">{row.name}</span>} secondary={row.comment ? <span className="break-words">{row.comment}</span> : undefined} />,
    sortValue: (row) => row.name ?? "",
    flags,
  };
}

function owner<T extends Base>(): Column<T> {
  return { id: "owner", header: "Owner", cell: (row) => <PrincipalChip name={row.owner} />, sortValue: (row) => row.owner ?? "", hideBelow: "sm" };
}

function created<T extends Base>(): Column<T> {
  return { id: "created", header: "Created", cell: (row) => <RelativeTime ms={row.created_at} />, sortValue: (row) => row.created_at ?? 0, hideBelow: "md" };
}

const mono = (text: string | null | undefined) => <span className="font-mono text-xs break-all">{text || "-"}</span>;

export function StorageCredentialsList() {
  return (
    <ExternalListFrame<StorageCredential>
      kind="storage_credential"
      label="Storage credentials"
      query={useStorageCredentials()}
      columns={[
        name((row) => [row.kind === "s3_access_key" ? "access key" : "role", ...(row.read_only ? ["read only"] : [])]),
        owner(),
        { id: "role", header: "Role", flex: true, cell: (row) => mono(row.role_arn ?? (row.kind === "s3_access_key" ? "Access key (write-only)" : null)) },
        created(),
      ]}
      createLabel="Create credential"
      empty="A storage credential lets the metastore reach storage outside its root; external locations use it."
      dialog={(open, onOpenChange, onCreated) => <CreateStorageCredentialDialog open={open} onOpenChange={onOpenChange} onCreated={onCreated} />}
    />
  );
}

export function ExternalLocationsList() {
  return (
    <ExternalListFrame<ExternalLocation>
      kind="external_location"
      label="External locations"
      query={useExternalLocations()}
      columns={[
        name((row) => (row.read_only ? ["read only"] : [])),
        { id: "url", header: "URL", flex: true, cell: (row) => mono(row.url) },
        { id: "credential", header: "Credential", cell: (row) => row.credential_name ?? "-", sortValue: (row) => row.credential_name ?? "", hideBelow: "sm" },
        owner(),
      ]}
      createLabel="Create location"
      empty="An external location pairs a storage path with a storage credential; external tables and volumes live under one."
      dialog={(open, onOpenChange, onCreated) => <CreateExternalLocationDialog open={open} onOpenChange={onOpenChange} onCreated={onCreated} />}
    />
  );
}

export function ConnectionsList({ attached }: { attached: AttachedWorkspace[] }) {
  return (
    <ExternalListFrame<Connection>
      kind="connection"
      label="Connections"
      query={useConnections()}
      columns={[
        name(),
        { id: "type", header: "Type", cell: (row) => <Chip tone="outline">{row.connection_type ?? "-"}</Chip>, sortValue: (row) => row.connection_type ?? "" },
        { id: "target", header: "Target", flex: true, cell: (row) => mono(row.options?.base_url ?? row.options?.host) },
        owner(),
      ]}
      createLabel="Create connection"
      empty="Connections reach other databases (POSTGRESQL, MYSQL), HTTP services and OpenAI-compatible model providers."
      dialog={(open, onOpenChange, onCreated) => <CreateConnectionDialog open={open} onOpenChange={onOpenChange} onCreated={onCreated} attached={attached} />}
    />
  );
}

export function ServiceCredentialsList() {
  return (
    <ExternalListFrame<ServiceCredential>
      kind="service_credential"
      label="Service credentials"
      query={useServiceCredentials()}
      columns={[name(), owner(), { id: "role", header: "Role", flex: true, cell: (row) => mono(row.role_arn) }, created()]}
      createLabel="Create credential"
      empty="A service credential lets jobs call a cloud service as a role; using it needs ACCESS on it."
      dialog={(open, onOpenChange, onCreated) => <CreateServiceCredentialDialog open={open} onOpenChange={onOpenChange} onCreated={onCreated} />}
    />
  );
}
