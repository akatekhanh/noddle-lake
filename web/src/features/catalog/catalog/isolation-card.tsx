"use client";

import { useState } from "react";
import { Button, Card, Chip, ConfirmDialog, useToast } from "@/components/kit";
import type { CatalogInfo } from "@/lib/api/types";
import { useUpdateCatalog } from "../queries";

type Props = { catalog: CatalogInfo; canManage: boolean };

export function IsolationCard({ catalog, canManage }: Props) {
  const isolated = catalog.isolation_mode === "ISOLATED";
  const [confirming, setConfirming] = useState(false);
  const update = useUpdateCatalog(catalog.name);
  const { toast } = useToast();
  const target = isolated ? "OPEN" : "ISOLATED";

  return (
    <Card
      title="Isolation mode"
      actions={
        canManage ? (
          <Button size="sm" onClick={() => setConfirming(true)}>
            {isolated ? "Open to all workspaces" : "Isolate"}
          </Button>
        ) : null
      }
    >
      <div className="flex flex-col gap-2 text-[13px]">
        <div>
          <Chip tone={isolated ? "accent" : "neutral"}>{isolated ? "Isolated" : "Open"}</Chip>
        </div>
        <p className="text-foreground">
          {isolated
            ? "Reachable only from the workspaces bound below, even for principals with explicit grants. A read-only binding blocks every write from that workspace."
            : "Reachable from every workspace attached to the metastore. Bindings take effect only once the catalog is isolated."}
        </p>
      </div>
      <ConfirmDialog
        open={confirming}
        onOpenChange={(open) => {
          setConfirming(open);
          if (!open) update.reset();
        }}
        tone={isolated ? "default" : "destructive"}
        title={isolated ? "Open the catalog" : "Isolate the catalog"}
        description={
          isolated
            ? "Every workspace attached to the metastore can reach this catalog again; grants still apply."
            : "Calls from unbound workspaces are denied right away. With no bindings yet, your current workspace is bound read-write first so you keep access."
        }
        confirmLabel={isolated ? "Open" : "Isolate"}
        pending={update.isPending}
        error={update.error}
        onConfirm={() =>
          update.mutate(
            { isolation_mode: target },
            {
              onSuccess: () => {
                toast({ title: target === "ISOLATED" ? "Catalog isolated." : "Catalog opened to all workspaces." });
                setConfirming(false);
              },
            },
          )
        }
      />
    </Card>
  );
}
