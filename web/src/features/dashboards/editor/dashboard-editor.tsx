"use client";

import { Eye, LayoutDashboard, Plus, Save, Send, Share2, Trash2 } from "lucide-react";
import { useRouter } from "next/navigation";
import { useEffect, useState } from "react";
import { Button, Chip, ConfirmDialog, EmptyState, ErrorBanner, Input, MenuButton, PageBody, PageHeader, SkeletonRows, Tabs, TabPanel, useToast } from "@/components/kit";
import { GatedButton } from "@/components/patterns";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { describeError, isApiError } from "@/lib/api/errors";
import { useSession } from "@/lib/session/session-context";
import { useUrlState } from "@/lib/url-state";
import type { Dashboard, Definition, Widget, WidgetType } from "../api";
import { abilities, callerLevel, needs, WIDGET_LABEL, WIDGET_TYPES } from "../model";
import { useDashboard, useDeleteDashboard, usePublishDashboard, useUpdateDashboard } from "../queries";
import { ShareDialog } from "../viewer/share-dialog";
import { DatasetsPanel } from "./datasets-panel";
import { addPage, addWidget, draftProblems, moveWidget, removePage, removeWidget, renamePage, updateWidget } from "./draft";
import { EditGrid } from "./edit-grid";
import { FiltersPanel } from "./filters-panel";
import { SettingsPanel } from "./settings-panel";
import { WidgetBuilder } from "./widget-builder";

type Section = "layout" | "datasets" | "filters" | "settings";

/** /w/<workspace>/dashboards/<id>/edit: the draft, for CAN_EDIT and above. */
export function DashboardEditor({ id }: { id: string }) {
  const { principal } = useSession();
  const q = useDashboard(id);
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
        {missing ? <EmptyState kind="no-permission" title="Dashboard not found" description="It does not exist, or it was not shared with you." /> : <ErrorBanner error={q.error} onRetry={() => void q.refetch()} />}
      </PageBody>
    );
  }
  const level = callerLevel(q.data, principal);
  if (!abilities(level).edit || !q.data.draft) {
    return (
      <PageBody>
        <EmptyState kind="no-permission" title="You cannot edit this dashboard" description={needs("CAN_EDIT", "Changing the draft")} />
      </PageBody>
    );
  }
  return <Editor dashboard={q.data} draft={q.data.draft} />;
}

