"use client";

import { AlertTriangle } from "lucide-react";
import { Button, Dialog, ErrorBanner } from "@/components/kit";
import type { Compute } from "@/lib/api/endpoints/compute";
import { useRotateSecret } from "../queries";
import { CopyValue } from "./copy-block";

type Props = { compute: Compute; open: boolean; onOpenChange: (open: boolean) => void };

/**
 * IS_OWNER: issues a new secret for the compute principal. Confirm first
 * (the old secret stops working at once), then show the new one once; the
 * console keeps no copy, and closing the dialog discards it.
 */
export function RotateSecretDialog({ compute, open, onOpenChange }: Props) {
  const rotate = useRotateSecret(compute.id);
  const issued = rotate.data;
  const close = (next: boolean) => {
    if (!next) rotate.reset();
    onOpenChange(next);
  };
  return (
    <Dialog
      open={open}
      onOpenChange={close}
      title={issued ? "New secret" : "Rotate secret"}
      dismissible={!rotate.isPending && !issued}
      footer={
        issued ? (
          <Button variant="primary" onClick={() => close(false)}>
            Done
          </Button>
        ) : (
          <>
            <Button onClick={() => close(false)} disabled={rotate.isPending}>
              Cancel
            </Button>
            <Button variant="destructive" loading={rotate.isPending} onClick={() => rotate.mutate()}>
              Rotate secret
            </Button>
          </>
        )
      }
    >
      {issued ? (
        <div className="flex flex-col gap-3 text-[13px]">
          <div role="note" className="flex items-start gap-2 rounded-md border border-ink px-3 py-2 text-xs text-foreground">
            <AlertTriangle aria-hidden className="mt-0.5 size-4 shrink-0 text-ink" />
            <p>
              <span className="font-semibold text-ink">Shown once.</span> Copy the secret into your cluster&apos;s secret store now; it cannot be
              shown again. Put it where the connection settings hold the placeholder.
            </p>
          </div>
          <dl className="grid grid-cols-[max-content_1fr] items-center gap-x-4 gap-y-1.5">
            <CopyValue label="Client id" value={issued.client_id} />
            <CopyValue label="Client secret" value={issued.client_secret} />
          </dl>
        </div>
      ) : (
        <div className="flex flex-col gap-3 text-[13px] text-foreground">
          <p>
            Issues a new secret for the principal of <span className="font-medium text-ink">{compute.name}</span>. The current secret stops
            working immediately, so the cluster loses catalog access until you update it.
          </p>
          {rotate.error ? <ErrorBanner error={rotate.error} /> : null}
        </div>
      )}
    </Dialog>
  );
}
