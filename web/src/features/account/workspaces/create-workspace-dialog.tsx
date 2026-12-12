"use client";

import { AlertTriangle } from "lucide-react";
import Link from "next/link";
import { useState } from "react";
import { Button, Dialog, ErrorBanner, Field, Input, Select, useToast } from "@/components/kit";
import { exhaustedQuotas, quotaRows, type QuotaRow } from "@/features/tenancy/labels";
import { isApiError } from "@/lib/api/errors";
import { useCreateWorkspace } from "@/lib/api/queries";
import type { Account } from "@/lib/api/types";
import { formatCount } from "@/lib/format";
import { isValidName } from "@/lib/session/dev-token";
import { NAME_RULE } from "@/lib/session/rules";
import { useAccountSummary, useDataPlaneRegistrations } from "../queries";

type Props = { open: boolean; onOpenChange: (open: boolean) => void };

/**
 * Needs ACCOUNT_ADMIN. The name is also what development tokens use after
 * `@<account>/`. Shows usage against the account's quotas, refuses past
 * one with an inline RESOURCE_EXHAUSTED message, and in a hybrid account
 * requires one of its customer data planes (tenancy.data_planes).
 */
export function CreateWorkspaceDialog({ open, onOpenChange }: Props) {
  const [name, setName] = useState("");
  const [dataPlane, setDataPlane] = useState("");
  const [touched, setTouched] = useState(false);
  const create = useCreateWorkspace();
  const summary = useAccountSummary();
  const hybrid = summary.data?.deployment_mode === "hybrid";
  const planes = useDataPlaneRegistrations(open && hybrid);
  const customerPlanes = (planes.data ?? []).filter((p) => p.kind === "customer");
  const { toast } = useToast();
  const nameError = touched && !isValidName(name.trim()) ? NAME_RULE : null;
  const planeError = touched && hybrid && dataPlane === "" ? "Pick the data plane the workspace runs on." : null;

  const close = (next: boolean) => {
    if (!next) {
      setName("");
      setDataPlane("");
      setTouched(false);
      create.reset();
    }
    onOpenChange(next);
  };

  const submit = () => {
    setTouched(true);
    if (!isValidName(name.trim()) || (hybrid && dataPlane === "")) return;
    create.mutate(
      { name: name.trim(), dataPlaneId: hybrid ? dataPlane : undefined },
      {
        onSuccess: (workspace) => {
          toast({ title: `Workspace ${workspace.name} created.` });
          close(false);
        },
      },
    );
  };

  const quotaRefusal = isApiError(create.error) && create.error.code === "RESOURCE_EXHAUSTED" ? create.error : null;

  return (
    <Dialog
      open={open}
      onOpenChange={close}
      title="Create workspace"
      description="Attached to the account's metastore; you become its workspace admin."
      dismissible={name === ""}
      footer={
        <>
          <Button onClick={() => close(false)}>Cancel</Button>
          <Button variant="primary" loading={create.isPending} disabled={hybrid && planes.isSuccess && customerPlanes.length === 0} onClick={submit}>
            Create
          </Button>
        </>
      }
    >
      <form
        className="flex flex-col gap-4"
        onSubmit={(event) => {
          event.preventDefault();
          submit();
        }}
      >
        {summary.data ? <QuotaLine account={summary.data} /> : null}
        <Field id="workspace-name" label="Name" hint="Unique in the account." error={nameError}>
          <Input id="workspace-name" value={name} onChange={(event) => setName(event.target.value)} aria-invalid={nameError ? true : undefined} />
        </Field>
        {hybrid ? (
          <DataPlaneField
            value={dataPlane}
            onChange={setDataPlane}
            options={customerPlanes.map((p) => ({ value: p.id, label: p.name }))}
            loading={planes.isPending}
            error={planeError}
            loadError={planes.error}
          />
        ) : null}
        {quotaRefusal && summary.data ? (
          <QuotaRefusal account={summary.data} detail={quotaRefusal.detail} />
        ) : create.error ? (
          <ErrorBanner error={create.error} />
        ) : null}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}

function usage(row: QuotaRow) {
  return `${formatCount(row.used)} of ${formatCount(row.limit)}`;
}

/** Usage against both quotas, before the call. */
function QuotaLine({ account }: { account: Account }) {
  const [workspaces, perDay] = quotaRows(account);
  return (
    <p className="rounded-md border border-border bg-subtle px-3 py-2 text-xs text-foreground">
      Workspaces: <span className="font-medium tabular-nums">{usage(workspaces!)}</span>. Created in the last 24 hours:{" "}
      <span className="font-medium tabular-nums">{usage(perDay!)}</span>.
    </p>
  );
}

/** The inline message of a 429 RESOURCE_EXHAUSTED: which quota, and who can raise it. */
function QuotaRefusal({ account, detail }: { account: Account; detail: string }) {
  const full = exhaustedQuotas(account);
  const which = full.length > 0 ? full.map((row) => `${row.label.toLowerCase()} (${usage(row)})`).join(" and ") : "one of its quotas";
  return (
    <div role="alert" className="flex items-start gap-2 rounded-md border border-ink px-3 py-2 text-xs text-foreground">
      <AlertTriangle aria-hidden className="mt-0.5 size-4 shrink-0 text-ink" />
      <div className="min-w-0">
        <p className="font-semibold text-ink">Workspace quota reached</p>
        <p className="break-words">
          The account is at {which}. Nothing was created. Only the platform team can raise a quota; ask them, or wait until fewer workspaces were
          created in the last 24 hours.
        </p>
        {detail ? <p className="mt-1 break-words text-muted">{detail}</p> : null}
      </div>
    </div>
  );
}

type PlaneProps = {
  value: string;
  onChange: (value: string) => void;
  options: { value: string; label: string }[];
  loading: boolean;
  error: string | null;
  loadError: unknown;
};

/** Hybrid only: the customer data plane the workspace runs on, fixed after creation. */
function DataPlaneField({ value, onChange, options, loading, error, loadError }: PlaneProps) {
  if (loadError) return <ErrorBanner error={loadError} />;
  if (!loading && options.length === 0) {
    return (
      <p role="alert" className="text-xs text-foreground">
        This hybrid account has no data plane yet. Register one under{" "}
        <Link href="/account/data-planes" className="font-medium text-accent underline decoration-accent/40 underline-offset-4 hover:decoration-accent">
          Data planes
        </Link>{" "}
        first; every workspace runs on one of them.
      </p>
    );
  }
  return (
    <Field id="workspace-data-plane" label="Data plane" hint="Where its jobs, marts and databases run. Fixed after creation." error={error}>
      <Select id="workspace-data-plane" aria-label="Data plane" value={value} onValueChange={onChange} options={options} placeholder={loading ? "Loading..." : "Pick a data plane"} disabled={loading} />
    </Field>
  );
}
