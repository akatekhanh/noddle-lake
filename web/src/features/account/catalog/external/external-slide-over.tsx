"use client";

import { KeyRound, Pencil, PlugZap, Trash2 } from "lucide-react";
import { useState, type ReactNode } from "react";
import { Button, Card, ConfirmDialog, ErrorBanner, Skeleton, SlideOver, useToast } from "@/components/kit";
import { PermissionsPanel } from "@/features/permissions/permissions-panel";
import { formatTimestamp } from "@/lib/format";
import type { Connection, ConnectionType } from "@/lib/api/types";
import { EditConnectionDialog, SetConnectionSecretDialog } from "./connection-dialogs";
import { secretOptionLabels } from "./connection-options";
import { useDeleteExternal, useExternalObject, type AttachedWorkspace, type ExternalKind } from "./queries";

const NOUN: Record<ExternalKind, string> = {
  storage_credential: "Storage credential",
  external_location: "External location",
  connection: "Connection",
  service_credential: "Service credential",
};

type Fact = [label: string, value: ReactNode, mono?: boolean];

function str(value: unknown): string {
  return typeof value === "string" && value !== "" ? value : "-";
}

function factsOf(kind: ExternalKind, data: Record<string, unknown>): Fact[] {
  const common: Fact[] = [
    ["Owner", str(data.owner)],
    ["Created", typeof data.created_at === "number" ? `${formatTimestamp(data.created_at)} by ${str(data.created_by)}` : "-"],
  ];
  switch (kind) {
    case "storage_credential":
      return [
        ["Kind", data.kind === "s3_access_key" ? "Access key (write-only, never shown)" : "IAM role"],
        ["Role", str(data.role_arn), true],
        ["Read only", data.read_only ? "Yes" : "No"],
        ["Used for managed storage", data.used_for_managed_storage ? "Yes" : "No"],
        ...common,
      ];
    case "external_location":
      return [["URL", str(data.url), true], ["Storage credential", str(data.credential_name)], ["Read only", data.read_only ? "Yes" : "No"], ...common];
    case "connection": {
      const options = Object.entries((data.options ?? {}) as Record<string, string>);
      const secrets = secretOptionLabels(data.connection_type as ConnectionType | undefined);
      return [
        ["Type", str(data.connection_type)],
        ...options.map(([key, value]): Fact => [key, value, true]),
        ...(secrets.length > 0 ? [["Secret options", `${secrets.join(", ")} - write-only, kept in a workspace's data plane (Set secret)`] as Fact] : []),
        ...common,
      ];
    }
    case "service_credential":
      return [["Purpose", str(data.purpose)], ["Role", str(data.role_arn), true], ...common];
  }
}

type Props = {
  kind: ExternalKind;
  name: string | null;
  onClose: () => void;
  /** Workspaces attached to the metastore: where a connection's secrets can be stored. */
  attached: AttachedWorkspace[];
};

/**
 * One external data securable: facts, its grants, delete (MANAGE or owner).
 * A connection also offers Edit (non-secret options) and Set secret (secret
 * options, stored in a workspace's data plane).
 */
export function ExternalSlideOver({ kind, name, onClose, attached }: Props) {
  const item = useExternalObject(kind, name);
  const remove = useDeleteExternal(kind);
  const [deleting, setDeleting] = useState(false);
  const [editing, setEditing] = useState(false);
  const [settingSecret, setSettingSecret] = useState(false);
  const { toast } = useToast();
  const data = item.data;
  return (
    <SlideOver
      open={name !== null}
      onOpenChange={(open) => !open && onClose()}
      title={name ?? NOUN[kind]}
      subtitle={NOUN[kind]}
      actions={
        data ? (
          <>
            {kind === "connection" ? (
              <>
                <Button size="sm" variant="ghost" icon={Pencil} onClick={() => setEditing(true)}>
                  Edit
                </Button>
                {secretOptionLabels(data.connection_type as ConnectionType | undefined).length > 0 ? (
                  <Button size="sm" variant="ghost" icon={KeyRound} onClick={() => setSettingSecret(true)}>
                    Set secret
                  </Button>
                ) : null}
              </>
            ) : null}
            <Button size="sm" variant="ghost" icon={Trash2} onClick={() => setDeleting(true)}>
              Delete
            </Button>
          </>
        ) : null
      }
      expandable
    >
      {item.isError ? (
        <ErrorBanner error={item.error} onRetry={() => void item.refetch()} />
      ) : !data || name === null ? (
        <Skeleton className="h-40 w-full" />
      ) : (
        <div className="flex flex-col gap-4">
          <Card title="About" description={data.comment ?? undefined}>
            <dl className="grid grid-cols-1 gap-x-6 gap-y-2.5 sm:grid-cols-[max-content_1fr]">
              {factsOf(kind, data).map(([label, value, mono]) => (
                <div key={label} className="contents">
                  <dt className="text-xs text-muted">{label}</dt>
                  <dd className={mono ? "font-mono text-xs break-all text-foreground" : "text-[13px] break-words text-foreground"}>{value}</dd>
                </div>
              ))}
            </dl>
          </Card>
          {kind === "external_location" ? (
            <Card title="Test connection" description="Checks that the credential can list, read and write under the URL.">
              <div className="flex flex-wrap items-center gap-3">
                <Button size="sm" icon={PlugZap} disabled>
                  Test connection
                </Button>
                <p className="text-xs text-muted">Not available yet: the API has no validation operation for external locations.</p>
              </div>
            </Card>
          ) : null}
          <PermissionsPanel type={kind} fullName={name} owner={data.owner} />
        </div>
      )}
      {kind === "connection" && data && name ? (
        <>
          {editing ? <EditConnectionDialog open onOpenChange={setEditing} connection={data as Connection} /> : null}
          <SetConnectionSecretDialog
            open={settingSecret}
            onOpenChange={setSettingSecret}
            name={name}
            type={(data.connection_type ?? "POSTGRESQL") as ConnectionType}
            attached={attached}
          />
        </>
      ) : null}
      <ConfirmDialog
        open={deleting}
        onOpenChange={(open) => {
          setDeleting(open);
          if (!open) remove.reset();
        }}
        title={`Delete ${NOUN[kind].toLowerCase()}`}
        description={
          <>
            Deletes <span className="font-medium text-ink">{name}</span> and every grant on it.
            {kind === "storage_credential" ? " External locations that use it stop working." : null}
            {kind === "external_location" ? " Its files stay in storage; external tables and volumes under it lose access." : null}
            {kind === "connection" ? " Its secret options are deleted from the data plane; foreign catalogs and serving endpoints on it stop working." : null}
          </>
        }
        confirmLabel="Delete"
        pending={remove.isPending}
        error={remove.error}
        onConfirm={() =>
          name &&
          remove.mutate(name, {
            onSuccess: () => {
              toast({ title: `${NOUN[kind]} ${name} deleted.` });
              setDeleting(false);
              onClose();
            },
          })
        }
      />
    </SlideOver>
  );
}
