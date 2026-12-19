"use client";

import { useMutation } from "@tanstack/react-query";
import { GitBranch, Send } from "lucide-react";
import { useState } from "react";
import { Button, Card, Chip, EmptyState, ErrorBanner, Field, Select, Textarea } from "@/components/kit";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import type { ModelTask, ServingEndpoint } from "@/lib/api/endpoints/ai";
import { useAiGatewayUrl } from "../queries";
import { invokeEndpoint, type Invocation } from "./gateway-client";
import { endpointTasks, TASK_LABEL } from "./model";

type Mode = ModelTask | "json";

/** The request body for a test input of each kind (OpenAI-style). */
export function testBody(mode: Mode, input: string): Record<string, unknown> {
  switch (mode) {
    case "chat":
      return { messages: [{ role: "user", content: input }] };
    case "completions":
      return { prompt: input };
    case "embeddings":
      return { input };
    case "json":
      return JSON.parse(input) as Record<string, unknown>;
  }
}

/** The answer's text, when it is an OpenAI-style chat or completion. */
function answerText(answer: Record<string, unknown>): string | null {
  const choice = (answer.choices as { message?: { content?: string }; text?: string }[] | undefined)?.[0];
  return choice?.message?.content ?? choice?.text ?? null;
}

/** Which served entity answered, after which fallbacks, and the trace id - from the gateway's response headers. */
function Routing({ invocation, onOpenTrace }: { invocation: Invocation; onOpenTrace?: (traceId: string) => void }) {
  const { servedEntity, fallbackFrom, traceId } = invocation;
  if (!servedEntity && fallbackFrom.length === 0 && !traceId) return null;
  return (
    <div aria-label="Routing" className="mb-3 flex flex-wrap items-center gap-1.5 text-xs text-muted">
      {servedEntity ? (
        <span>
          Answered by <Chip size="sm">{servedEntity}</Chip>
        </span>
      ) : null}
      {fallbackFrom.length > 0 ? <span>after fallback from {fallbackFrom.join(", ")}</span> : null}
      {traceId && onOpenTrace ? (
        <Button size="xs" variant="ghost" icon={GitBranch} onClick={() => onOpenTrace(traceId)}>
          Open trace
        </Button>
      ) : null}
    </div>
  );
}

/**
 * A test box for one endpoint (queryServingEndpoint, CAN_QUERY). The call
 * goes from this browser to the AI gateway in the data plane with a data
 * token; the answer is shown here and kept nowhere. When the gateway
 * exposes its routing headers, the answer names the served entity that
 * answered and any fallback.
 */
export function QueryTab({ endpoint, canQuery, onOpenTrace }: { endpoint: ServingEndpoint; canQuery: boolean; onOpenTrace?: (traceId: string) => void }) {
  const { workspace } = useWorkspaceRoute();
  const gatewayUrl = useAiGatewayUrl();
  const tasks = endpointTasks(endpoint);
  const [mode, setMode] = useState<Mode>(tasks[0] ?? "chat");
  const [input, setInput] = useState("");
  const [parseError, setParseError] = useState<string | null>(null);
  const run = useMutation({ mutationFn: (body: Record<string, unknown>) => invokeEndpoint(workspace.name, endpoint.name, body) });

  if (!canQuery) {
    return <EmptyState kind="no-permission" compact description="Calling this endpoint needs CAN_QUERY on it. Ask someone with CAN_MANAGE to grant it." />;
  }

  const submit = () => {
    setParseError(null);
    let body: Record<string, unknown>;
    try {
      body = testBody(mode, input);
    } catch {
      setParseError("The body is not valid JSON.");
      return;
    }
    run.mutate(body);
  };
  const text = run.data ? answerText(run.data.body) : null;

  return (
    <div className="flex flex-col gap-4">
      <Card title="Test request" description={`Sent to ${gatewayUrl} as you; rate limits and guardrails apply.`}>
        <form
          className="flex flex-col gap-3"
          onSubmit={(event) => {
            event.preventDefault();
            submit();
          }}
        >
          <Field id="query-mode" label="Request">
            <Select
              id="query-mode"
              aria-label="Request kind"
              className="sm:w-56"
              value={mode}
              onValueChange={(value) => setMode(value as Mode)}
              options={[...tasks.map((t) => ({ value: t, label: `${TASK_LABEL[t]} input` })), { value: "json", label: "Raw JSON body" }]}
            />
          </Field>
          <Field id="query-input" label={mode === "json" ? "Body" : "Input"} error={parseError}>
            <Textarea
              id="query-input"
              rows={mode === "json" ? 8 : 4}
              mono={mode === "json"}
              value={input}
              placeholder={mode === "json" ? '{"messages": [{"role": "user", "content": "Hello"}]}' : "Ask something"}
              onChange={(e) => setInput(e.target.value)}
            />
          </Field>
          <div className="flex justify-end">
            <Button type="submit" variant="primary" icon={Send} loading={run.isPending} disabled={input.trim() === ""}>
              Send
            </Button>
          </div>
        </form>
      </Card>
      {run.error ? <ErrorBanner error={run.error} /> : null}
      {run.data ? (
        <Card title="Answer">
          <Routing invocation={run.data} onOpenTrace={endpoint.config.inference_table?.enabled ? onOpenTrace : undefined} />
          {text !== null ? <p className="mb-3 text-[13px] whitespace-pre-wrap text-foreground">{text}</p> : null}
          <pre aria-label="Response body" className="max-h-80 overflow-auto rounded-md bg-subtle p-3 font-mono text-xs text-foreground">
            {JSON.stringify(run.data.body, null, 2)}
          </pre>
        </Card>
      ) : null}
    </div>
  );
}
