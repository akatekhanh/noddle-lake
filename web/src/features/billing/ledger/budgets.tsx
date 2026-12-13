"use client";

import { Plus } from "lucide-react";
import { useState } from "react";
import { Button, ConfirmDialog, DataTable, Dialog, EmptyState, ErrorBanner, Field, Input, Select, useToast, type Column } from "@/components/kit";
import { useAccountWorkspaces } from "@/features/account/queries";
import type { Budget, BudgetRequest } from "@/lib/api/endpoints/billing-ledger";
import { formatMoney, parseMoney } from "./money";
import { useBudgets, useDeleteBudget, useSaveBudget } from "./queries";

// Monthly budgets over the account, a workspace or a tag. Each threshold
// raises one billing alert per cycle. Once a hard cap is reached, starting a
// stopped compute or SQL warehouse in its scope is refused until the next
// cycle or until the budget is raised (running work is untouched).

type Scope = BudgetRequest["scope_kind"];

const SCOPES = [
  { value: "account", label: "Whole account" },
  { value: "workspace", label: "One workspace" },
  { value: "tag", label: "A tag (key=value)" },
];

function parseThresholds(raw: string): number[] | null {
  const parts = raw.split(",").map((p) => p.trim()).filter(Boolean);
  const values = parts.map(Number);
  if (values.length === 0 || values.length > 10 || values.some((v) => !Number.isInteger(v) || v < 1 || v > 200)) return null;
  return values;
}

type DialogProps = { budget: Budget | null; open: boolean; onOpenChange: (open: boolean) => void };

