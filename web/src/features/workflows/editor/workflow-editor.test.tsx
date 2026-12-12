import { screen, within } from "@testing-library/react";
import { seedCatalog } from "@/test/msw/fake-db";
import { fakeWorkflowComputeHandlers, seedWorkflow, seedWorkflowCompute, workflowStore } from "@/test/msw/fake-workflows";
import { server } from "@/test/msw/server";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import { caller } from "@/test/msw/fake-metastore";
import { grantWorkflow } from "@/test/msw/fake-workflows";
import { WorkflowEditor } from "./workflow-editor";

async function addTask(user: ReturnType<typeof renderWithProviders>["user"], key: string, options: { sql: string; dependsOn?: string[] }) {
  await user.click(screen.getByRole("button", { name: "Add task" }));
  const panel = await screen.findByRole("dialog", { name: "New task" });
  await user.clear(within(panel).getByLabelText("Key"));
  await user.type(within(panel).getByLabelText("Key"), key);
  for (const dep of options.dependsOn ?? []) await user.click(within(panel).getByRole("checkbox", { name: dep }));
  await user.type(within(panel).getByLabelText("SQL"), options.sql);
  await user.click(within(panel).getByRole("button", { name: "Add task" }));
}

describe("WorkflowEditor", () => {
  beforeEach(() => {
    server.use(...fakeWorkflowComputeHandlers);
  });

  it("builds a DAG, refuses a cycle inline, previews a schedule and creates the workflow", async () => {
    seedCatalog("lake");
    const pool = seedWorkflowCompute("etl-pool");
    const { user } = renderWithProviders(<WorkflowEditor id={null} />, { url: "/w/default/workflows/new" });

    await user.type(screen.getByLabelText("Name"), "nightly");
    await addTask(user, "extract", { sql: "SELECT 1" });
    await addTask(user, "load", { sql: "INSERT INTO t SELECT :day", dependsOn: ["extract"] });
    const graph = screen.getByRole("group", { name: "Task graph" });
    expect(within(graph).getByRole("button", { name: /^extract/ })).toBeInTheDocument();
    expect(within(graph).getByRole("button", { name: /^load/ })).toBeInTheDocument();

    // extract -> load -> extract is refused while the task is edited.
    await user.click(screen.getByRole("button", { name: "Edit task extract" }));
    const panel = await screen.findByRole("dialog", { name: "Task extract" });
    await user.click(within(panel).getByRole("checkbox", { name: "load" }));
    expect(within(panel).getByRole("alert")).toHaveTextContent("This creates a cycle: extract -> load -> extract.");
    await user.click(within(panel).getByRole("button", { name: "Apply" }));
    expect(screen.getByRole("dialog", { name: "Task extract" })).toBeInTheDocument();
    await user.click(within(panel).getByRole("checkbox", { name: "load" }));
    await user.click(within(panel).getByRole("combobox", { name: "Compute" }));
    await user.click(await screen.findByRole("option", { name: /etl-pool/ }));
    await user.click(within(panel).getByRole("button", { name: "Apply" }));

    await user.click(screen.getByRole("radio", { name: "Schedule" }));
    expect(screen.getByText("At 06:00, every day (UTC)")).toBeInTheDocument();
    await user.clear(screen.getByLabelText("Cron expression"));
    await user.type(screen.getByLabelText("Cron expression"), "30 9 * * 1-5");
    expect(screen.getByText("At 09:30, on weekdays (UTC)")).toBeInTheDocument();
    await user.clear(screen.getByLabelText("Timezone"));
    await user.type(screen.getByLabelText("Timezone"), "Asia/Ho_Chi_Minh");
    expect(screen.getByText("At 09:30, on weekdays (Asia/Ho_Chi_Minh)")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Add parameter" }));
    await user.type(screen.getByLabelText("Name of parameter 1"), "day");

    await user.click(screen.getByRole("button", { name: "Create workflow" }));
    expect(await screen.findByText("Created nightly.")).toBeInTheDocument();
    const created = workflowStore().workflows[0]!;
    expect(currentUrl().pathname).toBe(`/w/default/workflows/${created.id}`);
    expect(workflowStore().writes[0]?.body).toMatchObject({
      name: "nightly",
      trigger: { kind: "cron", cron: "30 9 * * 1-5", timezone: "Asia/Ho_Chi_Minh" },
      parameters: [{ name: "day", type: "string", default: null }],
      tasks: [
        { key: "extract", kind: "sql", sql: "SELECT 1", depends_on: [], compute_id: pool.id },
        { key: "load", kind: "sql", depends_on: ["extract"], compute_id: null },
      ],
    });
    expect(created.owner).toBe("ann");
  });

  it("does not save a draft with problems", async () => {
    const { user } = renderWithProviders(<WorkflowEditor id={null} />, { url: "/w/default/workflows/new" });
    await user.click(screen.getByRole("button", { name: "Create workflow" }));
    expect(screen.getByText("Fix the problems marked below to save.")).toBeInTheDocument();
    expect(screen.getByText("Name the workflow.")).toBeInTheDocument();
    expect(screen.getByText("Add at least one task.")).toBeInTheDocument();
    expect(workflowStore().writes).toEqual([]);
  });

  // covers("AC-WF-03")
  it("lets CAN_MANAGE edit tasks but not run-as, and refuses CAN_MANAGE_RUN", async () => {
    caller.principal = "bob";
    const managed = seedWorkflow({ name: "managed" });
    const runOnly = seedWorkflow({ name: "run-only" });
    grantWorkflow(managed.id, "bob", "CAN_MANAGE");
    grantWorkflow(runOnly.id, "bob", "CAN_MANAGE_RUN");

    const first = renderWithProviders(<WorkflowEditor id={managed.id} />, { url: `/w/default/workflows/${managed.id}/edit`, principal: "bob" });
    expect(await screen.findByRole("heading", { name: "Edit managed" })).toBeInTheDocument();
    expect(screen.getByLabelText("Run as")).toBeDisabled();
    expect(screen.getByText("Only the owner may change the run-as principal.")).toBeInTheDocument();
    await first.user.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByText("Saved managed.")).toBeInTheDocument();
    expect(workflowStore().writes[0]?.body).not.toHaveProperty("run_as");
    first.unmount();

    renderWithProviders(<WorkflowEditor id={runOnly.id} />, { url: `/w/default/workflows/${runOnly.id}/edit`, principal: "bob" });
    expect(await screen.findByText(/needs CAN_MANAGE on this workflow/)).toBeInTheDocument();
  });
});
