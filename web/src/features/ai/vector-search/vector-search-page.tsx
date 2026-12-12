"use client";

import { Plus, Search } from "lucide-react";
import { useRouter } from "next/navigation";
import { useState } from "react";
import { Button, Card, DataTable, Dialog, EmptyState, ErrorBanner, Field, Input, PageBody, PageHeader, useToast, type Column } from "@/components/kit";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import type { VectorSearchEndpoint } from "@/lib/api/endpoints/ai";
import { isValidName } from "@/lib/session/dev-token";
import { NAME_RULE } from "@/lib/session/rules";
import { useSession } from "@/lib/session/session-context";
import { useUrlState } from "@/lib/url-state";
import { useCreateVectorEndpoint, useVectorEndpoints } from "../queries";
import { LevelChip, VectorEndpointStatePill } from "../shared/state";
import { CreateIndexPanel } from "./create-index-panel";
import { EndpointPanel } from "./endpoint-panel";

export function indexHref(root: string, name: string): string {
  return `${root}/vector-search/indexes/${encodeURIComponent(name)}`;
}

function columns(open: (name: string) => void, me: string): Column<VectorSearchEndpoint>[] {
  return [
    {
      id: "name",
      header: "Endpoint",
      cell: (row) => (
        <button type="button" onClick={() => open(row.name)} className="text-left font-medium break-all text-ink hover:text-accent hover:underline">
          {row.name}
        </button>
      ),
      sortValue: (row) => row.name,
      flags: (row) => (row.creator === me ? ["yours"] : []),
    },
    { id: "state", header: "State", cell: (row) => <VectorEndpointStatePill state={row.state} />, sortValue: (row) => row.state },
    { id: "indexes", header: "Indexes", numeric: true, cell: (row) => row.index_count ?? 0, sortValue: (row) => row.index_count ?? 0 },
    { id: "level", header: "Your access", cell: (row) => <LevelChip level={row.caller_level} />, hideBelow: "sm" },
    { id: "creator", header: "Creator", flex: true, cell: (row) => row.creator ?? "-", hideBelow: "md" },
  ];
}

/**
 * /w/<workspace>/vector-search: vector search endpoints (?endpoint= opens
 * one in a slide-over with its indexes) and create actions for endpoints
 * and indexes. An index opens on its own page.
 */
export function VectorSearchPage() {
  const endpoints = useVectorEndpoints();
  const { root } = useWorkspaceRoute();
  const { principal } = useSession();
  const router = useRouter();
  const { get, patch } = useUrlState();
  const [creatingEndpoint, setCreatingEndpoint] = useState(false);
  const [indexFor, setIndexFor] = useState<string | null>(null);
  const open = get("endpoint");
  const selected = endpoints.data?.find((e) => e.name === open);

  return (
    <PageBody>
      <PageHeader
        title="Vector search"
        icon={Search}
        description="Endpoints that host similarity indexes over catalog tables. An index follows its source table's snapshots and answers through the AI gateway."
        actions={
          <>
            <Button icon={Plus} onClick={() => setIndexFor("")}>
              Create index
            </Button>
            <Button variant="primary" icon={Plus} onClick={() => setCreatingEndpoint(true)}>
              Create endpoint
            </Button>
          </>
        }
      />
      <Card flush>
        <DataTable
          aria-label="Vector search endpoints"
          columns={columns((name) => patch({ endpoint: name }, "push"), principal)}
          rows={endpoints.data}
          rowKey={(row) => row.name}
          error={endpoints.error}
          onRetry={() => void endpoints.refetch()}
          defaultSort={{ id: "name", desc: false }}
          empty={
            <EmptyState
              kind="no-data"
              title="No vector search endpoints"
              description="Create an endpoint, then build indexes on it from catalog tables."
              action={
                <Button variant="primary" icon={Plus} onClick={() => setCreatingEndpoint(true)}>
                  Create endpoint
                </Button>
              }
            />
          }
        />
      </Card>
      {open ? (
        <EndpointPanel
          name={open}
          endpoint={selected}
          onClose={() => patch({ endpoint: null }, "replace")}
          onCreateIndex={() => setIndexFor(open)}
          onOpenIndex={(name) => router.push(indexHref(root, name))}
        />
      ) : null}
      <CreateEndpointDialog open={creatingEndpoint} onOpenChange={setCreatingEndpoint} />
      <CreateIndexPanel
        open={indexFor !== null}
        onOpenChange={(next) => !next && setIndexFor(null)}
        endpoint={indexFor || undefined}
        onCreated={(index) => router.push(indexHref(root, index.name))}
      />
    </PageBody>
  );
}

function CreateEndpointDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (open: boolean) => void }) {
  const [name, setName] = useState("");
  const [touched, setTouched] = useState(false);
  const create = useCreateVectorEndpoint();
  const { toast } = useToast();
  const error = touched && !isValidName(name.trim()) ? NAME_RULE : null;
  const close = (next: boolean) => {
    if (!next) {
      setName("");
      setTouched(false);
      create.reset();
    }
    onOpenChange(next);
  };
  const submit = () => {
    setTouched(true);
    if (!isValidName(name.trim())) return;
    create.mutate(name.trim(), {
      onSuccess: (endpoint) => {
        toast({ title: `Endpoint ${endpoint.name} is provisioning.` });
        close(false);
      },
    });
  };
  return (
    <Dialog
      open={open}
      onOpenChange={close}
      title="Create vector search endpoint"
      description="Hosts indexes in this workspace's data plane. You get CAN_MANAGE on it; grant CAN_USE to let others build indexes."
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
        className="flex flex-col gap-3"
        onSubmit={(event) => {
          event.preventDefault();
          submit();
        }}
      >
        <Field id="vs-endpoint-name" label="Name" hint="Unique in the workspace." error={error}>
          <Input id="vs-endpoint-name" autoComplete="off" value={name} aria-invalid={error ? true : undefined} onChange={(e) => setName(e.target.value)} />
        </Field>
        {create.error ? <ErrorBanner error={create.error} /> : null}
      </form>
    </Dialog>
  );
}
