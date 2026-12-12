"use client";

import { KeyRound } from "lucide-react";
import { useState } from "react";
import { Button, Card, ConfirmDialog, DataTable, Dialog, EmptyState, ErrorBanner, StatusPill, useToast, type Column } from "@/components/kit";
import { ShownOnce } from "@/features/credentials/shown-once";
import { formatTimestamp } from "@/lib/format";
import type { ScimServicePrincipal, ServicePrincipalSecret } from "@/lib/api/types";
import { useCreateServicePrincipalSecret, useDeleteServicePrincipalSecret, useServicePrincipalSecrets } from "./identity-queries";

/**
 * OAuth client secrets of a service principal (SERVICE_PRINCIPAL_MANAGER):
 * the list never carries values; a new secret's value is shown once in the
 * dialog that created it; revoking deletes it.
 */
export function ServicePrincipalSecrets({ sp }: { sp: ScimServicePrincipal }) {
  const id = sp.id ?? "";
  const secrets = useServicePrincipalSecrets(id);
  const create = useCreateServicePrincipalSecret(id);
  const revoke = useDeleteServicePrincipalSecret(id);
  const [revoking, setRevoking] = useState<ServicePrincipalSecret | null>(null);
  const { toast } = useToast();
  const issued = create.data;

  const columns: Column<ServicePrincipalSecret>[] = [
    {
      id: "secret",
      header: "Secret",
      flex: true,
      cell: (row) => <span className="font-mono text-xs break-all">{row.secret_hash ? `...${row.secret_hash}` : row.id}</span>,
    },
    { id: "status", header: "Status", cell: (row) => <StatusPill status={row.status === "ACTIVE" ? "active" : "cancelled"} label={row.status === "ACTIVE" ? "Active" : "Expired"} /> },
    { id: "created", header: "Created", numeric: true, cell: (row) => formatTimestamp(row.create_time), sortValue: (row) => row.create_time, hideBelow: "sm" },
    { id: "expires", header: "Expires", numeric: true, cell: (row) => formatTimestamp(row.expire_time), sortValue: (row) => row.expire_time ?? 0, hideBelow: "md" },
    {
      id: "actions",
      header: "",
      cell: (row) => (
        <Button size="sm" variant="ghost" onClick={() => setRevoking(row)} aria-label={`Revoke secret ${row.secret_hash ?? row.id}`}>
          Revoke
        </Button>
      ),
    },
  ];

  return (
    <>
      <Card
        title="OAuth secrets"
        description="Client secrets for the client-credentials flow. Each expires (730 days by default); values are stored hashed."
        actions={
          <Button size="sm" variant="primary" icon={KeyRound} loading={create.isPending} onClick={() => create.mutate()}>
            Generate secret
          </Button>
        }
        flush
      >
        {create.error ? (
          <div className="p-3">
            <ErrorBanner error={create.error} />
          </div>
        ) : null}
        <DataTable
          aria-label={`Secrets of ${sp.displayName ?? id}`}
          urlPrefix="sec_"
          columns={columns}
          rows={secrets.data}
          rowKey={(row) => row.id}
          error={secrets.error}
          onRetry={() => void secrets.refetch()}
          defaultSort={{ id: "created", desc: true }}
          empty={<EmptyState kind="no-data" compact title="No secrets" description="Generate a secret to let automation sign in as this service principal." />}
        />
      </Card>
      <Dialog
        open={issued !== undefined}
        onOpenChange={(open) => !open && create.reset()}
        title="New secret"
        dismissible={false}
        footer={
          <Button variant="primary" onClick={() => create.reset()}>
            Done
          </Button>
        }
      >
        {issued ? (
          <ShownOnce
            instruction="Store it in your automation's secret store, then exchange it at the OAuth token endpoint."
            values={[
              { label: "Client id", value: sp.applicationId ?? "" },
              { label: "Client secret", value: issued.secret ?? "" },
            ]}
          />
        ) : null}
      </Dialog>
      <ConfirmDialog
        open={revoking !== null}
        onOpenChange={(open) => {
          if (!open) {
            setRevoking(null);
            revoke.reset();
          }
        }}
        title="Revoke secret"
        description="Automation using this secret can no longer get tokens. Tokens already issued expire within the hour."
        confirmLabel="Revoke"
        pending={revoke.isPending}
        error={revoke.error}
        onConfirm={() =>
          revoking &&
          revoke.mutate(revoking.id, {
            onSuccess: () => {
              toast({ title: "Secret revoked." });
              setRevoking(null);
            },
          })
        }
      />
    </>
  );
}
