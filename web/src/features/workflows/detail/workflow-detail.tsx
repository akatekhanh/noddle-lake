"use client";

import { Pause, Pencil, Play, Workflow as WorkflowIcon } from "lucide-react";
import Link from "next/link";
import { useRouter } from "next/navigation";
import { useState } from "react";
import { Button, Chip, PageBody, PageHeader, Skeleton, TabPanel, Tabs, useToast } from "@/components/kit";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { QueryFailure } from "@/features/catalog/shared/query-state";
import { AclPanel } from "@/features/permissions/acl/acl-panel";
import type { Workflow } from "@/lib/api/endpoints/workflows";
import { describeError } from "@/lib/api/errors";
import { useUrlState } from "@/lib/url-state";
import { useWorkflowAbilities } from "../access";
import { MANUAL_TRIGGER, nextRunLine, triggerSummary } from "../model";
import { useSetPaused, useWorkflow, useWorkflowAcl } from "../queries";
import { RunNowDialog } from "../shared/run-now-dialog";
import { RunsTab } from "./runs-tab";
import { SettingsTab } from "./settings-tab";
import { TasksTab } from "./tasks-tab";

const TABS = [
  { value: "runs", label: "Runs" },
  { value: "tasks", label: "Tasks" },
  { value: "settings", label: "Settings" },
];
const PERMISSIONS = { value: "permissions", label: "Permissions" };

const editLink = "inline-flex h-8 items-center gap-1.5 rounded-md border border-border bg-surface px-3 text-[13px] font-medium text-foreground hover:bg-subtle";

function PauseButton({ workflow }: { workflow: Workflow }) {
  const pause = useSetPaused();
  const { toast } = useToast();
  return (
    <Button
      icon={workflow.paused ? Play : Pause}
      loading={pause.isPending}
      onClick={() =>
        pause.mutate(
          { id: workflow.id, paused: !workflow.paused },
          {
            onSuccess: (saved) => toast({ title: saved.paused ? "Trigger paused." : "Trigger resumed; a missed schedule runs once." }),
            onError: (error) => toast({ title: "Could not change the trigger.", description: describeError(error).detail, tone: "error" }),
          },
        )
      }
    >
      {workflow.paused ? "Resume" : "Pause"}
    </Button>
  );
}

function Permissions({ workflow }: { workflow: Workflow }) {
  const { acl, writer } = useWorkflowAcl(workflow.id, true);
  return <AclPanel type="workflow" objectLabel={`workflow ${workflow.name}`} owner={workflow.owner} acl={acl} writer={writer} />;
}

function Detail({ workflow }: { workflow: Workflow }) {
  const { root } = useWorkspaceRoute();
  const router = useRouter();
  const { get, patch } = useUrlState();
  const can = useWorkflowAbilities(workflow);
  const [running, setRunning] = useState(false);
  const items = can.managePermissions ? [...TABS, PERMISSIONS] : TABS;
  const requested = get("tab") ?? "runs";
  const tab = items.some((t) => t.value === requested) ? requested : "runs";
  const trigger = workflow.trigger ?? MANUAL_TRIGGER;
  const next = trigger.kind !== "manual" ? nextRunLine(workflow.next_run_at, workflow.paused) : null;

  return (
    <PageBody>
      <PageHeader
        title={workflow.name}
        icon={WorkflowIcon}
        eyebrow={<Link href={`${root}/workflows`}>Workflows</Link>}
        description={workflow.description || undefined}
        facts={
          <>
            <span>{triggerSummary(trigger)}</span>
            {next ? <span>{next}</span> : null}
            <span>
              Owner <span className="text-foreground">{workflow.owner}</span>
            </span>
            <span>
              Runs as <span className="text-foreground">{workflow.run_as ?? workflow.owner}</span>
            </span>
            {workflow.paused ? <Chip tone="outline">paused</Chip> : null}
          </>
        }
        actions={
          <>
            {can.edit && trigger.kind !== "manual" ? <PauseButton workflow={workflow} /> : null}
            {can.edit ? (
              <Link href={`${root}/workflows/${workflow.id}/edit`} className={editLink}>
                <Pencil aria-hidden className="size-3.5" />
                Edit
              </Link>
            ) : null}
            {can.run ? (
              <Button variant="primary" icon={Play} onClick={() => setRunning(true)}>
                Run now
              </Button>
            ) : null}
          </>
        }
      />
      {!can.run ? <p className="mb-3 text-xs text-muted">Running, cancelling and repairing need CAN_MANAGE_RUN on this workflow.</p> : null}
      <Tabs aria-label="Workflow" value={tab} onValueChange={(value) => patch({ tab: value === "runs" ? null : value, task: null }, "push")} items={items}>
        <TabPanel value="runs">
          <RunsTab workflow={workflow} />
        </TabPanel>
        <TabPanel value="tasks">
          <TasksTab workflow={workflow} />
        </TabPanel>
        <TabPanel value="settings">
          <SettingsTab workflow={workflow} can={can} />
        </TabPanel>
        {can.managePermissions ? (
          <TabPanel value="permissions">
            <Permissions workflow={workflow} />
          </TabPanel>
        ) : null}
      </Tabs>
      <RunNowDialog
        workflowId={running ? workflow.id : null}
        onClose={() => setRunning(false)}
        onStarted={(run) => run.state !== "skipped" && router.push(`${root}/workflows/${workflow.id}/runs/${run.run_id}`)}
      />
    </PageBody>
  );
}

/** /w/<workspace>/workflows/<id>: tabs Runs (matrix), Tasks (DAG), Settings, Permissions (CAN_MANAGE). */
export function WorkflowDetail({ id }: { id: string }) {
  const workflow = useWorkflow(id);
  if (workflow.data) return <Detail workflow={workflow.data} />;
  return (
    <PageBody>
      {workflow.error ? (
        <QueryFailure error={workflow.error} onRetry={() => void workflow.refetch()} what="workflow" privilege="CAN_VIEW on the workflow" />
      ) : (
        <div className="flex flex-col gap-2">
          <Skeleton className="h-8 w-1/3" />
          <Skeleton className="h-48 w-full" />
        </div>
      )}
    </PageBody>
  );
}
