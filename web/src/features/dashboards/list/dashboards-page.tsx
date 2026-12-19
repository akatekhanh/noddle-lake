"use client";

import { LayoutDashboard, Plus } from "lucide-react";
import { useRouter } from "next/navigation";
import { Button, Card, Chip, DataTable, PageBody, PageHeader, Toolbar, useToast, type Column } from "@/components/kit";
import { CopyId, ListEmpty, NameCell, PrincipalChip, RelativeTime, useListShortcuts } from "@/components/patterns";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { describeError } from "@/lib/api/errors";
import { includesText } from "@/lib/format";
import { useSession } from "@/lib/session/session-context";
import { useUrlState } from "@/lib/url-state";
import type { DashboardSummary } from "../api";
import { callerLevel, newDefinition } from "../model";
import { useCreateDashboard, useDashboards } from "../queries";

function columns(root: string, me: string): Column<DashboardSummary>[] {
  return [
    {
      id: "title",
      header: "Title",
      flex: true,
      sortValue: (d) => d.title.toLowerCase(),
      cell: (d) => (
        <NameCell
          name={d.title}
          href={`${root}/dashboards/${d.id}`}
          secondary={<CopyId value={d.id} short={8} label="Copy dashboard id" />}
        />
      ),
    },
    {
      id: "state",
      header: "Published",
      sortValue: (d) => d.published_at ?? 0,
      cell: (d) =>
        d.published_at ? (
          <div className="flex flex-col items-start gap-0.5">
            <RelativeTime ms={d.published_at} className="text-xs tabular-nums" />
            {d.has_unpublished_changes && callerLevel(d, me) !== "CAN_VIEW" ? <Chip size="sm" tone="soft">Unpublished changes</Chip> : null}
          </div>
        ) : (
          <Chip size="sm" tone="outline">Draft only</Chip>
        ),
    },
    {
      id: "updated",
      header: "Updated",
      hideBelow: "sm",
      sortValue: (d) => d.updated_at,
      cell: (d) => <RelativeTime ms={d.updated_at} className="text-xs tabular-nums" />,
    },
    {
      id: "owner",
      header: "Owner",
      hideBelow: "md",
      sortValue: (d) => d.owner,
      cell: (d) => <PrincipalChip name={d.owner} />,
    },
    {
      id: "level",
      header: "Your access",
      hideBelow: "lg",
      cell: (d) => <span className="text-xs text-muted">{callerLevel(d, me) ?? "-"}</span>,
    },
  ];
}

/**
 * /w/<workspace>/dashboards: the dashboards the caller may view (CAN_VIEW),
 * by title. Any member creates one (createDashboard) and becomes its owner;
 * the new draft opens in the editor. `n` creates, `/` focuses the filter.
 */
export function DashboardsPage() {
  const { root } = useWorkspaceRoute();
  const { principal } = useSession();
  const router = useRouter();
  const { get, patch } = useUrlState();
  const list = useDashboards();
  const create = useCreateDashboard();
  const { toast } = useToast();
  const filter = get("q") ?? "";
  const startNew = () =>
    create.mutate(newDefinition(), {
      onSuccess: (d) => router.push(`${root}/dashboards/${d.id}/edit`),
      onError: (e) => toast({ title: "Could not create the dashboard.", description: describeError(e).detail, tone: "error" }),
    });
  useListShortcuts({ onNew: startNew });
  const rows = list.data?.filter((d) => filter === "" || includesText(d.title, filter) || includesText(d.owner, filter) || includesText(d.id, filter));
  const action = (
    <Button variant="primary" icon={Plus} loading={create.isPending} onClick={startNew} aria-keyshortcuts="n">
      New dashboard
    </Button>
  );
  return (
    <PageBody>
      <PageHeader
        title="Dashboards"
        icon={LayoutDashboard}
        description="Charts and counters over SQL datasets. Viewers see the published version, and every query runs with the viewer's own access."
        actions={action}
      />
      <Toolbar search={{ value: filter, onChange: (value) => patch({ q: value, page: null }), placeholder: "Filter by title, owner or id" }} />
      <Card flush>
        <DataTable
          aria-label="Dashboards"
          columns={columns(root, principal)}
          rows={rows}
          rowKey={(d) => d.id}
          error={list.error}
          onRetry={() => void list.refetch()}
          onRowClick={(d) => router.push(`${root}/dashboards/${d.id}`)}
          defaultSort={{ id: "title", desc: false }}
          empty={
            <ListEmpty
              filtered={Boolean(filter)}
              noun="dashboards"
              onClear={() => patch({ q: null, page: null })}
              description="Create a dashboard to chart the results of SQL datasets on a warehouse."
              action={action}
            />
          }
        />
      </Card>
    </PageBody>
  );
}
