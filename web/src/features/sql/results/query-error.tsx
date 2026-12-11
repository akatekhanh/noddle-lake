import { ErrorBanner } from "@/components/kit";
import { ApiError, isApiError, message } from "@/lib/api/errors";

/**
 * A gateway error in business-spec words: PERMISSION_DENIED reads as the
 * spec's "you do not have SELECT on this table"; other codes keep the
 * gateway's detail (e.g. "only SELECT queries are served").
 */
export function QueryError({ error }: { error: unknown }) {
  if (isApiError(error) && error.code === "PERMISSION_DENIED") {
    return <ErrorBanner error={new ApiError(403, { error_code: "PERMISSION_DENIED", message: message("permission_denied_select") })} />;
  }
  return <ErrorBanner error={error} />;
}
