"use client";

import { useState } from "react";
import { Button, Card, ConfirmDialog, StatusPill, useToast } from "@/components/kit";
import type { MetastoreInfo } from "@/lib/api/types";
import { useUpdateMetastore } from "../queries";

/**
 * Whether external engines may get storage credentials at all
 * (updateMetastore external_access_enabled). Either way the change is
 * confirmed first; EXTERNAL USE SCHEMA still applies per schema.
 */
export function ExternalAccessCard({ metastore }: { metastore: MetastoreInfo }) {
  const [open, setOpen] = useState(false);
  const update = useUpdateMetastore(metastore.metastore_id);
  const { toast } = useToast();
  const enabled = metastore.external_access_enabled;

  const close = (next: boolean) => {
    if (!next) update.reset();
    setOpen(next);
  };

  return (
    <Card
      title="External data access"
      actions={
        <Button size="sm" variant={enabled ? "secondary" : "primary"} onClick={() => setOpen(true)}>
          {enabled ? "Turn off" : "Turn on"}
        </Button>
      }
    >
      <div className="flex flex-col gap-2 text-xs text-foreground">
        <StatusPill status={enabled ? "active" : "stopped"} label={enabled ? "On" : "Off"} />
        <p className="text-muted">
          {enabled
            ? "External engines such as DuckDB, Spark or PyIceberg may receive storage credentials, but only for schemas where they hold EXTERNAL USE SCHEMA."
            : "No external engine receives storage credentials from this metastore, whatever its grants. Platform jobs are not affected."}
        </p>
      </div>
      <ConfirmDialog
        open={open}
        onOpenChange={close}
        title={enabled ? "Turn off external data access" : "Turn on external data access"}
        confirmLabel={enabled ? "Turn off" : "Turn on"}
        tone={enabled ? "destructive" : "default"}
        pending={update.isPending}
        error={update.error}
        onConfirm={() =>
          update.mutate(
            { external_access_enabled: !enabled },
            {
              onSuccess: () => {
                toast({ title: enabled ? "External data access turned off." : "External data access turned on." });
                close(false);
              },
            },
          )
        }
        description={
          enabled ? (
            "External engines stop receiving storage credentials from this metastore, even where they hold EXTERNAL USE SCHEMA. They can still browse the catalog."
          ) : (
            <>
              External engines may then ask for storage credentials. Nothing is opened by this alone: EXTERNAL USE SCHEMA still has to be granted on
              each schema, on top of the data privileges.
            </>
          )
        }
      />
    </Card>
  );
}
