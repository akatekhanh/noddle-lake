"use client";

import { Archive } from "lucide-react";
import { Button, Card, Chip, DataTable, EmptyState, StatusPill, useToast, type Column } from "@/components/kit";
import { formatBytes } from "@/features/insights/format";
import type { DatabaseBackup } from "@/lib/api/endpoints/oltp";
import { formatTimestamp } from "@/lib/format";
import type { DatabaseInstance } from "@/lib/api/types";
import { useBackups, useCanManageInstance, useCreateBackup } from "../queries";

const columns: Column<DatabaseBackup>[] = [
  { id: "created", header: "Taken", flex: true, cell: (row) => formatTimestamp(row.created_at), sortValue: (row) => row.created_at },
  { id: "kind", header: "Kind", cell: (row) => <Chip>{row.kind ?? "scheduled"}</Chip>, sortValue: (row) => row.kind ?? "", hideBelow: "sm" },
  { id: "state", header: "State", cell: (row) => <StatusPill status={row.state} />, sortValue: (row) => row.state },
  { id: "size", header: "Size", numeric: true, cell: (row) => formatBytes(row.size_bytes), sortValue: (row) => row.size_bytes ?? -1, hideBelow: "sm" },
  { id: "expires", header: "Kept until", numeric: true, cell: (row) => formatTimestamp(row.expires_at), sortValue: (row) => row.expires_at ?? 0, hideBelow: "md" },
];

/** Daily scheduled backups and manual ones; "Back up now" needs CAN_MANAGE. */
export function BackupsTab({ instance }: { instance: DatabaseInstance }) {
  const backups = useBackups(instance.name);
  const create = useCreateBackup(instance.name);
  const canManage = useCanManageInstance(instance);
  const { toast } = useToast();
  const takeNow = () =>
    create.mutate(undefined, {
      onSuccess: () => toast({ title: `Backup of ${instance.name} started.` }),
      onError: (error) => toast({ title: "Backup refused", description: error.message, tone: "error" }),
    });
  return (
    <Card
      title="Backups"
      description="Scheduled backups run daily and are kept for the instance's retention. Taking one now needs CAN_MANAGE."
      actions={
        <Button
          size="sm"
          variant="primary"
          icon={Archive}
          loading={create.isPending}
          disabled={canManage === false || instance.state === "PROVISIONING"}
          onClick={takeNow}
        >
          Back up now
        </Button>
      }
      flush
    >
      <DataTable
        aria-label={`Backups of ${instance.name}`}
        urlPrefix="bk_"
        columns={columns}
        rows={backups.data}
        rowKey={(row) => row.backup_id}
        error={backups.error}
        onRetry={() => void backups.refetch()}
        defaultSort={{ id: "created", desc: true }}
        empty={<EmptyState kind="no-data" compact title="No backups yet" description="The first scheduled backup runs within a day of creation." />}
      />
    </Card>
  );
}
