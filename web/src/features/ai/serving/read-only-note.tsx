import { Lock } from "lucide-react";
import { MANAGE_REASON } from "./model";

/** Access cue above a settings form the caller can only read (below CAN_MANAGE). */
export function ReadOnlyNote({ what = "these settings" }: { what?: string }) {
  return (
    <p className="flex items-center gap-1.5 text-xs text-muted" data-access-cue>
      <Lock aria-hidden className="size-3.5 shrink-0" />
      <span>
        Read only: you can see {what}; changing them {MANAGE_REASON.replace(/^Needs/, "needs")}
      </span>
    </p>
  );
}
