"use client";

import { Lock, RotateCcw, Save, SquareFunction } from "lucide-react";
import { useState } from "react";
import { Button, Card, Chip, DataTable, EmptyState, ErrorBanner, Field, Select, SkeletonText, useToast, type Column } from "@/components/kit";
import { GatedButton, RelativeTime } from "@/components/patterns";
import { useServingEndpoints } from "@/features/ai/queries";
import { aiFunction } from "@/features/sql/editor/ai-functions";
import { isApiError } from "@/lib/api/errors";
import { bodyOf, draftOf, effectiveEndpoint, endpointOptions, NONE, sameDraft, TASK_FUNCTIONS, type Draft, type FunctionKind } from "./model";
import { useAiFunctionSettings, useUpdateAiFunctionSettings } from "./queries";

type Props = { workspaceId: string; workspaceName: string; admin: boolean };

/** Why the form is read-only for members (access cue). */
export const ADMIN_REASON = "Needs WORKSPACE_ADMIN in this workspace.";

type Row = { name: string; kind: FunctionKind };

/**
 * Settings > AI functions: the serving endpoints the SQL task functions call
 * in this workspace (a chat default, an embeddings default for
 * ai_similarity, and per-function overrides). Every member sees them;
 * workspace admins change them. A default grants nothing - each caller still
 * needs CAN_QUERY on the endpoint a function calls.
 */
export function AiFunctionsPanel({ workspaceId, workspaceName, admin }: Props) {
  const settings = useAiFunctionSettings(workspaceId);
  const update = useUpdateAiFunctionSettings(workspaceId);
  const endpoints = useServingEndpoints();
  const { toast } = useToast();
  const saved = draftOf(settings.data);
  const savedKey = JSON.stringify(bodyOf(saved));
  const [draft, setDraft] = useState<Draft>(saved);
  const [base, setBase] = useState(savedKey);
  // A fresh answer from the server (load, save) replaces the form.
  if (base !== savedKey) {
    setBase(savedKey);
    setDraft(saved);
  }

  if (settings.isPending) return <SkeletonText lines={4} />;
  if (settings.error) {
    if (isApiError(settings.error) && settings.error.code === "PERMISSION_DENIED") {
      return <EmptyState kind="no-permission" compact description="AI function defaults are shown to members of this workspace." />;
    }
    return <ErrorBanner error={settings.error} onRetry={() => void settings.refetch()} />;
  }

  const list = endpoints.data ?? [];
  const dirty = !sameDraft(draft, saved);
  const denied = isApiError(update.error) && update.error.code === "PERMISSION_DENIED";
  const setOverride = (name: string, value: string) => setDraft((d) => ({ ...d, overrides: { ...d.overrides, [name]: value === NONE ? "" : value } }));
  const save = () =>
    update.mutate(bodyOf(draft), {
      onSuccess: () => toast({ title: "AI function defaults saved." }),
    });

  const columns: Column<Row>[] = [
    {
      id: "function",
      header: "Function",
      flex: true,
      cell: (row) => (
        <span className="flex flex-col">
          <span className="font-mono text-ink">{row.name}</span>
          <span className="text-xs text-muted">{aiFunction(row.name)?.description}</span>
        </span>
      ),
    },
    {
      id: "endpoint",
      header: "Override",
      width: "15rem",
      cell: (row) => (
        <Select
          size="sm"
          aria-label={`Endpoint for ${row.name}`}
          value={draft.overrides[row.name] || NONE}
          onValueChange={(value) => setOverride(row.name, value)}
          options={endpointOptions(list, row.kind, draft.overrides[row.name] ?? "", "Workspace default")}
          disabled={!admin}
        />
      ),
    },
    {
      id: "calls",
      header: "Calls",
      hideBelow: "md",
      headerHint: "The endpoint the function calls with these settings.",
      cell: (row) => {
        const effective = effectiveEndpoint(row.name, draft);
        if (!effective) return <Chip tone="neutral">No endpoint - calls fail</Chip>;
        return (
          <span className="flex flex-col">
            <span className="font-mono break-all text-ink">{effective.endpoint}</span>
            <span className="text-2xs text-muted">{effective.source === "override" ? "override" : row.kind === "embeddings" ? "embeddings default" : "chat default"}</span>
          </span>
        );
      },
    },
  ];

  return (
    <div className="flex flex-col gap-3">
      <Card
        title="AI functions in SQL"
        icon={SquareFunction}
        description={`Serving endpoints that ai_gen, ai_classify and the other task functions call in ${workspaceName}. ai_query names its endpoint in the call.`}
        actions={
          <span className="flex items-center gap-2">
            {admin && dirty ? (
              <Button size="sm" variant="ghost" icon={RotateCcw} onClick={() => setDraft(saved)}>
                Discard
              </Button>
            ) : null}
            <GatedButton size="sm" variant="primary" icon={Save} allowed={admin} reason={ADMIN_REASON} disabled={!dirty} loading={update.isPending} onClick={save}>
              Save
            </GatedButton>
          </span>
        }
      >
        <div className="flex flex-col gap-4">
          {!admin || denied ? (
            <p className="flex items-center gap-1.5 text-xs text-muted" data-access-cue>
              <Lock aria-hidden className="size-3.5 shrink-0" />
              <span>Read only: you can see these defaults; changing them {ADMIN_REASON.replace(/^Needs/, "needs")}</span>
            </p>
          ) : null}
          <div className="grid gap-4 sm:grid-cols-2">
            <Field id="ai-chat-endpoint" label="Chat endpoint" hint="Text task functions call it unless a function has an override.">
              <Select
                id="ai-chat-endpoint"
                value={draft.chat || NONE}
                onValueChange={(value) => setDraft((d) => ({ ...d, chat: value === NONE ? "" : value }))}
                options={endpointOptions(list, "chat", draft.chat, "No default")}
                disabled={!admin}
              />
            </Field>
            <Field id="ai-embedding-endpoint" label="Embedding endpoint" hint="ai_similarity calls it unless it has an override.">
              <Select
                id="ai-embedding-endpoint"
                value={draft.embedding || NONE}
                onValueChange={(value) => setDraft((d) => ({ ...d, embedding: value === NONE ? "" : value }))}
                options={endpointOptions(list, "embeddings", draft.embedding, "No default")}
                disabled={!admin}
              />
            </Field>
          </div>
          <p className="text-xs text-muted">
            A default grants nothing: whoever calls a function needs CAN_QUERY on its endpoint. A function without an endpoint fails with
            FAILED_PRECONDITION.
            {settings.data?.updated_by ? (
              <>
                {" "}
                Last changed by {settings.data.updated_by}
                {settings.data.updated_at ? (
                  <>
                    {" "}
                    <RelativeTime ms={settings.data.updated_at} />
                  </>
                ) : null}
                .
              </>
            ) : null}
          </p>
          {endpoints.error ? <p className="text-xs text-muted">Serving endpoints could not be listed; the pickers show the current values only.</p> : null}
          {update.error && !denied ? <ErrorBanner error={update.error} onDismiss={() => update.reset()} /> : null}
        </div>
      </Card>
      <Card title="Per-function endpoints" description="An override replaces the default for one function." flush>
        <DataTable aria-label="AI task functions" columns={columns} rows={TASK_FUNCTIONS} rowKey={(row) => row.name} paged={false} empty={null} />
      </Card>
    </div>
  );
}
