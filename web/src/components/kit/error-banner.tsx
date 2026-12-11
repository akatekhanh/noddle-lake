import { AlertTriangle, RotateCw } from "lucide-react";
import { describeError } from "@/lib/api/errors";
import { Button } from "./button";

type Props = { error: unknown; onRetry?: () => void };

/** Inline error (business-spec fe_behaviour: inline) with an optional retry. */
export function ErrorBanner({ error, onRetry }: Props) {
  const { title, detail } = describeError(error);
  return (
    <div role="alert" className="flex items-start gap-2 rounded-md border border-destructive/40 bg-destructive/5 px-3 py-2">
      <AlertTriangle aria-hidden className="mt-0.5 size-4 shrink-0 text-destructive" />
      <div className="min-w-0 flex-1 text-xs">
        <p className="font-semibold text-ink">{title}</p>
        {detail ? <p className="break-words text-foreground">{detail}</p> : null}
      </div>
      {onRetry ? (
        <Button size="sm" variant="ghost" icon={RotateCw} onClick={onRetry}>
          Retry
        </Button>
      ) : null}
    </div>
  );
}
