import { EmptyState, ErrorBanner } from "@/components/kit";
import { isApiError } from "@/lib/api/errors";

type Props = { error: unknown; onRetry?: () => void; what: string; privilege?: string };

/** Turns a failed securable load into the right empty state (403 / 404) or an error banner. */
export function QueryFailure({ error, onRetry, what, privilege }: Props) {
  if (isApiError(error) && error.code === "PERMISSION_DENIED") {
    return (
      <EmptyState
        kind="no-permission"
        description={privilege ? `Reading this ${what} needs ${privilege}. ${error.detail}` : error.detail}
      />
    );
  }
  if (isApiError(error) && error.code === "NOT_FOUND") {
    return <EmptyState kind="no-data" title={`No such ${what}`} description={`It does not exist, or you may not browse it.`} />;
  }
  return <ErrorBanner error={error} onRetry={onRetry} />;
}
