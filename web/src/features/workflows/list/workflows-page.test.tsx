import { screen, within } from "@testing-library/react";
import { caller } from "@/test/msw/fake-metastore";
import { grantWorkflow, seedWorkflow, seedWorkflowRun, workflowStore } from "@/test/msw/fake-workflows";
import { renderWithProviders } from "@/test/render";
import { makeTrigger } from "../model";
import { WorkflowsPage } from "./workflows-page";

const URL = "/w/default/workflows";

describe("WorkflowsPage", () => {
  it("lists workflows with trigger, last run and owner, and starts a run", async () => {
    const nightly = seedWorkflow({ name: "nightly", trigger: makeTrigger("cron", { cron: "0 6 * * *" }), next_run_at: Date.UTC(2026, 11, 8, 6) });
    seedWorkflowRun(nightly, { state: "failed" });
    seedWorkflow({ name: "adhoc", run_as: "etl-bot" });
    const { user } = renderWithProviders(<WorkflowsPage />, { url: URL });

    const row = await screen.findByRole("row", { name: /nightly/ });
    expect(within(row).getByText("Schedule")).toBeInTheDocument();
    expect(within(row).getByText(/^Next run/)).toBeInTheDocument();
    expect(within(row).getByText("Failed")).toBeInTheDocument();
    const adhoc = screen.getByRole("row", { name: /adhoc/ });
    expect(within(adhoc).getByText("Never run")).toBeInTheDocument();
    expect(within(adhoc).getByText("etl-bot")).toBeInTheDocument();
    expect(within(adhoc).queryByRole("button", { name: /Pause/ })).not.toBeInTheDocument();

    await user.click(within(row).getByRole("button", { name: "Run nightly now" }));
    const dialog = await screen.findByRole("dialog", { name: "Run nightly now" });
    expect(within(dialog).getByText("This workflow has no parameters.")).toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: "Run now" }));
    expect(await screen.findByText("Run started.")).toBeInTheDocument();
    expect(workflowStore().runs.filter((r) => r.workflow_id === nightly.id)).toHaveLength(2);
  });

  it("pauses and resumes a scheduled workflow", async () => {
    const nightly = seedWorkflow({ name: "nightly", trigger: makeTrigger("cron", { cron: "0 6 * * *" }) });
    const { user } = renderWithProviders(<WorkflowsPage />, { url: URL });
    await user.click(await screen.findByRole("button", { name: "Pause nightly" }));
    expect(await screen.findByText("Paused nightly.")).toBeInTheDocument();
    expect(workflowStore().workflows.find((w) => w.id === nightly.id)?.paused).toBe(true);
    expect(await screen.findByRole("button", { name: "Resume nightly" })).toBeInTheDocument();
  });

  // covers("AC-WF-03")
  it("shows Run now from CAN_MANAGE_RUN and pause only from CAN_MANAGE", async () => {
    caller.principal = "bob";
    const runner = seedWorkflow({ name: "runner", trigger: makeTrigger("cron", { cron: "0 6 * * *" }) });
    const viewer = seedWorkflow({ name: "viewer", trigger: makeTrigger("cron", { cron: "0 6 * * *" }) });
    const hidden = seedWorkflow({ name: "hidden" });
    grantWorkflow(runner.id, "bob", "CAN_MANAGE_RUN");
    grantWorkflow(viewer.id, "bob", "CAN_VIEW");
    void hidden;
    renderWithProviders(<WorkflowsPage />, { url: URL, principal: "bob" });

    const runnerRow = await screen.findByRole("row", { name: /runner/ });
    expect(within(runnerRow).getByRole("button", { name: "Run runner now" })).toBeInTheDocument();
    expect(within(runnerRow).queryByRole("button", { name: "Pause runner" })).not.toBeInTheDocument();
    const viewerRow = screen.getByRole("row", { name: /viewer/ });
    expect(within(viewerRow).queryByRole("button", { name: /Run|Pause/ })).not.toBeInTheDocument();
    expect(screen.queryByRole("row", { name: /hidden/ })).not.toBeInTheDocument();
  });

  it("says so when there are no workflows", async () => {
    renderWithProviders(<WorkflowsPage />, { url: URL });
    expect(await screen.findByText("No workflows yet")).toBeInTheDocument();
  });

  it("counts workflows by health, filters by tile and trigger, and strips recent runs", async () => {
    const nightly = seedWorkflow({ name: "nightly", trigger: makeTrigger("cron", { cron: "0 6 * * *" }) });
    seedWorkflowRun(nightly, { state: "succeeded" });
    seedWorkflowRun(nightly, { state: "failed" });
    seedWorkflow({ name: "adhoc" });
    const { user } = renderWithProviders(<WorkflowsPage />, { url: URL });
    const tiles = await screen.findByRole("group", { name: "Workflows by health" });
    expect(await within(tiles).findByRole("button", { name: /Never run\s*1/ })).toBeInTheDocument();
    const row = screen.getByRole("row", { name: /nightly/ });
    expect(await within(row).findByRole("img", { name: /Last 2 runs: .*1 failed/ })).toBeInTheDocument();
    await user.click(within(tiles).getByRole("button", { name: /Never run/ }));
    expect(screen.queryByRole("row", { name: /nightly/ })).not.toBeInTheDocument();
    expect(screen.getByRole("row", { name: /adhoc/ })).toBeInTheDocument();
    await user.click(within(tiles).getByRole("button", { name: /Never run/ }));
    await user.click(within(screen.getByRole("group", { name: "Trigger" })).getByRole("button", { name: /^Schedule/ }));
    expect(screen.getByRole("row", { name: /nightly/ })).toBeInTheDocument();
    expect(screen.queryByRole("row", { name: /adhoc/ })).not.toBeInTheDocument();
  });
});
