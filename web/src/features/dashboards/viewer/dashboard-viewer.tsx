"use client";

import { LayoutDashboard, Pencil, Share2 } from "lucide-react";
import { useRouter } from "next/navigation";
import { useState } from "react";
import { Chip, EmptyState, ErrorBanner, PageBody, PageHeader, SegmentedControl, SkeletonRows, Tabs, useRecordRecent } from "@/components/kit";
import { GatedButton, PrincipalChip, RelativeTime } from "@/components/patterns";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { isApiError } from "@/lib/api/errors";
import { useSession } from "@/lib/session/session-context";
import { useUrlState } from "@/lib/url-state";
import type { Dashboard, Definition } from "../api";
import { abilities, callerLevel, needs } from "../model";
import { useDashboard } from "../queries";
import type { FilterValues } from "../statement";
import { DashboardGrid } from "./dashboard-grid";
import { FilterBar } from "./filter-bar";
import { ShareDialog } from "./share-dialog";

type Version = "published" | "draft";

/** The definition a caller sees in `version` (draft only from CAN_RUN up). */
export function shownDefinition(d: Dashboard, version: Version): Definition | null {
  return version === "draft" ? (d.draft ?? null) : (d.published?.definition ?? null);
}

/**
 * /w/<workspace>/dashboards/<id>: the published version for every CAN_VIEW
 * holder; CAN_RUN and above may switch to the draft (?version=draft).
 * Pages are tabs (?page=), the filter bar scopes every widget below it, and
 * every query runs as the viewer.
 */
export function DashboardViewer({ id }: { id: string }) {
  const { root } = useWorkspaceRoute();
  const router = useRouter();
  const { principal } = useSession();
  const { get, patch } = useUrlState();
  const q = useDashboard(id);
  const [values, setValues] = useState<FilterValues>({});
  const [sharing, setSharing] = useState(false);
  useRecordRecent(q.data ? { href: `${root}/dashboards/${id}`, label: q.data.title, kind: "Dashboard" } : null);

  if (q.isPending) {
    return (
      <PageBody>
        <SkeletonRows rows={6} />
      </PageBody>
    );
  }
  if (q.error || !q.data) {
    const missing = isApiError(q.error) && (q.error.code === "NOT_FOUND" || q.error.code === "PERMISSION_DENIED");
    return (
      <PageBody>
        {missing ? (
          <EmptyState kind="no-permission" title="Dashboard not found" description="It does not exist, or it was not shared with you (CAN_VIEW)." />
        ) : (
          <ErrorBanner error={q.error} onRetry={() => void q.refetch()} />
        )}
      </PageBody>
    );
  }
  const d = q.data;
  const level = callerLevel(d, principal);
  const can = abilities(level);
  const asked = get("version") === "draft" && can.seeDraft ? "draft" : "published";
  const version: Version = asked === "published" && !d.published && can.seeDraft ? "draft" : asked;
  const def = shownDefinition(d, version);
  const pageId = get("page") ?? def?.pages[0]?.id ?? "";
  const page = def?.pages.find((p) => p.id === pageId) ?? def?.pages[0];

  const badges = (
    <>
      {d.published ? <Chip size="sm">Published</Chip> : <Chip size="sm" tone="soft">Not published</Chip>}
      {can.seeDraft && d.published && d.has_unpublished_changes ? <Chip size="sm" tone="soft">Unpublished changes</Chip> : null}
    </>
  );
  const actions = (
    <div className="flex items-center gap-2">
      {can.seeDraft ? (
        <SegmentedControl<Version>
          aria-label="Version"
          size="sm"
          value={version}
          onChange={(v) => patch({ version: v === "draft" ? "draft" : null, page: null })}
          options={[
            { value: "published", label: "Published", disabled: !d.published },
            { value: "draft", label: "Draft" },
          ]}
        />
      ) : null}
      <GatedButton allowed={can.share} reason={needs("CAN_MANAGE", "Sharing")} icon={Share2} onClick={() => setSharing(true)}>
        Share
      </GatedButton>
      <GatedButton allowed={can.edit} reason={needs("CAN_EDIT", "Editing")} variant="primary" icon={Pencil} onClick={() => router.push(`${root}/dashboards/${id}/edit`)}>
        Edit
      </GatedButton>
    </div>
  );
  const facts = [
    { label: "Owner", value: <PrincipalChip name={d.owner} /> },
    { label: version === "draft" ? "Updated" : "Published", value: <RelativeTime ms={version === "draft" ? d.updated_at : d.published?.published_at} /> },
    ...(d.published && version === "published" ? [{ label: "By", value: d.published.published_by }] : []),
  ];

  return (
    <PageBody>
      <PageHeader
        icon={LayoutDashboard}
        title={def?.title ?? d.title}
        breadcrumbs={[{ label: "Dashboards", href: `${root}/dashboards` }, { label: d.title }]}
        description={def?.description ?? undefined}
        badges={badges}
        facts={facts}
        actions={actions}
      />
      {!def || !page ? (
        <EmptyState
          kind="no-data"
          bordered
          title="Not published yet"
          description={can.edit ? "Viewers see this dashboard once it is published. Open the editor to build it and publish." : "Its editors have not published it yet; viewers see it once they do."}
        />
      ) : (
        <>
          <FilterBar def={def} values={values} onChange={(fid, v) => setValues((all) => ({ ...all, [fid]: v }))} source={{ dashboardId: id, version }} />
          {def.pages.length > 1 ? (
            <Tabs aria-label="Pages" size="sm" value={page.id} onValueChange={(p) => patch({ page: p }, "push")} items={def.pages.map((p) => ({ value: p.id, label: p.title }))}>
              {null}
            </Tabs>
          ) : null}
          {page.widgets.length === 0 ? (
            <EmptyState kind="no-data" bordered description="This page has no widgets yet." />
          ) : (
            <DashboardGrid source={{ dashboardId: id, version, definition: def, values }} page={page} />
          )}
        </>
      )}
      <ShareDialog open={sharing} onOpenChange={setSharing} id={id} title={d.title} />
    </PageBody>
  );
}
