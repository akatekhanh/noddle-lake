"use client";

import { RefreshCw, Trash2, UploadCloud } from "lucide-react";
import { useState } from "react";
import { Button, Chip, ConfirmDialog, MenuButton, StatusPill, useToast } from "@/components/kit";
import { RelativeTime } from "@/components/patterns";
import type { OnlineState, OnlineTable } from "./api";
import { useRefreshOnlineTable, useUnpublishOnlineTable } from "./queries";

const STATE: Record<OnlineState, { status: string; label: string }> = {
  PROVISIONING: { status: "provisioning", label: "Copying" },
  SYNCING: { status: "running", label: "Syncing" },
  ONLINE: { status: "ready", label: "Online" },
};

type Props = {
  online: OnlineTable | undefined;
  /** Opens the publish panel (no online table yet). */
  onPublish: () => void;
};

/** A feature table's online status: state, freshness and its actions, or Publish online. */
export function OnlineCell({ online, onPublish }: Props) {
  if (!online) {
    return (
      <Button size="sm" icon={UploadCloud} onClick={onPublish}>
        Publish online
      </Button>
    );
  }
  const state = STATE[online.state];
  const synced = online.synced_table;
  return (
    <div className="flex flex-col gap-1">
      <div className="flex flex-wrap items-center gap-1.5">
        <StatusPill status={state.status} label={state.label} title={`${online.database_instance}: ${synced.target_table}`} />
        {online.behind_source && online.state === "ONLINE" ? <Chip tone="outline">behind source</Chip> : null}
        <OnlineActions online={online} />
      </div>
      <span className="text-xs text-muted">
        <span className="font-mono">
          {online.database_instance}/{synced.target_table}
        </span>
        {" - synced "}
        <RelativeTime ms={synced.synced_at ?? null} fallback="not yet" />
      </span>
    </div>
  );
}

function OnlineActions({ online }: { online: OnlineTable }) {
  const refresh = useRefreshOnlineTable();
  const unpublish = useUnpublishOnlineTable();
  const { toast } = useToast();
  const [confirming, setConfirming] = useState(false);
  const synced = online.synced_table;
  const triggered = synced.mode === "TRIGGERED";
  const fail = () => toast({ title: `Could not refresh ${online.feature_table}. You need CAN_MANAGE on ${online.database_instance}.` });
  return (
    <>
    <MenuButton
      label={`Online table actions for ${online.feature_table}`}
      iconOnly
      size="sm"
      variant="ghost"
      items={[
        {
          label: triggered ? "Refresh now" : "Refresh (snapshot tables stay pinned)",
          icon: RefreshCw,
          disabled: !triggered || refresh.isPending,
          onSelect: () => refresh.mutate(synced.id, { onSuccess: () => toast({ title: `A new copy of ${online.feature_table} is queued.` }), onError: fail }),
        },
        {
          label: "Unpublish",
          icon: Trash2,
          tone: "destructive",
          separatorBefore: true,
          disabled: unpublish.isPending,
          onSelect: () => setConfirming(true),
        },
      ]}
    />
    <ConfirmDialog
      open={confirming}
      onOpenChange={setConfirming}
      title="Unpublish online table"
      description={`Drops ${synced.target_table} from ${online.database_instance}. Feature serving endpoints that look up ${online.feature_table} fail until it is published again. The feature table is not changed.`}
      confirmLabel="Unpublish"
      pending={unpublish.isPending}
      error={unpublish.error}
      onConfirm={() =>
        unpublish.mutate(synced.id, {
          onSuccess: () => {
            setConfirming(false);
            toast({ title: `${online.feature_table} is no longer online.` });
          },
        })
      }
    />
    </>
  );
}
