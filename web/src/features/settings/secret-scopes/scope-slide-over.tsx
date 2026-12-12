"use client";

import { Trash2 } from "lucide-react";
import { useState } from "react";
import { Button, Card, ConfirmDialog, DataTable, EmptyState, SlideOver, TabPanel, Tabs, useToast, type Column } from "@/components/kit";
import { ObjectPermissionsPanel } from "@/features/permissions/object";
import { formatTimestamp } from "@/lib/format";
import type { SecretKey, SecretScope } from "@/lib/api/types";
import { useDeleteSecret, useDeleteSecretScope, useSecrets } from "../queries";
import { PutSecretForm } from "./put-secret-form";

function secretColumns(onDelete: (key: string) => void): Column<SecretKey>[] {
  return [
    { id: "key", header: "Key", flex: true, cell: (row) => <span className="font-mono text-xs break-all">{row.key}</span>, sortValue: (row) => row.key ?? "" },
    { id: "updated", header: "Updated", numeric: true, cell: (row) => formatTimestamp(row.updated_at), sortValue: (row) => row.updated_at ?? 0 },
    {
      id: "actions",
      header: "",
      cell: (row) =>
        row.key ? (
          <Button size="sm" variant="ghost" onClick={() => onDelete(row.key!)} aria-label={`Delete secret ${row.key}`}>
            Delete
          </Button>
        ) : null,
    },
  ];
}

type Props = { workspaceId: string; scope: SecretScope | null; onClose: () => void };

/**
 * One secret scope: its keys (READ, from the metastore), put or delete a
 * secret (WRITE, on the data plane's query gateway), its ACL and delete (MANAGE).
 */
export function ScopeSlideOver({ workspaceId, scope, onClose }: Props) {
  const secrets = useSecrets(scope?.id ?? null);
  const remove = useDeleteSecretScope(workspaceId);
  const { toast } = useToast();
  const [tab, setTab] = useState("secrets");
  const [deleting, setDeleting] = useState(false);
  const [deletingKey, setDeletingKey] = useState<string | null>(null);
  const removeSecret = useDeleteSecret(workspaceId, scope?.id ?? "");
  return (
    <SlideOver
      open={scope !== null}
      onOpenChange={(open) => {
        if (!open) {
          setTab("secrets");
          onClose();
        }
      }}
      title={scope?.name ?? "Secret scope"}
      subtitle={scope?.created_by ? `Created by ${scope.created_by}` : "Secret scope"}
      actions={
        scope ? (
          <Button size="sm" variant="ghost" icon={Trash2} onClick={() => setDeleting(true)}>
            Delete
          </Button>
        ) : null
      }
      expandable
    >
      {scope?.id ? (
        <Tabs
          aria-label="Secret scope sections"
          value={tab}
          onValueChange={setTab}
          items={[
            { value: "secrets", label: "Secrets" },
            { value: "permissions", label: "Permissions" },
          ]}
        >
          <TabPanel value="secrets">
            <div className="flex flex-col gap-3">
              <Card title="Keys" description="Values are never shown; jobs and computes in this workspace read them in the data plane." flush>
                <DataTable
                  aria-label={`Secrets in ${scope.name}`}
                  urlPrefix="sk_"
                  columns={secretColumns(setDeletingKey)}
                  rows={secrets.data}
                  rowKey={(row) => row.key ?? ""}
                  error={secrets.error}
                  onRetry={() => void secrets.refetch()}
                  defaultSort={{ id: "key", desc: false }}
                  empty={<EmptyState kind="no-data" compact title="No secrets" description="Store a secret below; jobs reference it by scope and key." />}
                />
              </Card>
              <Card title="Put a secret" description="Needs WRITE on the scope.">
                <PutSecretForm workspaceId={workspaceId} scopeId={scope.id} scopeName={scope.name} />
              </Card>
            </div>
          </TabPanel>
          <TabPanel value="permissions">
            <ObjectPermissionsPanel objectType="secret-scopes" objectId={scope.id} objectLabel={`secret scope ${scope.name}`} manageLevel="MANAGE" />
            <p className="mt-2 text-xs text-muted">READ lists keys and reads values in jobs; WRITE also puts and deletes; MANAGE also changes this list. Scope-wide, never per secret.</p>
          </TabPanel>
        </Tabs>
      ) : null}
      <ConfirmDialog
        open={deletingKey !== null}
        onOpenChange={(open) => {
          if (!open) {
            setDeletingKey(null);
            removeSecret.reset();
          }
        }}
        title="Delete secret"
        description={
          <>
            Deletes <span className="font-mono text-ink">{deletingKey}</span> from {scope?.name} in the data plane. Jobs that read it fail.
          </>
        }
        confirmLabel="Delete secret"
        pending={removeSecret.isPending}
        error={removeSecret.error}
        onConfirm={() =>
          deletingKey &&
          removeSecret.mutate(deletingKey, {
            onSuccess: () => {
              toast({ title: `Secret ${deletingKey} deleted from ${scope?.name}.` });
              setDeletingKey(null);
            },
          })
        }
      />
      <ConfirmDialog
        open={deleting}
        onOpenChange={(open) => {
          setDeleting(open);
          if (!open) remove.reset();
        }}
        title="Delete secret scope"
        description={
          <>
            Deletes <span className="font-medium text-ink">{scope?.name}</span> and every secret in it from the data plane. Jobs that read them fail.
          </>
        }
        confirmLabel="Delete scope"
        pending={remove.isPending}
        error={remove.error}
        onConfirm={() =>
          scope?.id &&
          remove.mutate(scope.id, {
            onSuccess: () => {
              toast({ title: `Secret scope ${scope.name} deleted.` });
              setDeleting(false);
              onClose();
            },
          })
        }
      />
    </SlideOver>
  );
}
