"use client";

import { Copy, Sparkles } from "lucide-react";
import { Button, ErrorBanner, useToast } from "@/components/kit";
import { ApiError, describeError, isApiError, message } from "@/lib/api/errors";
import { describeEngineMessage } from "./engine-message";

/** The error a failed statement shows: business-spec words for refusals, a cleaned engine sentence otherwise. */
export function statementErrorView(error: unknown): { title: string; detail: string } {
  if (isApiError(error) && error.code === "PERMISSION_DENIED") {
    return describeError(new ApiError(403, { error_code: "PERMISSION_DENIED", message: message("permission_denied_select") }));
  }
  const base = describeError(error);
  if (!isApiError(error) || error.code === "INTERNAL_ERROR" || !base.detail) return base;
  const engine = describeEngineMessage(base.detail);
  return { title: engine.title ?? (error.code === "INVALID_PARAMETER_VALUE" ? "The statement could not run" : base.title), detail: engine.detail };
}

/**
 * A failed statement, inline (business-spec fe_behaviour: inline): a short
 * title, the one sentence that says what is wrong, Copy error and, with
 * the SQL assistant, Fix with assistant.
 */
export function QueryError({ error, onFix }: { error: unknown; onFix?: (error: string) => void }) {
  const { toast } = useToast();
  const view = statementErrorView(error);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(`${view.title}: ${view.detail}`);
      toast({ title: "Error copied." });
    } catch {
      toast({ title: "Could not copy", description: "The browser refused clipboard access.", tone: "error" });
    }
  };
  // ErrorBanner reads title and detail from an Error carrying its own title.
  const shown = Object.assign(new Error(view.detail), { title: view.title });
  return (
    <div className="flex flex-col items-start gap-1">
      <div className="w-full">
        <ErrorBanner error={shown} />
      </div>
      <div className="flex flex-wrap gap-1">
        <Button size="sm" variant="ghost" icon={Copy} onClick={() => void copy()}>
          Copy error
        </Button>
        {onFix ? (
          <Button size="sm" variant="ghost" icon={Sparkles} onClick={() => onFix(`${view.title}: ${view.detail}`)}>
            Fix with assistant
          </Button>
        ) : null}
      </div>
    </div>
  );
}
