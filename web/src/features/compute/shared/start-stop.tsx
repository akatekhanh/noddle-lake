"use client";

import { Play, Square } from "lucide-react";
import { Button, useToast } from "@/components/kit";
import { describeError } from "@/lib/api/errors";
import type { Compute } from "@/lib/api/endpoints/compute";
import { canStart, canStop } from "../model";
import { useStartCompute, useStopCompute } from "../queries";

type Props = { compute: Compute; size?: "sm" | "md"; variant?: "secondary" | "ghost" };

/**
 * Start or stop a managed compute (CAN_MANAGE; the server checks). Attached
 * computes have neither: their state follows their heartbeats.
 */
export function StartStopButton({ compute, size = "sm", variant = "secondary" }: Props) {
  const start = useStartCompute();
  const stop = useStopCompute();
  const { toast } = useToast();
  const onError = (error: unknown) => {
    const { title, detail } = describeError(error);
    toast({ title, description: detail, tone: "error" });
  };
  if (canStart(compute)) {
    return (
      <Button
        size={size}
        variant={variant}
        icon={Play}
        loading={start.isPending}
        aria-label={`Start ${compute.name}`}
        onClick={() => start.mutate(compute.id, { onSuccess: (next) => toast({ title: `${next.name} is starting.` }), onError })}
      >
        Start
      </Button>
    );
  }
  if (canStop(compute)) {
    return (
      <Button
        size={size}
        variant={variant}
        icon={Square}
        loading={stop.isPending}
        aria-label={`Stop ${compute.name}`}
        onClick={() =>
          stop.mutate(compute.id, { onSuccess: (next) => toast({ title: `${next.name} is stopping after its running jobs finish.` }), onError })
        }
      >
        Stop
      </Button>
    );
  }
  return null;
}
