"use client";

import { useState } from "react";
import { Field, Select, Textarea, type SelectOption } from "@/components/kit";
import { useCatalogs } from "@/features/catalog/queries";
import { useInstances } from "@/features/oltp/queries";
import { useMarts } from "@/features/sql/queries";
import type { WorkflowParameter, WorkflowTask } from "@/lib/api/endpoints/workflows";
import { useInstanceChangeFeeds, useInstanceSyncedTables, useWorkflows } from "../queries";
import type { TaskErrors } from "./draft";

type Props = {
  task: WorkflowTask;
  onChange: (patch: Partial<WorkflowTask>) => void;
  errors: TaskErrors;
  parameters: readonly WorkflowParameter[];
  /** The workflow being edited (a run_workflow task cannot run it). */
  workflowId: string | null;
};

const NO_CATALOG = "__none";

function placeholder(loading: boolean, options: SelectOption[], what: string): string {
  if (loading) return "Loading...";
  return options.length === 0 ? `No ${what}s you can use` : `Pick a ${what}`;
}

function TargetSelect({ label, options, loading, what, task, onChange, error }: {
  label: string;
  options: SelectOption[];
  loading: boolean;
  what: string;
  task: WorkflowTask;
  onChange: Props["onChange"];
  error?: string;
}) {
  const known = options.some((o) => o.value === task.target_id);
  return (
    <Field id="task-target" label={label} error={error} hint={task.target_id && !known ? `Current target: ${task.target_id}` : undefined}>
      <Select
        id="task-target"
        aria-label={label}
        value={known ? (task.target_id ?? "") : ""}
        onValueChange={(target_id) => onChange({ target_id })}
        placeholder={placeholder(loading, options, what)}
        options={options}
      />
    </Field>
  );
}

function InstanceTarget({ feeds, ...props }: Omit<Props, "parameters" | "workflowId"> & { feeds: boolean }) {
  const [instance, setInstance] = useState("");
  const instances = useInstances();
  const synced = useInstanceSyncedTables(feeds ? "" : instance);
  const changeFeeds = useInstanceChangeFeeds(feeds ? instance : "");
  const list = feeds ? changeFeeds : synced;
  const options = (list.data ?? []).map((t) => ({ value: t.id, label: `${t.source_table} -> ${t.target_table}` }));
  const instanceOptions = (instances.data ?? []).map((i) => ({ value: i.name, label: i.name }));
  return (
    <div className="flex flex-col gap-3">
      <Field id="task-instance" label="Database instance">
        <Select
          id="task-instance"
          aria-label="Database instance"
          value={instance}
          onValueChange={setInstance}
          placeholder={placeholder(instances.isPending, instanceOptions, "instance")}
          options={instanceOptions}
        />
      </Field>
      <TargetSelect
        label={feeds ? "Change feed" : "Synced table"}
        what={feeds ? "change feed" : "synced table"}
        options={options}
        loading={instance !== "" && list.isPending}
        task={props.task}
        onChange={props.onChange}
        error={props.errors.target}
      />
    </div>
  );
}

function SqlTarget({ task, onChange, errors, parameters }: Props) {
  const catalogs = useCatalogs();
  const options = [{ value: NO_CATALOG, label: "No default catalog" }, ...(catalogs.data ?? []).map((c) => ({ value: c.name, label: c.name }))];
  return (
    <div className="flex flex-col gap-3">
      <Field id="task-catalog" label="Default catalog" hint="Unqualified table names resolve in this catalog.">
        <Select
          id="task-catalog"
          aria-label="Default catalog"
          value={task.catalog || NO_CATALOG}
          onValueChange={(value) => onChange({ catalog: value === NO_CATALOG ? undefined : value })}
          options={options}
        />
      </Field>
      <Field
        id="task-sql"
        label="SQL"
        error={errors.sql}
        hint={
          parameters.length > 0
            ? `Parameters bind as literals: ${parameters.map((p) => `:${p.name}`).join(", ")}.`
            : "Add workflow parameters to bind values as :name literals."
        }
      >
        <Textarea
          id="task-sql"
          mono
          rows={8}
          spellCheck={false}
          autoCapitalize="off"
          autoCorrect="off"
          placeholder="INSERT INTO lake.sales.daily SELECT ..."
          value={task.sql ?? ""}
          onChange={(event) => onChange({ sql: event.target.value })}
          aria-invalid={errors.sql ? true : undefined}
          className="min-h-40 resize-y"
        />
      </Field>
    </div>
  );
}

function MartTarget(props: Props) {
  const marts = useMarts();
  const options = (marts.data ?? []).map((m) => ({ value: m.id, label: m.name }));
  return <TargetSelect label="Mart" what="mart" options={options} loading={marts.isPending} task={props.task} onChange={props.onChange} error={props.errors.target} />;
}

function WorkflowTarget(props: Props) {
  const workflows = useWorkflows();
  const options = (workflows.data ?? []).filter((w) => w.id !== props.workflowId).map((w) => ({ value: w.id, label: w.name }));
  return <TargetSelect label="Workflow to run" what="workflow" options={options} loading={workflows.isPending} task={props.task} onChange={props.onChange} error={props.errors.target} />;
}

/** The kind-specific part of a task: SQL text, or what the task refreshes or runs. */
export function TaskTarget(props: Props) {
  switch (props.task.kind) {
    case "sql":
      return <SqlTarget {...props} />;
    case "mart_refresh":
      return <MartTarget {...props} />;
    case "synced_table_refresh":
      return <InstanceTarget task={props.task} onChange={props.onChange} errors={props.errors} feeds={false} />;
    case "change_feed_refresh":
      return <InstanceTarget task={props.task} onChange={props.onChange} errors={props.errors} feeds />;
    case "run_workflow":
      return <WorkflowTarget {...props} />;
  }
}
