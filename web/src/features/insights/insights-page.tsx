"use client";

import { Gauge } from "lucide-react";
import { useState } from "react";
import { PageBody, PageHeader, TabPanel, Tabs } from "@/components/kit";
import { useUrlState } from "@/lib/url-state";
import { HealthSection } from "./health/health-section";
import { WINDOWS } from "./health/time";
import { HistoryFilters } from "./history/history-filters";
import { HistorySummary } from "./history/history-summary";
import { HistoryTable } from "./history/history-table";
import { QuerySlideOver } from "./history/query-slide-over";
import { historyFilter, parseView, type HistoryParams, type View } from "./model";
import { useInsightComputes, useQueryHistory } from "./queries";

const TAB_ITEMS = [
  { value: "history", label: "History" },
  { value: "slow", label: "Slow" },
  { value: "failed", label: "Failed" },
  { value: "health", label: "Compute health" },
];

function HistoryView({ params, anchor, onRefresh }: { params: HistoryParams & { view: Exclude<View, "health"> }; anchor: number; onRefresh: () => void }) {
  const { get, patch } = useUrlState();
  const computes = useInsightComputes();
  const filter = historyFilter(params, anchor);
  const history = useQueryHistory(filter);
  const rows = history.data?.pages.flatMap((page) => page.entries);
  const selected = rows?.find((row) => row.statement_id === get("drawer")) ?? null;
  const filtered = Boolean(params.compute || params.principal || params.status || params.min);
  return (
    <>
      <HistoryFilters params={params} computes={computes.data} onChange={(changes) => patch({ ...changes, drawer: null })} onRefresh={onRefresh} />
      <HistorySummary rows={rows} more={Boolean(history.hasNextPage)} />
      <HistoryTable
        view={params.view}
        history={history}
        filtered={filtered}
        activeId={selected?.statement_id ?? null}
        onOpen={(entry) => patch({ drawer: entry.statement_id }, "push")}
      />
      <QuerySlideOver entry={selected} onClose={() => patch({ drawer: null })} />
    </>
  );
}

/**
 * /w/<workspace>/insights: query history (M1) with slow and failed views and
 * a slide-over per statement whose text and profile come from the data
 * plane, plus compute health per warehouse and job pool.
 */
export function InsightsPage() {
  const { get, patch } = useUrlState();
  const [anchor, setAnchor] = useState(() => Date.now());
  const view = parseView(get("view"));
  const windowParam = Number(get("window"));
  const windowMinutes = WINDOWS.some((w) => w.value === windowParam) ? windowParam : 60;
  const params: HistoryParams = {
    view,
    compute: get("compute"),
    principal: get("principal"),
    status: get("status"),
    range: get("range"),
    min: get("min"),
  };

  return (
    <PageBody>
      <PageHeader
        title="Query insights"
        icon={Gauge}
        description="Who ran what, where, for how long. History holds no query text; a statement's text and profile come straight from your data plane."
      />
      <Tabs aria-label="Insights views" value={view} onValueChange={(next) => patch({ view: next === "history" ? null : next, drawer: null }, "push")} items={TAB_ITEMS}>
        {(["history", "slow", "failed"] as const).map((v) => (
          <TabPanel key={v} value={v}>
            {view === v ? <HistoryView params={{ ...params, view: v }} anchor={anchor} onRefresh={() => setAnchor(Date.now())} /> : null}
          </TabPanel>
        ))}
        <TabPanel value="health">
          <HealthSection windowMinutes={windowMinutes} onWindowChange={(minutes) => patch({ window: minutes === 60 ? null : String(minutes) })} />
        </TabPanel>
      </Tabs>
    </PageBody>
  );
}
