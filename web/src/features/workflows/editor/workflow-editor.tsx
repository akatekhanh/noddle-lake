"use client";

import { Workflow as WorkflowIcon } from "lucide-react";
import Link from "next/link";
import { useRouter } from "next/navigation";
import { useState } from "react";
import { Button, Card, EmptyState, ErrorBanner, Field, Input, PageBody, PageHeader, Skeleton, Textarea, useToast } from "@/components/kit";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { QueryFailure } from "@/features/catalog/shared/query-state";
import type { Workflow, WorkflowTask } from "@/lib/api/endpoints/workflows";
import { useSession } from "@/lib/session/session-context";
import { useWorkflowAbilities } from "../access";
import { useSaveWorkflow, useWorkflow } from "../queries";
import { DEFAULT_TASK, draftFrom, emptyDraft, freshKey, hasErrors, removeTask, toSettings, upsertTask, validateDraft, type Draft } from "./draft";
import { ParametersPanel } from "./parameters-panel";
import { TaskForm } from "./task-form";
import { TasksCard } from "./tasks-card";
import { TriggerPanel } from "./trigger-panel";

type Editing = { task: WorkflowTask; originalKey: string | null } | null;

function EditorForm({ workflow, initial, canChangeRunAs }: { workflow: Workflow | null; initial: Draft; canChangeRunAs: boolean }) {
  const { root } = useWorkspaceRoute();
  const { principal } = useSession();
  const router = useRouter();
  const { toast } = useToast();
  const [draft, setDraft] = useState<Draft>(initial);
  const [editing, setEditing] = useState<Editing>(null);
  const [submitted, setSubmitted] = useState(false);
  const save = useSaveWorkflow(workflow?.id ?? null);
  const errors = validateDraft(draft);
  const shown = submitted ? errors : {};
  const set = (patch: Partial<Draft>) => setDraft((current) => ({ ...current, ...patch }));
  const back = workflow ? `${root}/workflows/${workflow.id}` : `${root}/workflows`;

  const submit = () => {
    setSubmitted(true);
    if (hasErrors(errors)) return;
    save.mutate(toSettings(draft, canChangeRunAs), {
      onSuccess: (saved) => {
        toast({ title: workflow ? `Saved ${saved.name}.` : `Created ${saved.name}.` });
        router.push(`${root}/workflows/${saved.id}`);
      },
    });
  };

  return (
    <PageBody>
      <PageHeader
        title={workflow ? `Edit ${workflow.name}` : "New workflow"}
        icon={WorkflowIcon}
        eyebrow={<Link href={`${root}/workflows`}>Workflows</Link>}
        description="Tasks form a DAG; each runs as a job on a compute, as the run-as principal. Runs already started keep their settings."
        actions={
          <>
            <Link href={back} className="inline-flex h-8 items-center rounded-md border border-border bg-surface px-3 text-[13px] font-medium text-foreground hover:bg-subtle">
              Cancel
            </Link>
            <Button variant="primary" loading={save.isPending} onClick={submit}>
              {workflow ? "Save" : "Create workflow"}
            </Button>
          </>
        }
      />
      <div className="flex flex-col gap-4">
        {submitted && hasErrors(errors) ? (
          <p role="alert" className="text-xs text-destructive">
            Fix the problems marked below to save.
          </p>
        ) : null}
        {save.error ? <ErrorBanner error={save.error} /> : null}
        <Card title="General">
          <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
            <Field id="wf-name" label="Name" error={shown.name}>
              <Input id="wf-name" autoComplete="off" value={draft.name} onChange={(event) => set({ name: event.target.value })} aria-invalid={shown.name ? true : undefined} />
            </Field>
            <Field id="wf-max-concurrent" label="Max concurrent runs" error={shown.max_concurrent_runs} hint="A trigger past it is recorded as a skipped run.">
              <Input
                id="wf-max-concurrent"
                type="number"
                min={1}
                step={1}
                value={draft.max_concurrent_runs}
                onChange={(event) => set({ max_concurrent_runs: event.target.valueAsNumber })}
              />
            </Field>
            <Field id="wf-description" label="Description">
              <Textarea id="wf-description" rows={2} value={draft.description} onChange={(event) => set({ description: event.target.value })} />
            </Field>
            <Field
              id="wf-run-as"
              label="Run as"
              hint={
                canChangeRunAs
                  ? `Every task runs as this principal; empty means ${workflow ? workflow.run_as : `you (${principal})`}. It needs CAN_USE on the tasks' computes.`
                  : "Only the owner may change the run-as principal."
              }
            >
              <Input id="wf-run-as" autoComplete="off" disabled={!canChangeRunAs} placeholder={principal} value={draft.run_as} onChange={(event) => set({ run_as: event.target.value })} />
            </Field>
          </div>
        </Card>
        <TasksCard
          tasks={draft.tasks}
          errors={shown.tasks}
          onAdd={() => setEditing({ task: { ...DEFAULT_TASK, key: freshKey(draft.tasks) }, originalKey: null })}
          onEdit={(key) => {
            const task = draft.tasks.find((t) => t.key === key);
            if (task) setEditing({ task: structuredClone(task), originalKey: key });
          }}
          onRemove={(key) => set({ tasks: removeTask(draft.tasks, key) })}
        />
        <TriggerPanel trigger={draft.trigger} onChange={(trigger) => set({ trigger })} error={shown.trigger} />
        <ParametersPanel parameters={draft.parameters} onChange={(parameters) => set({ parameters })} errors={shown.parameters} />
      </div>
      <TaskForm
        editing={editing}
        tasks={draft.tasks}
        parameters={draft.parameters}
        workflowId={workflow?.id ?? null}
        onClose={() => setEditing(null)}
        onApply={(task, originalKey) => {
          set({ tasks: upsertTask(draft.tasks, originalKey, task) });
          setEditing(null);
        }}
      />
    </PageBody>
  );
}

function EditExisting({ id }: { id: string }) {
  const workflow = useWorkflow(id);
  const can = useWorkflowAbilities(workflow.data);
  if (workflow.error) {
    return (
      <PageBody>
        <QueryFailure error={workflow.error} onRetry={() => void workflow.refetch()} what="workflow" privilege="CAN_VIEW" securable="this workflow" />
      </PageBody>
    );
  }
  if (!workflow.data) {
    return (
      <PageBody>
        <Skeleton className="mb-3 h-8 w-1/3" />
        <Skeleton className="h-64 w-full" />
      </PageBody>
    );
  }
  if (!can.edit) {
    return (
      <PageBody>
        <EmptyState kind="no-permission" description="Changing tasks, the trigger or parameters needs CAN_MANAGE on this workflow." />
      </PageBody>
    );
  }
  return <EditorForm key={workflow.data.id} workflow={workflow.data} initial={draftFrom(workflow.data)} canChangeRunAs={can.changeRunAs} />;
}

/**
 * /w/<workspace>/workflows/new and /w/<workspace>/workflows/<id>/edit: the
 * DAG editor. Saving needs CAN_MANAGE; run-as is editable only for IS_OWNER
 * (the creator of a new workflow is its owner).
 */
export function WorkflowEditor({ id }: { id: string | null }) {
  return id ? <EditExisting id={id} /> : <EditorForm workflow={null} initial={emptyDraft()} canChangeRunAs />;
}
