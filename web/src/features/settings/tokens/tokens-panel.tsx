"use client";

import { Plus } from "lucide-react";
import { useState } from "react";
import { Button, Card, ConfirmDialog, DataTable, EmptyState, useToast, type Column } from "@/components/kit";
import { ObjectPermissionsPanel } from "@/features/permissions/object";
import { isApiError } from "@/lib/api/errors";
import { formatTimestamp } from "@/lib/format";
import type { PersonalAccessToken } from "@/lib/api/types";
import { useSession } from "@/lib/session/session-context";
import { useRevokeToken, useTokens } from "../queries";
import { CreateTokenDialog } from "./create-token-dialog";

type Props = { workspaceId: string; workspaceName: string; admin: boolean };

/**
 * Personal access tokens: the caller's own (CAN_USE) - generate (value shown
 * once), revoke; workspace admins (CAN_MANAGE) also see everyone's and set
 * who may use tokens at all.
 */
export function TokensPanel({ workspaceId, workspaceName, admin }: Props) {
  const tokens = useTokens(workspaceId);
  const revoke = useRevokeToken(workspaceId);
  const { principal: me } = useSession();
  const { toast } = useToast();
  const [creating, setCreating] = useState(false);
  const [revoking, setRevoking] = useState<PersonalAccessToken | null>(null);

  if (isApiError(tokens.error) && tokens.error.code === "PERMISSION_DENIED") {
    return <EmptyState kind="no-permission" compact description="Personal access tokens need CAN_USE on tokens; ask a workspace admin." />;
  }

  const columns: Column<PersonalAccessToken>[] = [
    {
      id: "comment",
      header: "Token",
      flex: true,
      cell: (row) => (
        <span className="flex flex-col">
          <span className="break-words text-ink">{row.comment || "No comment"}</span>
          <span className="font-mono text-[11px] break-all text-muted">{row.id}</span>
          {/* Phones: the Expires column is hidden so Revoke stays on screen. */}
          <span className="text-[11px] text-muted sm:hidden">Expires {row.expires_at ? formatTimestamp(row.expires_at) : "never"}</span>
        </span>
      ),
      sortValue: (row) => row.comment ?? "",
      flags: (row) => (row.owner === me ? ["yours"] : []),
    },
    ...(admin ? [{ id: "owner", header: "Owner", cell: (row: PersonalAccessToken) => row.owner ?? "-", sortValue: (row: PersonalAccessToken) => row.owner ?? "" }] : []),
    { id: "created", header: "Created", numeric: true, cell: (row) => formatTimestamp(row.created_at), sortValue: (row) => row.created_at, hideBelow: "sm" },
    { id: "expires", header: "Expires", numeric: true, cell: (row) => (row.expires_at ? formatTimestamp(row.expires_at) : "Never"), sortValue: (row) => row.expires_at ?? Infinity, hideBelow: "sm" },
    {
      id: "actions",
      header: "",
      cell: (row) => (
        <Button size="sm" variant="ghost" onClick={() => setRevoking(row)} aria-label={`Revoke token ${row.comment || row.id}`}>
          Revoke
        </Button>
      ),
    },
  ];

  return (
    <div className="flex flex-col gap-3">
      <Card
        title={admin ? "Tokens" : "Your tokens"}
        description={admin ? "Every personal access token in this workspace. Values are never shown after creation." : "Values are never shown after creation."}
        actions={
          <Button size="sm" variant="primary" icon={Plus} onClick={() => setCreating(true)}>
            Generate token
          </Button>
        }
        flush
      >
        <DataTable
          aria-label="Personal access tokens"
          urlPrefix="tk_"
          columns={columns}
          rows={tokens.data}
          rowKey={(row) => row.id}
          error={tokens.error}
          onRetry={() => void tokens.refetch()}
          defaultSort={{ id: "created", desc: true }}
          empty={<EmptyState kind="no-data" compact title="No tokens" description="Generate a token for scripts and tools that call the API as you." />}
        />
      </Card>
      {admin ? (
        <Card title="Who may use tokens" description="CAN_USE lets a principal create and use its own tokens; CAN_MANAGE (admins) sees and revokes everyone's.">
          <ObjectPermissionsPanel objectType="tokens" objectId={workspaceId} objectLabel={`tokens in ${workspaceName}`} />
        </Card>
      ) : null}
      <CreateTokenDialog workspaceId={workspaceId} open={creating} onOpenChange={setCreating} />
      <ConfirmDialog
        open={revoking !== null}
        onOpenChange={(open) => {
          if (!open) {
            setRevoking(null);
            revoke.reset();
          }
        }}
        title="Revoke token"
        description={
          <>
            Calls with this token are refused at once{revoking?.owner && revoking.owner !== me ? <> (it belongs to {revoking.owner})</> : null}.
          </>
        }
        confirmLabel="Revoke"
        pending={revoke.isPending}
        error={revoke.error}
        onConfirm={() =>
          revoking &&
          revoke.mutate(revoking.id, {
            onSuccess: () => {
              toast({ title: "Token revoked." });
              setRevoking(null);
            },
          })
        }
      />
    </div>
  );
}
