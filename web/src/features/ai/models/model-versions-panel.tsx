"use client";

import { Server } from "lucide-react";
import { Button, Chip, DataTable, EmptyState, SlideOver, StatusPill, type Column } from "@/components/kit";
import { useModelVersions } from "@/features/catalog/objects/queries";
import { formatTimestamp } from "@/lib/format";
import type { ModelVersion, RegisteredModel } from "@/lib/api/types";
import { AgentVersionsSection } from "../agents/agent-versions-section";

type Props = { name: string; model: RegisteredModel | undefined; onClose: () => void; onServe: (version: string) => void };

const STATUS: Record<ModelVersion["status"], { status: string; label: string }> = {
  READY: { status: "ready", label: "Ready" },
  PENDING_REGISTRATION: { status: "pending", label: "Pending" },
  FAILED_REGISTRATION: { status: "failed", label: "Failed" },
};

/** Versions and aliases of one model, each with a Serve action (?model=); agent versions (kind agent) show their definition. */
export function ModelVersionsPanel({ name, model, onClose, onServe }: Props) {
  const versions = useModelVersions(name);
  const aliases = model?.aliases ?? [];
  const columns: Column<ModelVersion>[] = [
    {
      id: "version",
      header: "Version",
      numeric: true,
      cell: (row) => <span className="font-medium text-ink">{row.version}</span>,
      sortValue: (row) => row.version,
      flags: (row) => [...aliases.filter((a) => a.version_num === row.version).map((a) => `@${a.alias_name}`), ...(row.kind === "agent" ? ["agent"] : [])],
    },
    { id: "status", header: "Status", cell: (row) => <StatusPill status={STATUS[row.status].status} label={STATUS[row.status].label} /> },
    { id: "created", header: "Created", flex: true, cell: (row) => formatTimestamp(row.created_at), sortValue: (row) => row.created_at ?? 0 },
    {
      id: "serve",
      header: "Actions",
      cell: (row) => (
        <Button size="sm" variant="ghost" icon={Server} disabled={row.status !== "READY"} onClick={() => onServe(String(row.version))} aria-label={`Serve version ${row.version}`}>
          Serve
        </Button>
      ),
    },
  ];

  return (
    <SlideOver open onOpenChange={(open) => !open && onClose()} title={name} subtitle="Versions and aliases. Serve an alias to follow whichever version it points at.">
      <div className="flex flex-col gap-4">
        <section aria-label="Aliases" className="flex flex-col gap-1.5">
          <h3 className="text-xs font-semibold text-ink">Aliases</h3>
          {aliases.length === 0 ? (
            <p className="text-xs text-muted">No aliases. Holders of MANAGE on the model set them on its catalog page.</p>
          ) : (
            <ul className="flex flex-col divide-y divide-border">
              {aliases.map((alias) => (
                <li key={alias.alias_name} className="flex items-center justify-between gap-2 py-1.5">
                  <span className="flex items-center gap-2 text-[13px]">
                    <Chip tone="outline" mono>
                      @{alias.alias_name}
                    </Chip>
                    <span className="text-muted">version {alias.version_num}</span>
                  </span>
                  <Button size="sm" variant="ghost" icon={Server} onClick={() => onServe(alias.alias_name ?? "")} aria-label={`Serve @${alias.alias_name}`}>
                    Serve
                  </Button>
                </li>
              ))}
            </ul>
          )}
        </section>
        <DataTable
          aria-label={`Versions of ${name}`}
          urlPrefix="mv_"
          columns={columns}
          rows={versions.data}
          rowKey={(row) => String(row.version)}
          error={versions.error}
          onRetry={() => void versions.refetch()}
          defaultSort={{ id: "version", desc: true }}
          empty={<EmptyState kind="no-data" compact title="No versions" description="Register a version on the model's catalog page." />}
        />
        <AgentVersionsSection model={name} versions={versions.data} />
      </div>
    </SlideOver>
  );
}
