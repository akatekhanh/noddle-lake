"use client";

import { Plus } from "lucide-react";
import { useState } from "react";
import { Button, Card, DataTable, Dialog, EmptyState, ErrorBanner, Field, Input, useToast, type Column } from "@/components/kit";
import type { SecretScope } from "@/lib/api/types";
import { useUrlState } from "@/lib/url-state";
import { useCreateSecretScope, useSecretScopes } from "../queries";
import { ScopeSlideOver } from "./scope-slide-over";

const SCOPE_PARAM = "scope";
const NAME = /^[A-Za-z0-9_.-]{1,128}$/;

const columns: Column<SecretScope>[] = [
  { id: "name", header: "Scope", flex: true, cell: (row) => <span className="font-medium break-all text-ink">{row.name}</span>, sortValue: (row) => row.name },
  { id: "by", header: "Created by", cell: (row) => row.created_by ?? "-", sortValue: (row) => row.created_by ?? "" },
];

/** Secret scopes of the workspace; one opens in a slide-over (?scope=<id>). Any member may create one and gets MANAGE. */
export function SecretScopesPanel({ workspaceId }: { workspaceId: string }) {
  const scopes = useSecretScopes(workspaceId);
  const create = useCreateSecretScope(workspaceId);
  const { get, patch } = useUrlState();
  const { toast } = useToast();
  const [creating, setCreating] = useState(false);
  const [name, setName] = useState("");
  const [touched, setTouched] = useState(false);
  const open = scopes.data?.find((s) => s.id === get(SCOPE_PARAM)) ?? null;
  const nameError = touched && !NAME.test(name.trim()) ? "Use letters, digits, _, - and . (up to 128)." : null;

  const close = (next: boolean) => {
    if (!next) {
      setName("");
      setTouched(false);
      create.reset();
    }
    setCreating(next);
  };

  const submit = () => {
    setTouched(true);
    if (!NAME.test(name.trim())) return;
    create.mutate(name.trim(), {
      onSuccess: (scope) => {
        toast({ title: `Secret scope ${scope.name} created. You hold MANAGE on it.` });
        close(false);
        patch({ [SCOPE_PARAM]: scope.id ?? null }, "push");
      },
    });
  };

  return (
    <div className="flex flex-col gap-3">
      <Card
        title="Secret scopes"
        description="Named groups of secrets for jobs and computes. Values live in this workspace's data plane; the control plane keeps names and access."
        actions={
          <Button size="sm" variant="primary" icon={Plus} onClick={() => setCreating(true)}>
            Create scope
          </Button>
        }
        flush
      >
        <DataTable
          aria-label="Secret scopes"
          urlPrefix="ss_"
          columns={columns}
          rows={scopes.data}
          rowKey={(row) => row.id ?? row.name}
          error={scopes.error}
          onRetry={() => void scopes.refetch()}
          onRowClick={(row) => patch({ [SCOPE_PARAM]: row.id ?? null }, "push")}
          defaultSort={{ id: "name", desc: false }}
          empty={<EmptyState kind="no-data" compact title="No secret scopes" description="Create a scope to keep credentials out of job code." />}
        />
      </Card>
      <Dialog
        open={creating}
        onOpenChange={close}
        title="Create secret scope"
        description="You get MANAGE on it and can share READ or WRITE."
        dismissible={name === ""}
        footer={
          <>
            <Button onClick={() => close(false)}>Cancel</Button>
            <Button variant="primary" loading={create.isPending} onClick={submit}>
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
          <Field id="scope-name" label="Name" error={nameError}>
            <Input id="scope-name" value={name} onChange={(event) => setName(event.target.value)} aria-invalid={nameError ? true : undefined} />
          </Field>
          {create.error ? <ErrorBanner error={create.error} /> : null}
          <button type="submit" hidden />
        </form>
      </Dialog>
      <ScopeSlideOver workspaceId={workspaceId} scope={open} onClose={() => patch({ [SCOPE_PARAM]: null })} />
    </div>
  );
}
