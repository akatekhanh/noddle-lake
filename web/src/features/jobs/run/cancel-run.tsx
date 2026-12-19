"use client";

import { Ban } from "lucide-react";
import { useState } from "react";
import { Button, ConfirmDialog, useToast } from "@/components/kit";
import type { Job } from "@/lib/api/types";
import { kindLabel, shortId } from "../job-format";
import { useCancelJob } from "../queries";

/** Cancel action with a confirmation; pending or running -> cancelled. */
export function CancelRun({ job, compact = false }: { job: Job; compact?: boolean }) {
  const [confirming, setConfirming] = useState(false);
  const cancel = useCancelJob(job.id);
  const { toast } = useToast();
  return (
    <>
      {compact ? (
        <Button size="sm" variant="ghost" iconOnly icon={Ban} aria-label={`Cancel run ${shortId(job.id)}`} onClick={() => setConfirming(true)} />
      ) : (
        <Button size="sm" variant="destructive" icon={Ban} onClick={() => setConfirming(true)}>
          Cancel run
        </Button>
      )}
      <ConfirmDialog
        open={confirming}
        onOpenChange={(open) => {
          if (!open) cancel.reset();
          setConfirming(open);
        }}
        title="Cancel this run?"
        description={
          <>
            The {kindLabel(job.kind)} run <span className="font-mono text-xs">{shortId(job.id)}</span> stops and becomes cancelled. It is not
            retried. Work an agent already committed stays committed.
          </>
        }
        confirmLabel="Cancel run"
        pending={cancel.isPending}
        error={cancel.error}
        onConfirm={() =>
          cancel.mutate(undefined, {
            onSuccess: () => {
              toast({ title: "Run cancelled." });
              setConfirming(false);
            },
          })
        }
      />
    </>
  );
}
