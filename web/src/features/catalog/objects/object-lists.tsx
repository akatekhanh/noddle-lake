"use client";

import type { UseQueryResult } from "@tanstack/react-query";
import { Plus } from "lucide-react";
import { useRouter } from "next/navigation";
import { useState, type ReactNode } from "react";
import { Card, DataTable, EmptyState, Toolbar, type Column } from "@/components/kit";
import { BrowseOnlyName, GatedButton, NameCell, ObjectIcon, PrincipalChip } from "@/components/patterns";
import { useAccess } from "@/features/permissions/use-access";
import { formatTimestamp, includesText } from "@/lib/format";
import type { RegisteredModel, UcFunction, Volume } from "@/lib/api/types";
import { useUrlState } from "@/lib/url-state";
import type { ObjectKind } from "../paths";
import { QueryFailure } from "../shared/query-state";
import { useSchema } from "../queries";
import { useObjectHref } from "../use-catalog-href";
import { CreateFunctionDialog } from "./create-function-dialog";
import { CreateModelDialog } from "./create-model-dialog";
import { CreateVolumeDialog } from "./create-volume-dialog";
import { signature } from "./format";
import { useFunctions, useModels, useVolumes } from "./queries";

type Named = { name?: string; browse_only?: boolean };

type FrameProps<T extends Named> = {
  kind: ObjectKind;
  noun: string;
  catalog: string;
  schema: string;
  query: UseQueryResult<T[]>;
  columns: Column<T>[];
  createLabel: string;
  emptyText: string;
  privilege: string;
  dialog: (open: boolean, onOpenChange: (open: boolean) => void) => ReactNode;
};

/**
 * Filter, create button and table shared by the schema's Volumes, Functions
 * and Models tabs. Create is gated on the schema's effective permissions
 * (the create privilege and USE SCHEMA), shown disabled with the reason.
 */
function ObjectListFrame<T extends Named>({ kind, noun, catalog, schema, query, columns, createLabel, emptyText, privilege, dialog }: FrameProps<T>) {
  const router = useRouter();
  const objectHref = useObjectHref();
  const { get, patch } = useUrlState();
  const [creating, setCreating] = useState(false);
  const schemaName = `${catalog}.${schema}`;
  const owner = useSchema(catalog, schema).data?.owner;
  const access = useAccess("schema", schemaName, { owner });
  const canCreate = access.holds(privilege);
  const filter = get("q") ?? "";
  const rows = query.data?.filter((row) => includesText(row.name ?? "", filter));

  if (query.isError) {
    return <QueryFailure error={query.error} onRetry={() => void query.refetch()} what={`schema's ${noun}s`} privilege="USE SCHEMA" securable={schemaName} type="schema" owner={owner} />;
  }
  return (
    <>
      <Toolbar search={{ value: filter, onChange: (value) => patch({ q: value, page: null }), placeholder: `Filter ${noun}s` }}>
        <GatedButton
          allowed={canCreate}
          checking={access.loading}
          reason={`${access.missing(privilege) ?? ""}${access.known ? ` ${access.ask}` : ""}`}
          size="sm"
          variant="primary"
          icon={Plus}
          onClick={() => setCreating(true)}
        >
          {createLabel}
        </GatedButton>
      </Toolbar>
      <Card flush>
        <DataTable
          aria-label={`${noun[0]!.toUpperCase()}${noun.slice(1)}s in ${catalog}.${schema}`}
          columns={columns}
          rows={rows}
          rowKey={(row) => row.name ?? ""}
          onRowClick={(row) => router.push(objectHref(catalog, schema, row.name ?? "", kind))}
          defaultSort={{ id: "name", desc: false }}
          empty={
            filter ? (
              <EmptyState kind="no-matches" description={`No ${noun} name contains "${filter}".`} />
            ) : (
              <EmptyState kind="no-data" title={`No ${noun}s you can see`} description={`${emptyText} Creating one needs ${privilege} on the schema.`} />
            )
          }
        />
      </Card>
      {dialog(creating, setCreating)}
    </>
  );
}

