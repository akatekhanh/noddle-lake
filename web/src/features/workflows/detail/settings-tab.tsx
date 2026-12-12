"use client";

import { Trash2 } from "lucide-react";
import { useRouter } from "next/navigation";
import { useState } from "react";
import { Button, Card, ConfirmDialog, useToast } from "@/components/kit";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import type { Workflow } from "@/lib/api/endpoints/workflows";
import { formatTimestamp } from "@/lib/format";
import { describeInterval } from "../cron";
import { MANUAL_TRIGGER, nextRunLine, TRIGGER_LABEL, triggerSummary, type Abilities } from "../model";
import { useDeleteWorkflow } from "../queries";
import { Facts, type Fact } from "./tasks-tab";

function triggerFacts(workflow: Workflow): Fact[] {
  const trigger = workflow.trigger ?? MANUAL_TRIGGER;
  const facts: Fact[] = [{ label: "Trigger", value: TRIGGER_LABEL[trigger.kind] }];
  if (trigger.kind === "cron") {
    facts.push(
      { label: "Schedule", value: triggerSummary(trigger) },
      { label: "Cron", value: trigger.cron, mono: true },
      { label: "Next run", value: nextRunLine(workflow.next_run_at, workflow.paused) ?? "Not scheduled" },
    );
  }
  if (trigger.kind === "table_update") {
    facts.push(
      { label: "Watched tables", value: (trigger.tables ?? []).join(", "), mono: true },
      { label: "Minimum interval", value: describeInterval(trigger.min_interval_seconds ?? 0) },
    );
  }
  if (trigger.kind !== "manual") facts.push({ label: "Paused", value: workflow.paused ? "Yes" : "No" });
  return facts;
}

function DeleteWorkflow({ workflow }: { workflow: Workflow }) {
  const [open, setOpen] = useState(false);
  const remove = useDeleteWorkflow(workflow.id);
  const { root } = useWorkspaceRoute();
  const router = useRouter();
  const { toast } = useToast();
  return (
    <>
      <Button variant="destructive" size="sm" icon={Trash2} onClick={() => setOpen(true)}>
        Delete workflow
      </Button>
      <ConfirmDialog
        open={open}
        onOpenChange={(next) => {
          if (!next) remove.reset();
          setOpen(next);
        }}
        title={`Delete ${workflow.name}?`}
        description="The workflow and its trigger are removed and its active runs are cancelled. Run history stays in system.lakeflow.job_runs."
        confirmLabel="Delete workflow"
        pending={remove.isPending}
        error={remove.error}
        onConfirm={() =>
          remove.mutate(undefined, {
            onSuccess: () => {
              toast({ title: `Deleted ${workflow.name}.` });
              router.push(`${root}/workflows`);
            },
          })
        }
      />
    </>
  );
}

/** Settings tab: trigger, parameters and limits as saved; delete for the owner. */
export function SettingsTab({ workflow, can }: { workflow: Workflow; can: Abilities }) {
  const parameters = workflow.parameters ?? [];
  return (
    <div className="flex flex-col gap-4">
      <Card title="Trigger">
        <Facts items={triggerFacts(workflow)} />
      </Card>
      <Card title="Run settings">
        <Facts
          items={[
            { label: "Run as", value: workflow.run_as ?? workflow.owner, mono: true },
            { label: "Owner", value: workflow.owner, mono: true },
            { label: "Max concurrent runs", value: String(workflow.max_concurrent_runs ?? 1) },
            { label: "Created", value: `${formatTimestamp(workflow.created_at)}${workflow.created_by ? ` by ${workflow.created_by}` : ""}` },
            { label: "Description", value: workflow.description || "None" },
          ]}
        />
      </Card>
      <Card title="Parameters" description="Defaults; a run can override them.">
        {parameters.length === 0 ? (
          <p className="text-xs text-muted">No parameters.</p>
        ) : (
          <Facts items={parameters.map((p) => ({ label: `${p.name} (${p.type})`, value: p.default ?? "No default", mono: true }))} />
        )}
      </Card>
      {can.remove ? (
        <Card title="Delete" description="Only the owner may delete the workflow.">
          <DeleteWorkflow workflow={workflow} />
        </Card>
      ) : null}
    </div>
  );
}
