import { AlertTriangle, RotateCw, X } from "lucide-react";
import { describeError } from "@/lib/api/errors";
import { Button } from "./button";

type Props = {
  error: unknown;
  onRetry?: () => void;
  /** Shows a dismiss button (for errors of an action that is over). */
  onDismiss?: () => void;
};

/** Inline error (business-spec fe_behaviour: inline) with an optional retry. */
export function ErrorBanner({ error, onRetry, onDismiss }: Props) {
  const { title, detail } = describeError(error);
  return (
    <div role="alert" className="flex items-start gap-2 rounded-md border border-destructive/40 bg-destructive/5 px-3 py-2">
      <AlertTriangle aria-hidden className="mt-0.5 size-3.5 shrink-0 text-destructive" />
      <div className="min-w-0 flex-1 text-xs leading-5">
        <p className="font-semibold text-ink">{title}</p>
        {detail ? <p className="break-words text-foreground">{detail}</p> : null}
      </div>
      {onRetry ? (
        <Button size="xs" variant="ghost" icon={RotateCw} onClick={onRetry}>
          Retry
        </Button>
      ) : null}
      {onDismiss ? <Button size="xs" variant="ghost" iconOnly icon={X} aria-label="Dismiss" tooltip={false} onClick={onDismiss} /> : null}
    </div>
  );
}
