"use client";

import { FlaskConical } from "lucide-react";
import { PageBody, PageHeader, TabPanel, Tabs } from "@/components/kit";
import { useDetailTab } from "@/features/catalog/shared/use-detail-tab";
import { CompareTab } from "./compare-tab";
import { DatasetsTab } from "./datasets-tab";
import { useDatasets, useRuns } from "./queries";
import { RunsTab } from "./runs-tab";

const TABS = ["datasets", "runs", "compare"] as const;

/**
 * /w/<workspace>/evaluation (?tab=): datasets, runs and the comparison
 * matrix. Definitions and per-scorer counts live in the control plane;
 * examples, answers and verdicts stay in lake tables of the data plane.
 */
export function EvaluationPage() {
  const [tab, setTab] = useDetailTab(TABS, "datasets");
  const datasets = useDatasets();
  const runs = useRuns();
  return (
    <PageBody>
      <PageHeader
        title="Evaluation"
        icon={FlaskConical}
        description="Score an endpoint's answers on a dataset with LLM judges and assertions, and compare runs per scorer - two agent versions on the same examples, for instance. Runs are jobs run as you."
      />
      <Tabs
        aria-label="Evaluation sections"
        value={tab}
        onValueChange={setTab}
        items={[
          { value: "datasets", label: "Datasets", count: datasets.data?.length },
          { value: "runs", label: "Runs", count: runs.data?.length },
          { value: "compare", label: "Compare" },
        ]}
      >
        <TabPanel value="datasets">
          <DatasetsTab />
        </TabPanel>
        <TabPanel value="runs">
          <RunsTab />
        </TabPanel>
        <TabPanel value="compare">
          <CompareTab />
        </TabPanel>
      </Tabs>
    </PageBody>
  );
}
