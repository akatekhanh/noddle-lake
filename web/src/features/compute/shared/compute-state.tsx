import { StatusPill } from "@/components/kit";
import type { Compute } from "@/lib/api/endpoints/compute";
import { STATE_STYLE } from "../model";

/** The compute's state as icon + text (never colour alone). */
export function ComputeStatePill({ compute, size = "sm" }: { compute: Compute; size?: "sm" | "md" }) {
  const style = STATE_STYLE[compute.state];
  return <StatusPill status={style.status} label={style.label} size={size} />;
}
