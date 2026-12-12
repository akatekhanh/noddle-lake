import { screen, within } from "@testing-library/react";
import { seedJob } from "@/test/msw/fake-db";
import { caller } from "@/test/msw/fake-metastore";
import { grantWorkflow, seedWorkflow, seedWorkflowRun, workflowStore } from "@/test/msw/fake-workflows";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import { DEFAULT_TASK } from "../editor/draft";
import { RunDetail } from "./run-detail";

const task = (key: string, depends_on: string[] = []) => ({ ...DEFAULT_TASK, key, sql: "SELECT 1", depends_on });

// extract -> clean -> (report, publish)
function seedPipeline(owner = "ann") {
  return seedWorkflow({ name: "pipeline", owner, tasks: [task("extract"), task("clean", ["extract"]), task("report", ["clean"]), task("publish", ["clean"])] });
}

function url(workflowId: string, runId: string) {
  return `/w/default/workflows/${workflowId}/runs/${runId}`;
}

describe("RunDetail", () => {
  // covers("AC-WF-01")
  it("colours the DAG by task state and repairs the failed task and its downstream tasks", async () => {
    const workflow = seedPipeline();
    const job = seedJob({ status: "succeeded", attempt: 1 });
    const run = seedWorkflowRun(
      workflow,
      { state: "failed" },
      {
        extract: { job_id: job.id },
        clean: { state: "failed", error: "Table lake.sales.raw does not exist" },
        report: { state: "skipped", started_at: null, ended_at: null },
        publish: { state: "skipped", started_at: null, ended_at: null },
      },
    );
    const { user } = renderWithProviders(<RunDetail workflowId={workflow.id} runId={run.run_id} />, { url: url(workflow.id, run.run_id) });

    const graph = await screen.findByRole("group", { name: "Run graph" });
    expect(within(graph).getByRole("button", { name: /^clean, .*Failed/ })).toBeInTheDocument();
    expect(within(graph).getByRole("button", { name: /^report, .*Skipped/ })).toBeInTheDocument();
    expect(screen.getByText("Table lake.sales.raw does not exist")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Repair run" }));
    const dialog = await screen.findByRole("dialog", { name: "Repair this run" });
    expect(within(dialog).getByRole("checkbox", { name: /clean/ })).toBeChecked();
    expect(within(dialog).getByRole("checkbox", { name: /extract/ })).not.toBeChecked();
    const downstream = within(dialog).getByLabelText("Downstream tasks");
    expect(within(downstream).getAllByText(/report|publish/).map((n) => n.textContent)).toEqual(["report", "publish"]);
    await user.click(within(dialog).getByRole("button", { name: "Repair 3 tasks" }));

    expect(await screen.findByText("Repair started; 3 tasks re-run.")).toBeInTheDocument();
    expect(workflowStore().writes.at(-1)).toMatchObject({ op: "repair", body: { tasks: ["clean"] } });
    const repaired = workflowStore().runs[0]!;
    expect(repaired.attempt).toBe(2);
    expect(repaired.tasks?.find((t) => t.task_key === "extract")?.state).toBe("succeeded");
    expect(repaired.tasks?.filter((t) => t.state === "queued").map((t) => t.task_key)).toEqual(["clean", "report", "publish"]);
    expect(await screen.findByText("Repair attempt 2")).toBeInTheDocument();
  });

  it("opens a task's job in the Jobs slide-over", async () => {
    const workflow = seedPipeline();
    const job = seedJob({ status: "succeeded", attempt: 1 });
    const run = seedWorkflowRun(workflow, {}, { extract: { job_id: job.id } });
    const { user } = renderWithProviders(<RunDetail workflowId={workflow.id} runId={run.run_id} />, { url: url(workflow.id, run.run_id) });
    await user.click(await screen.findByRole("button", { name: "Open the job of extract" }));
    expect(currentUrl().searchParams.get("job")).toBe(job.id);
    expect(await screen.findByRole("dialog", { name: `SQL run ${job.id.slice(0, 8)}` })).toBeInTheDocument();
  });

  // covers("AC-WF-03")
  it("lets CAN_MANAGE_RUN cancel an active run, and CAN_VIEW only look", async () => {
    caller.principal = "bob";
    const workflow = seedPipeline();
    grantWorkflow(workflow.id, "bob", "CAN_MANAGE_RUN");
    const run = seedWorkflowRun(workflow, { state: "running", ended_at: null }, { clean: { state: "running", ended_at: null }, report: { state: "queued" }, publish: { state: "queued" } });
    const first = renderWithProviders(<RunDetail workflowId={workflow.id} runId={run.run_id} />, { url: url(workflow.id, run.run_id), principal: "bob" });

    await first.user.click(await screen.findByRole("button", { name: "Cancel run" }));
    const dialog = await screen.findByRole("dialog", { name: "Cancel this run?" });
    await first.user.click(within(dialog).getByRole("button", { name: "Cancel run" }));
    expect(await screen.findByText("Run cancelled.")).toBeInTheDocument();
    expect(workflowStore().runs[0]!.state).toBe("cancelled");
    expect(workflowStore().runs[0]!.tasks?.map((t) => t.state)).toEqual(["succeeded", "cancelled", "cancelled", "cancelled"]);
    expect(await screen.findByRole("button", { name: "Repair run" })).toBeInTheDocument();
    first.unmount();

    const viewerFlow = seedWorkflow({ name: "viewer-flow" });
    grantWorkflow(viewerFlow.id, "bob", "CAN_VIEW");
    const viewed = seedWorkflowRun(viewerFlow, { state: "running", ended_at: null });
    renderWithProviders(<RunDetail workflowId={viewerFlow.id} runId={viewed.run_id} />, { url: url(viewerFlow.id, viewed.run_id), principal: "bob" });
    expect(await screen.findByRole("group", { name: "Run graph" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Cancel run" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Run now" })).not.toBeInTheDocument();
  });

  it("runs now with typed parameter overrides", async () => {
    const workflow = seedWorkflow({ name: "params", parameters: [{ name: "limit", type: "long", default: "10" }] });
    const run = seedWorkflowRun(workflow);
    const { user } = renderWithProviders(<RunDetail workflowId={workflow.id} runId={run.run_id} />, { url: url(workflow.id, run.run_id) });
    await user.click(await screen.findByRole("button", { name: "Run now" }));
    const dialog = await screen.findByRole("dialog", { name: "Run params now" });
    await user.type(within(dialog).getByLabelText("limit (long)"), "1.5");
    expect(within(dialog).getByText("A whole number.")).toBeInTheDocument();
    expect(within(dialog).getByRole("button", { name: "Run now" })).toBeDisabled();
    await user.clear(within(dialog).getByLabelText("limit (long)"));
    await user.type(within(dialog).getByLabelText("limit (long)"), "25");
    await user.click(within(dialog).getByRole("button", { name: "Run now" }));
    expect(await screen.findByText("Run started.")).toBeInTheDocument();
    const started = workflowStore().runs.at(-1)!;
    expect(started.parameters).toEqual({ limit: "25" });
    expect(currentUrl().pathname).toBe(url(workflow.id, started.run_id));
  });
});