function nameColumn<T extends Named>(kind: ObjectKind, flags: (row: T) => string[]): Column<T> {
  return {
    id: "name",
    header: "Name",
    cell: (row) => (
      <NameCell icon={<ObjectIcon kind={kind} size="md" tile browseOnly={row.browse_only} />} name={<BrowseOnlyName name={row.name} browseOnly={row.browse_only} className="break-all" />} />
    ),
    sortValue: (row) => row.name ?? "",
    flags,
  };
}

type Common = { owner?: string; comment?: string | null; created_at?: number };

function ownerColumn<T extends Common>(): Column<T> {
  return { id: "owner", header: "Owner", cell: (row) => (row.owner ? <PrincipalChip name={row.owner} /> : "-"), sortValue: (row) => row.owner ?? "", hideBelow: "sm" };
}

function createdColumn<T extends Common>(): Column<T> {
  return { id: "created", header: "Created", numeric: true, cell: (row) => formatTimestamp(row.created_at), sortValue: (row) => row.created_at ?? 0, hideBelow: "md" };
}

const volumeColumns: Column<Volume>[] = [
  nameColumn<Volume>("volume", (row) => (row.volume_type ? [row.volume_type.toLowerCase()] : [])),
  ownerColumn<Volume>(),
  {
    id: "location",
    header: "Storage location",
    flex: true,
    cell: (row) => <span className="font-mono text-xs break-all">{row.storage_location ?? "-"}</span>,
  },
  createdColumn<Volume>(),
];

const functionColumns: Column<UcFunction>[] = [
  nameColumn<UcFunction>("function", () => []),
  ownerColumn<UcFunction>(),
  { id: "signature", header: "Signature", flex: true, cell: (row) => <span className="font-mono text-xs break-all">{signature(row)}</span> },
  createdColumn<UcFunction>(),
];

const modelColumns: Column<RegisteredModel>[] = [
  nameColumn<RegisteredModel>("model", (row) => (row.aliases ?? []).map((a) => `@${a.alias_name}`)),
  ownerColumn<RegisteredModel>(),
  { id: "comment", header: "Comment", flex: true, cell: (row) => row.comment ?? <span className="text-muted">-</span> },
  createdColumn<RegisteredModel>(),
];

type Props = { catalog: string; schema: string };

export function VolumesList({ catalog, schema }: Props) {
  return (
    <ObjectListFrame
      kind="volume"
      noun="volume"
      catalog={catalog}
      schema={schema}
      query={useVolumes(catalog, schema)}
      columns={volumeColumns}
      createLabel="Create volume"
      emptyText="Volumes hold files - managed under the schema's storage, or external in an external location."
      privilege="CREATE VOLUME"
      dialog={(open, onOpenChange) => <CreateVolumeDialog catalog={catalog} schema={schema} open={open} onOpenChange={onOpenChange} />}
    />
  );
}

export function FunctionsList({ catalog, schema }: Props) {
  return (
    <ObjectListFrame
      kind="function"
      noun="function"
      catalog={catalog}
      schema={schema}
      query={useFunctions(catalog, schema)}
      columns={functionColumns}
      createLabel="Create function"
      emptyText="SQL functions; row filters and column masks are functions too."
      privilege="CREATE FUNCTION"
      dialog={(open, onOpenChange) => <CreateFunctionDialog catalog={catalog} schema={schema} open={open} onOpenChange={onOpenChange} />}
    />
  );
}

export function ModelsList({ catalog, schema }: Props) {
  return (
    <ObjectListFrame
      kind="model"
      noun="model"
      catalog={catalog}
      schema={schema}
      query={useModels(catalog, schema)}
      columns={modelColumns}
      createLabel="Create model"
      emptyText="Registered models with their versions and aliases."
      privilege="CREATE MODEL"
      dialog={(open, onOpenChange) => <CreateModelDialog catalog={catalog} schema={schema} open={open} onOpenChange={onOpenChange} />}
    />
  );
}
