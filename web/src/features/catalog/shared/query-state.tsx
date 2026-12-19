import { EmptyState, ErrorBanner } from "@/components/kit";
import { LockedState } from "@/components/patterns";
import { askLine } from "@/features/permissions/access";
import { isApiError } from "@/lib/api/errors";
import type { SecurableType } from "@/lib/api/types";

type Props = {
  error: unknown;
  onRetry?: () => void;
  what: string;
  /** The privilege the refused call needs, named in the locked state. */
  privilege?: string;
  /** Full name of the securable the privilege is on (else "this <what>"). */
  securable?: string;
  /** Securable type, for who to ask (a metastore admin for catalogs). */
  type?: SecurableType;
  /** Its owner, when known from the object, named as the one to ask. */
  owner?: string;
  /** What the caller can still do, e.g. "You can still see its metadata." */
  note?: string;
};

/**
 * Turns a failed securable load into the right state: PERMISSION_DENIED as
 * a locked state naming the privilege, the securable and who to ask (never
 * the raw server text, architecture.yaml#web_app.access_cues); NOT_FOUND as
 * "no such object"; anything else as an error banner with Retry.
 */
export function QueryFailure({ error, onRetry, what, privilege, securable, type, owner, note }: Props) {
  if (isApiError(error) && error.code === "PERMISSION_DENIED") {
    return <LockedState privilege={privilege ?? "access"} securable={securable ?? `this ${what}`} ask={askLine(owner, type)} note={note} />;
  }
  if (isApiError(error) && error.code === "NOT_FOUND") {
    return <EmptyState kind="no-data" title={`No such ${what}`} description={`It does not exist, or you may not browse it.`} />;
  }
  return <ErrorBanner error={error} onRetry={onRetry} />;
}
