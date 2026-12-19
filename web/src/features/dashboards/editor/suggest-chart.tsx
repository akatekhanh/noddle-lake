"use client";

import { Lightbulb } from "lucide-react";
import { useState } from "react";
import { Button } from "@/components/kit";
import { GatedButton } from "@/components/patterns";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { isApiError } from "@/lib/api/errors";
import { streamChatCompletion } from "@/lib/gateway/ai-gateway";
import { WIDGET_LABEL } from "../model";
import { useChatDefault } from "../queries";
import { parseSuggestion, suggestMessages, type ColumnInfo, type Suggestion } from "../suggest";

// "Suggest a chart" for one dataset. Only its column names and types leave
// the browser, to the workspace's default chat endpoint through the AI
// gateway as the caller; the answer is shown as a proposal the editor
// accepts or dismisses. Disabled with the reason when there is no default
// chat endpoint or the caller may not query it (CAN_QUERY).

type State =
  | { phase: "idle" }
  | { phase: "asking" }
  | { phase: "proposed"; suggestion: Suggestion }
  | { phase: "failed"; reason: string };

export function SuggestChart({ dataset, columns, onAccept }: { dataset: string; columns: ColumnInfo[]; onAccept: (s: Suggestion) => void }) {
  const { workspace } = useWorkspaceRoute();
  const chat = useChatDefault();
  const [state, setState] = useState<State>({ phase: "idle" });
  const [denied, setDenied] = useState<string | null>(null);
  const endpoint = chat.data ?? null;

  let reason: string | null = null;
  if (chat.isError) reason = "The workspace's AI defaults could not be read.";
  else if (!chat.isPending && !endpoint) reason = "No default chat endpoint is set for this workspace (Settings, AI functions).";
  else if (denied) reason = denied;
  else if (columns.length === 0) reason = "Run the dataset first: suggestions use its column names and types.";

  const ask = async () => {
    if (!endpoint) return;
    setState({ phase: "asking" });
    let text = "";
    try {
      await streamChatCompletion(workspace.name, { model: endpoint, messages: suggestMessages(dataset, columns), temperature: 0, max_tokens: 300 }, (delta) => {
        text += delta;
      });
      const suggestion = parseSuggestion(text, columns);
      setState(suggestion ? { phase: "proposed", suggestion } : { phase: "failed", reason: "The answer did not name a usable chart for these columns. Try again or build it by hand." });
    } catch (error) {
      if (isApiError(error) && error.code === "PERMISSION_DENIED") {
        setDenied(`Needs CAN_QUERY on the serving endpoint ${endpoint}.`);
        setState({ phase: "idle" });
        return;
      }
      setState({ phase: "failed", reason: isApiError(error) ? error.detail || error.title : "The AI gateway did not answer. Try again." });
    }
  };

  return (
    <div className="flex flex-col gap-2">
      <div>
        <GatedButton allowed={reason === null} reason={reason ?? ""} size="sm" icon={Lightbulb} loading={state.phase === "asking"} onClick={() => void ask()}>
          Suggest a chart
        </GatedButton>
      </div>
      {state.phase === "failed" ? <p className="text-xs text-muted">{state.reason}</p> : null}
      {state.phase === "proposed" ? (
        <div role="region" aria-label="Suggested chart" className="rounded-md border border-border bg-subtle p-2.5 text-xs">
          <p className="font-medium text-ink">
            {WIDGET_LABEL[state.suggestion.type]}
            {state.suggestion.title ? `: ${state.suggestion.title}` : ""}
          </p>
          <p className="mt-0.5 text-muted">
            {[
              state.suggestion.encodings.x ? `x ${state.suggestion.encodings.x}` : null,
              (state.suggestion.encodings.y ?? []).length ? `y ${(state.suggestion.encodings.y ?? []).join(", ")}` : null,
              state.suggestion.encodings.color ? `split by ${state.suggestion.encodings.color}` : null,
              state.suggestion.encodings.agg !== "none" ? state.suggestion.encodings.agg : null,
            ]
              .filter(Boolean)
              .join(" - ")}
          </p>
          <div className="mt-2 flex gap-2">
            <Button
              size="sm"
              variant="primary"
              onClick={() => {
                if (state.phase === "proposed") onAccept(state.suggestion);
                setState({ phase: "idle" });
              }}
            >
              Use this chart
            </Button>
            <Button size="sm" variant="ghost" onClick={() => setState({ phase: "idle" })}>
              Dismiss
            </Button>
          </div>
        </div>
      ) : null}
    </div>
  );
}
