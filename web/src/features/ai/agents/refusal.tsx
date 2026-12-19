import { ErrorBanner } from "@/components/kit";
import { LockedState } from "@/components/patterns";
import { isApiError } from "@/lib/api/errors";

type Props = {
  error: unknown;
  /** The privilege the refused call needs. */
  privilege: string;
  /** What it is on. */
  securable: string;
  /** Who to ask, and what else the call needs. */
  ask: string;
  onRetry?: () => void;
};

/**
 * A failed call of the phase-17 areas: PERMISSION_DENIED as the access cue
 * naming the privilege and the securable (never the raw server text,
 * architecture.yaml web_app.access_cues), anything else as an error banner.
 */
export function Refusal({ error, privilege, securable, ask, onRetry }: Props) {
  if (isApiError(error) && error.code === "PERMISSION_DENIED") return <LockedState compact privilege={privilege} securable={securable} ask={ask} />;
  return <ErrorBanner error={error} onRetry={onRetry} />;
}

export function isRefusal(error: unknown, code: string): boolean {
  return isApiError(error) && error.code === code;
}