function Editor({ dashboard, draft: initial }: { dashboard: Dashboard; draft: Definition }) {
  const { root } = useWorkspaceRoute();
  const { principal } = useSession();
  const router = useRouter();
  const { get, patch } = useUrlState();
  const { toast } = useToast();
  const [def, setDef] = useState<Definition>(initial);
  const [dirty, setDirty] = useState(false);
  const [editing, setEditing] = useState<Widget | null>(null);
  const [sharing, setSharing] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const save = useUpdateDashboard(dashboard.id);
  const publish = usePublishDashboard(dashboard.id);
  const remove = useDeleteDashboard();
  const can = abilities(callerLevel(dashboard, principal));
  const section = (get("section") as Section | null) ?? "layout";
  const page = def.pages.find((p) => p.id === get("page")) ?? def.pages[0]!;
  const problems = draftProblems(def);

  useEffect(() => {
    if (!dirty) return;
    const warn = (e: BeforeUnloadEvent) => e.preventDefault();
    window.addEventListener("beforeunload", warn);
    return () => window.removeEventListener("beforeunload", warn);
  }, [dirty]);

  const change = (next: Definition) => {
    setDef(next);
    setDirty(true);
  };
  const doSave = (then?: () => void) =>
    save.mutate(def, {
      onSuccess: (saved) => {
        if (saved.draft) setDef(saved.draft);
        setDirty(false);
        then?.();
        if (!then) toast({ title: "Draft saved." });
      },
      onError: (e) => toast({ title: "Could not save the draft.", description: describeError(e).detail, tone: "error" }),
    });
  const doPublish = () => {
    const go = () =>
      publish.mutate(undefined, {
        onSuccess: () => toast({ title: "Published. Viewers now see this version." }),
        onError: (e) => toast({ title: "Could not publish.", description: describeError(e).detail, tone: "error" }),
      });
    if (dirty) doSave(go);
    else go();
  };
  const newWidget = (type: WidgetType) => {
    const { def: next, widget } = addWidget(def, page.id, type, def.datasets[0]?.name ?? null);
    change(next);
    setEditing(widget);
  };
  const unpublished = dirty || dashboard.has_unpublished_changes;

  const actions = (
    <div className="flex flex-wrap items-center gap-2">
      <Button icon={Eye} onClick={() => router.push(`${root}/dashboards/${dashboard.id}${dirty ? "" : "?version=draft"}`)}>
        View
      </Button>
      <GatedButton allowed={can.share} reason={needs("CAN_MANAGE", "Sharing")} icon={Share2} onClick={() => setSharing(true)}>
        Share
      </GatedButton>
      <GatedButton allowed={problems.length === 0} reason={problems[0] ?? ""} icon={Save} loading={save.isPending} onClick={() => doSave()} disabled={!dirty}>
        Save
      </GatedButton>
      <GatedButton allowed={problems.length === 0} reason={problems[0] ?? ""} variant="primary" icon={Send} loading={publish.isPending} onClick={doPublish} disabled={!unpublished}>
        Publish
      </GatedButton>
      <GatedButton allowed={can.remove} reason={needs("CAN_MANAGE", "Deleting")} variant="ghost" iconOnly icon={Trash2} aria-label="Delete dashboard" onClick={() => setDeleting(true)} />
    </div>
  );

  return (
    <PageBody>
      <PageHeader
        icon={LayoutDashboard}
        breadcrumbs={[{ label: "Dashboards", href: `${root}/dashboards` }, { label: dashboard.title, href: `${root}/dashboards/${dashboard.id}` }, { label: "Edit" }]}
        title={<Input aria-label="Dashboard title" className="h-8 w-80 text-base font-semibold" maxLength={200} value={def.title} onChange={(e) => change({ ...def, title: e.target.value })} />}
        badges={unpublished ? <Chip size="sm" tone="soft">{dirty ? "Unsaved changes" : "Unpublished changes"}</Chip> : <Chip size="sm">Published</Chip>}
        actions={actions}
      />
      {problems.length > 0 ? (
        <ul role="status" className="mb-3 list-inside list-disc rounded-md border border-border bg-subtle px-3 py-2 text-xs text-foreground">
          {problems.slice(0, 4).map((p) => (
            <li key={p}>{p}</li>
          ))}
        </ul>
      ) : null}
      <Tabs
        aria-label="Editor"
        value={section}
        onValueChange={(v) => patch({ section: v === "layout" ? null : v }, "push")}
        items={[
          { value: "layout", label: "Layout", count: page.widgets.length },
          { value: "datasets", label: "Datasets", count: def.datasets.length },
          { value: "filters", label: "Filters", count: (def.filters ?? []).length },
          { value: "settings", label: "Settings" },
        ]}
      >
        <TabPanel value="layout">
          <div className="mb-3 flex flex-wrap items-center gap-2">
            <div role="tablist" aria-label="Pages" className="flex flex-wrap gap-1">
              {def.pages.map((p) => (
                <button
                  key={p.id}
                  role="tab"
                  type="button"
                  aria-selected={p.id === page.id}
                  onClick={() => patch({ page: p.id })}
                  className="h-7 rounded-md px-2.5 text-xs text-muted hover:bg-subtle aria-selected:bg-accent-soft aria-selected:font-medium aria-selected:text-ink"
                >
                  {p.title}
                </button>
              ))}
            </div>
            <Button
              size="sm"
              variant="ghost"
              icon={Plus}
              onClick={() => {
                const { def: next, page: created } = addPage(def);
                change(next);
                patch({ page: created.id });
              }}
            >
              Page
            </Button>
            <Input aria-label="Page title" compact className="w-40" value={page.title} onChange={(e) => change(renamePage(def, page.id, e.target.value))} />
            {def.pages.length > 1 ? (
              <Button size="sm" variant="ghost" icon={Trash2} onClick={() => change(removePage(def, page.id))}>
                Remove page
              </Button>
            ) : null}
            <div className="ml-auto">
              <MenuButton label="Add widget" icon={Plus} variant="primary" size="sm" items={WIDGET_TYPES.map((t) => ({ label: WIDGET_LABEL[t], onSelect: () => newWidget(t) }))} />
            </div>
          </div>
          {page.widgets.length === 0 ? (
            <EmptyState kind="no-data" bordered description="Add a widget, pick its dataset and fields, then drag it into place on the 12-column grid." />
          ) : (
            <EditGrid
              source={{ dashboardId: dashboard.id, version: "draft", definition: def, values: {} }}
              page={page}
              onMove={(wid, p) => change(moveWidget(def, wid, p))}
              onEdit={setEditing}
              onRemove={(w) => change(removeWidget(def, w.id))}
            />
          )}
        </TabPanel>
        <TabPanel value="datasets">
          <DatasetsPanel
            def={def}
            onChange={change}
            onSuggest={(dataset, s) => {
              const { def: next, widget } = addWidget(def, page.id, s.type, dataset);
              change(updateWidget(next, { ...widget, title: s.title || null, encodings: s.encodings }));
              toast({ title: `Added a ${WIDGET_LABEL[s.type].toLowerCase()} widget to ${page.title}.` });
            }}
          />
        </TabPanel>
        <TabPanel value="filters">
          <FiltersPanel def={def} onChange={change} />
        </TabPanel>
        <TabPanel value="settings">
          <SettingsPanel def={def} onChange={change} nextRefreshAt={dashboard.next_refresh_at} />
        </TabPanel>
      </Tabs>
      <WidgetBuilder
        dashboardId={dashboard.id}
        def={def}
        widget={editing}
        onClose={() => setEditing(null)}
        onApply={(w) => {
          change(updateWidget(def, w));
          setEditing(null);
        }}
      />
      <ShareDialog open={sharing} onOpenChange={setSharing} id={dashboard.id} title={dashboard.title} />
      <ConfirmDialog
        open={deleting}
        onOpenChange={setDeleting}
        title={`Delete ${dashboard.title}?`}
        description="The draft, the published version and its permissions are deleted. Viewers lose it at once."
        confirmLabel="Delete dashboard"
        tone="destructive"
        pending={remove.isPending}
        error={remove.error}
        onConfirm={() =>
          remove.mutate(dashboard.id, {
            onSuccess: () => router.push(`${root}/dashboards`),
          })
        }
      />
    </PageBody>
  );
}
