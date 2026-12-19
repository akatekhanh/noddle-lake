import { screen, within } from "@testing-library/react";
import { caller } from "@/test/msw/fake-metastore";
import { grantWorkflow, seedWorkflow, seedWorkflowRun, workflowStore } from "@/test/msw/fake-workflows";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import { DEFAULT_TASK } from "../editor/draft";
import { makeTrigger } from "../model";
import { WorkflowDetail } from "./workflow-detail";

const task = (key: string, depends_on: string[] = []) => ({ ...DEFAULT_TASK, key, sql: "SELECT 1", depends_on });

describe("WorkflowDetail", () => {
  it("shows the run matrix, the DAG with a task slide-over, settings and permissions", async () => {
    const workflow = seedWorkflow({
      name: "pipeline",
      tasks: [task("extract"), task("load", ["extract"])],
      trigger: makeTrigger("table_update", { tables: ["lake.sales.orders"], min_interval_seconds: 300 }),
    });
    seedWorkflowRun(workflow, { state: "succeeded" });
    seedWorkflowRun(workflow, { state: "failed" }, { load: { state: "failed", error: "boom" } });
    const { user } = renderWithProviders(<WorkflowDetail id={workflow.id} />, { url: `/w/default/workflows/${workflow.id}` });

    expect(await screen.findByRole("heading", { name: "pipeline" })).toBeInTheDocument();
    expect(screen.getByText("When lake.sales.orders changes")).toBeInTheDocument();
    const matrix = await screen.findByRole("table", { name: "Run matrix" });
    expect(within(matrix).getAllByRole("link", { name: /^load in run .*: Failed/ })).toHaveLength(1);
    expect(within(matrix).getAllByRole("link", { name: /^extract in run .*: Succeeded/ })).toHaveLength(2);

    await user.click(screen.getByRole("tab", { name: "Tasks" }));
    await user.click(within(screen.getByRole("group", { name: "Task graph" })).getByRole("button", { name: /^load/ }));
    const panel = await screen.findByRole("dialog", { name: "Task load" });
    expect(within(panel).getByText("extract")).toBeInTheDocument();
    expect(currentUrl().searchParams.get("task")).toBe("load");

    await user.keyboard("{Escape}");
    await user.click(screen.getByRole("tab", { name: "Settings" }));
    expect(await screen.findByText("Runs at most once every 5 minutes, after a new snapshot of a watched table.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Delete workflow" })).toBeInTheDocument();

    await user.click(screen.getByRole("tab", { name: "Permissions" }));
    const acl = await screen.findByRole("table", { name: "Permissions on workflow pipeline" });
    expect(within(acl).getByText("IS_OWNER")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Grant" }));
    const dialog = await screen.findByRole("dialog", { name: "Grant access" });
    await user.type(within(dialog).getByLabelText("Principal"), "bob");
    await user.click(within(dialog).getByRole("button", { name: "Grant" }));
    expect(await within(acl).findByText("bob")).toBeInTheDocument();
    expect(workflowStore().acls[workflow.id]).toContainEqual({ principal: "bob", privileges: ["CAN_VIEW"] });
  });

  // covers("AC-WF-03")
  it("hides edit, pause, delete and permissions from CAN_MANAGE_RUN", async () => {
    caller.principal = "bob";
    const workflow = seedWorkflow({ name: "pipeline", trigger: makeTrigger("cron", { cron: "0 6 * * *" }) });
    grantWorkflow(workflow.id, "bob", "CAN_MANAGE_RUN");
    const { user } = renderWithProviders(<WorkflowDetail id={workflow.id} />, { url: `/w/default/workflows/${workflow.id}`, principal: "bob" });
    expect(await screen.findByRole("button", { name: "Run now" })).toBeInTheDocument();
    expect(screen.queryByRole("link", { name: "Edit" })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Edit" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Pause" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Pause" })).toHaveAccessibleDescription("Pausing the trigger needs CAN_MANAGE on this workflow.");
    expect(screen.queryByRole("tab", { name: "Permissions" })).not.toBeInTheDocument();
    expect(await screen.findByText("No runs yet")).toBeInTheDocument();
    await user.click(screen.getByRole("tab", { name: "Settings" }));
    expect(screen.queryByRole("button", { name: "Delete workflow" })).not.toBeInTheDocument();
  });

  it("deletes the workflow for its owner after a confirmation", async () => {
    const workflow = seedWorkflow({ name: "old" });
    const { user } = renderWithProviders(<WorkflowDetail id={workflow.id} />, { url: `/w/default/workflows/${workflow.id}?tab=settings` });
    await user.click(await screen.findByRole("button", { name: "Delete workflow" }));
    const dialog = await screen.findByRole("dialog", { name: "Delete old?" });
    await user.click(within(dialog).getByRole("button", { name: "Delete workflow" }));
    expect(await screen.findByText("Deleted old.")).toBeInTheDocument();
    expect(currentUrl().pathname).toBe("/w/default/workflows");
    expect(workflowStore().workflows).toEqual([]);
  });
});