function BudgetDialog({ budget, open, onOpenChange }: DialogProps) {
  const save = useSaveBudget();
  const workspaces = useAccountWorkspaces();
  const { toast } = useToast();
  const [name, setName] = useState(budget?.name ?? "");
  const [scope, setScope] = useState<Scope>(budget?.scope_kind ?? "account");
  const [value, setValue] = useState(budget?.scope_value ?? "");
  const [amount, setAmount] = useState(budget ? (budget.amount_micros / 1_000_000).toFixed(2) : "");
  const [thresholds, setThresholds] = useState((budget?.thresholds ?? [50, 80, 100]).join(", "));
  const [hardCap, setHardCap] = useState(budget?.hard_cap ?? false);
  const micros = parseMoney(amount);
  const levels = parseThresholds(thresholds);
  const amountError = amount === "" || (micros !== null && micros > 0) ? null : "A positive amount, to the cent.";
  const levelError = levels ? null : "1 to 10 whole percents, 1 to 200.";
  const ready = name.trim() !== "" && micros !== null && micros > 0 && levels !== null && (scope === "account" || value.trim() !== "");
  const submit = () => {
    const body: BudgetRequest = { name: name.trim(), scope_kind: scope, scope_value: scope === "account" ? null : value.trim(), amount_micros: micros!, thresholds: levels, hard_cap: hardCap };
    save.mutate(
      { id: budget?.id ?? null, body },
      {
        onSuccess: () => {
          toast({ title: budget ? "Budget saved" : "Budget created" });
          onOpenChange(false);
        },
      },
    );
  };
  return (
    <Dialog
      open={open}
      onOpenChange={onOpenChange}
      title={budget ? "Edit budget" : "New budget"}
      description="Per UTC month, on rated usage before credits."
      footer={
        <>
          <Button onClick={() => onOpenChange(false)}>Cancel</Button>
          <Button variant="primary" disabled={!ready} loading={save.isPending} onClick={submit}>
            Save
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        {save.error ? <ErrorBanner error={save.error} /> : null}
        <Field id="budget-name" label="Name">
          <Input id="budget-name" maxLength={100} value={name} onChange={(e) => setName(e.target.value)} />
        </Field>
        <Field id="budget-scope" label="Scope">
          <Select id="budget-scope" aria-label="Scope" value={scope} onValueChange={(v) => setScope(v as Scope)} options={SCOPES} />
        </Field>
        {scope === "workspace" ? (
          <Field id="budget-workspace" label="Workspace">
            <Select
              id="budget-workspace"
              aria-label="Workspace"
              value={value}
              placeholder="Choose a workspace"
              onValueChange={setValue}
              options={(workspaces.data ?? []).map((w) => ({ value: w.id, label: w.name }))}
            />
          </Field>
        ) : null}
        {scope === "tag" ? (
          <Field id="budget-tag" label="Tag" hint="key=value, as set on computes and jobs.">
            <Input id="budget-tag" value={value} onChange={(e) => setValue(e.target.value)} placeholder="team=data" />
          </Field>
        ) : null}
        <Field id="budget-amount" label="Amount per month" error={amountError}>
          <Input id="budget-amount" inputMode="decimal" value={amount} onChange={(e) => setAmount(e.target.value)} />
        </Field>
        <Field id="budget-thresholds" label="Alert at (% of the amount)" error={levelError}>
          <Input id="budget-thresholds" value={thresholds} onChange={(e) => setThresholds(e.target.value)} />
        </Field>
        <label className="flex items-center gap-2 text-[13px]">
          <input type="checkbox" checked={hardCap} onChange={(e) => setHardCap(e.target.checked)} />
          Hard cap: at 100%, refuse starting stopped computes and SQL warehouses in its scope (running work and default computes are untouched)
        </label>
      </div>
    </Dialog>
  );
}

export function Budgets({ currency = "usd" }: { currency?: string }) {
  const budgets = useBudgets();
  const remove = useDeleteBudget();
  const workspaces = useAccountWorkspaces();
  const { toast } = useToast();
  const [editing, setEditing] = useState<Budget | null | "new">(null);
  const [deleting, setDeleting] = useState<Budget | null>(null);
  const names = new Map((workspaces.data ?? []).map((w) => [w.id, w.name]));
  const scopeLabel = (b: Budget) =>
    b.scope_kind === "account" ? "Whole account" : b.scope_kind === "workspace" ? `Workspace ${names.get(b.scope_value ?? "") ?? b.scope_value}` : `Tag ${b.scope_value}`;
  const columns: Column<Budget>[] = [
    {
      id: "name",
      header: "Budget",
      flex: true,
      cell: (b) => (
        <div className="flex flex-col">
          <span>{b.name}</span>
          <span className="text-xs text-muted">{scopeLabel(b)}</span>
          {b.capped ? <span className="text-xs text-destructive">New compute starts in this scope are refused until next month or until the budget is raised.</span> : null}
        </div>
      ),
      flags: (b) => [...(b.hard_cap && !b.capped ? ["hard cap"] : []), ...(b.capped ? ["hard cap reached"] : [])],
      sortValue: (b) => b.name,
    },
    { id: "amount", header: "Amount", numeric: true, cell: (b) => formatMoney(b.amount_micros, currency), sortValue: (b) => b.amount_micros },
    {
      id: "spent",
      header: "Spent",
      numeric: true,
      cell: (b) => `${formatMoney(b.spent_micros, currency)} (${Math.round((b.spent_micros / b.amount_micros) * 100)}%)`,
      sortValue: (b) => b.spent_micros / b.amount_micros,
    },
    { id: "alerts", header: "Alerts at", hideBelow: "sm", cell: (b) => b.thresholds.map((t) => `${t}%`).join(", ") },
    {
      id: "actions",
      header: "",
      cell: (b) => (
        <div className="flex gap-1">
          <Button size="sm" variant="ghost" onClick={() => setEditing(b)}>
            Edit
          </Button>
          <Button size="sm" variant="ghost" onClick={() => setDeleting(b)}>
            Delete
          </Button>
        </div>
      ),
    },
  ];
  return (
    <div className="flex flex-col gap-3">
      <div className="flex justify-end">
        <Button icon={Plus} variant="primary" onClick={() => setEditing("new")}>
          New budget
        </Button>
      </div>
      <DataTable
        aria-label="Budgets"
        columns={columns}
        rows={budgets.data}
        rowKey={(b) => b.id}
        error={budgets.error}
        onRetry={() => void budgets.refetch()}
        empty={<EmptyState kind="no-data" title="No budgets" description="A budget alerts the account's admins as rated usage crosses its thresholds." />}
      />
      {editing !== null ? (
        <BudgetDialog key={editing === "new" ? "new" : editing.id} budget={editing === "new" ? null : editing} open onOpenChange={(o) => (o ? undefined : setEditing(null))} />
      ) : null}
      <ConfirmDialog
        open={deleting !== null}
        onOpenChange={(o) => (o ? undefined : setDeleting(null))}
        title="Delete this budget?"
        description={deleting ? `${deleting.name} stops alerting. Past alerts stay.` : ""}
        confirmLabel="Delete"
        tone="destructive"
        pending={remove.isPending}
        error={remove.error}
        onConfirm={() => {
          if (!deleting) return;
          remove.mutate(deleting.id, {
            onSuccess: () => {
              toast({ title: "Budget deleted" });
              setDeleting(null);
            },
          });
        }}
      />
    </div>
  );
}
