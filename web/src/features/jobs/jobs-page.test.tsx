import { screen, within } from "@testing-library/react";
import { db, seedCatalog, seedJob, TEST_WORKSPACE } from "@/test/msw/fake-db";
import { caller } from "@/test/msw/fake-metastore";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import { JobsPage } from "./jobs-page";
import { RUNS_PAGE_SIZE } from "./queries";

const URL = "/w/default/jobs";

/** ann administers the workspace; bob is a plain member. */
function bobIsAMember() {
  db.current.members[TEST_WORKSPACE.id] = [
    { principal: "ann", roles: ["WORKSPACE_ADMIN"] },
    { principal: "bob", roles: ["MEMBER"] },
  ];
}

describe("JobsPage", () => {
  it("submits a SQL job that runs as the caller and lists it as pending", async () => {
    seedCatalog("sales");
    const { user } = renderWithProviders(<JobsPage />, { url: URL });
    expect(await screen.findByText("No runs yet")).toBeInTheDocument();
    await user.click(screen.getAllByRole("button", { name: "Submit SQL job" })[0]!);
    const dialog = screen.getByRole("dialog", { name: "Submit SQL job" });
    expect(dialog).toHaveTextContent("Runs as you (ann)");
    await user.click(within(dialog).getByRole("button", { name: "Submit" }));
    expect(within(dialog).getByText("Pick the catalog the SQL works in.")).toBeInTheDocument();
    await user.click(within(dialog).getByRole("combobox", { name: "Catalog" }));
    await user.click(await screen.findByRole("option", { name: "sales" }));
    await user.type(within(dialog).getByLabelText("SQL"), "CREATE TABLE lake.s.t AS SELECT 1 AS id");
    await user.click(within(dialog).getByRole("button", { name: "Submit" }));
    expect(await screen.findByText("Job queued.")).toBeInTheDocument();
    const row = await screen.findByRole("row", { name: /SQL/ });
    expect(within(row).getByText("Pending")).toBeInTheDocument();
    expect(within(row).getByText("CREATE TABLE lake.s.t AS SELECT 1 AS id")).toBeInTheDocument();
    expect(db.current.jobs[0]!.run_as).toBe("ann");
  });

  it("filters runs by state through the URL and the API", async () => {
    seedJob({ status: "failed", error: "boom", attempt: 3, finished_at: 5 });
    seedJob({ status: "succeeded", attempt: 1, finished_at: 9 });
    const { user } = renderWithProviders(<JobsPage />, { url: URL });
    await screen.findByRole("row", { name: /Succeeded/ });
    expect(screen.getAllByRole("row")).toHaveLength(3);
    await user.click(screen.getByRole("button", { name: /Failed/ }));
    expect(currentUrl().searchParams.get("state")).toBe("failed");
    expect(screen.getAllByRole("row")).toHaveLength(2);
    expect(screen.getByRole("row", { name: /Failed/ })).toBeInTheDocument();
  });

  it("lists only the runs the caller can view, with the SQL from the payload", async () => {
    bobIsAMember();
    caller.principal = "bob";
    const shared = seedJob({ payload: { catalog: "sales", sql: "SELECT 42" } });
    db.current.jobAcls[shared.id]!.push({ principal: "bob", privileges: ["CAN_VIEW"] });
    seedJob({ payload: { catalog: "sales", sql: "SELECT 'hidden'" } });
    renderWithProviders(<JobsPage />, { url: URL, principal: "bob" });
    const row = await screen.findByRole("row", { name: /SELECT 42/ });
    expect(within(row).getByText("Pending")).toBeInTheDocument();
    expect(screen.getAllByRole("row")).toHaveLength(2);
    expect(screen.queryByText("SELECT 'hidden'")).not.toBeInTheDocument();
  });

  it("pages older runs with the page token in the URL", async () => {
    for (let i = 0; i <= RUNS_PAGE_SIZE; i += 1) seedJob({ created_at: Date.UTC(2026, 11, 1) + i * 1000, payload: { sql: `SELECT ${i}` } });
    const { user } = renderWithProviders(<JobsPage />, { url: URL });
    await screen.findByRole("row", { name: new RegExp(`SELECT ${RUNS_PAGE_SIZE}\\b`) });
    expect(screen.queryByRole("row", { name: /SELECT 0\b/ })).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Older" }));
    expect(currentUrl().searchParams.get("cursor")).toBe(String(RUNS_PAGE_SIZE));
    expect(await screen.findByRole("row", { name: /SELECT 0\b/ })).toBeInTheDocument();
    expect(screen.getAllByRole("row")).toHaveLength(2);
    expect(screen.getByRole("button", { name: "Older" })).toBeDisabled();
    await user.click(screen.getByRole("button", { name: "Newest" }));
    expect(currentUrl().searchParams.get("cursor")).toBeNull();
  });

  it("opens a run in a slide-over and cancels it after confirmation", async () => {
    const job = seedJob({ status: "running", attempt: 1, claimed_by: "agent-1", payload: { catalog: "sales", sql: "SELECT 1" } });
    const { user } = renderWithProviders(<JobsPage />, { url: URL });
    await user.click(await screen.findByRole("row", { name: /Running/ }));
    expect(currentUrl().searchParams.get("run")).toBe(job.id);
    const panel = await screen.findByRole("dialog", { name: /SQL run/ });
    const timeline = within(panel).getByRole("list", { name: "State timeline" });
    expect(within(timeline).getByText("Attempt 1 of 3 on agent-1.")).toBeInTheDocument();
    expect(within(panel).getByText("In catalog sales (attached as lake).")).toBeInTheDocument();
    await user.click(within(panel).getByRole("button", { name: "Cancel run" }));
    const confirm = screen.getByRole("dialog", { name: "Cancel this run?" });
    await user.click(within(confirm).getByRole("button", { name: "Cancel run" }));
    expect(await screen.findByText("Run cancelled.")).toBeInTheDocument();
    expect(db.current.jobs[0]!.status).toBe("cancelled");
    expect(within(panel).queryByRole("button", { name: "Cancel run" })).not.toBeInTheDocument();
  });

  it("grants a job level from the permissions tab", async () => {
    const job = seedJob({ status: "succeeded", attempt: 1, finished_at: 9 });
    const { user } = renderWithProviders(<JobsPage />, { url: `${URL}?run=${job.id}&runtab=permissions` });
    const panel = await screen.findByRole("dialog", { name: /SQL run/ });
    expect(await within(panel).findByText("IS_OWNER")).toBeInTheDocument();
    await user.click(within(panel).getByRole("button", { name: "Grant" }));
    const grant = screen.getByRole("dialog", { name: "Grant access" });
    await user.type(within(grant).getByLabelText("Principal"), "bob");
    await user.click(within(grant).getByRole("button", { name: "Grant" }));
    expect(await screen.findByText("Privileges updated.")).toBeInTheDocument();
    expect(db.current.jobAcls[job.id]).toContainEqual({ principal: "bob", privileges: ["CAN_VIEW"] });
  });

  it("hides cancel and the Permissions tab from a CAN_VIEW holder", async () => {
    bobIsAMember();
    caller.principal = "bob";
    const job = seedJob({ status: "pending" });
    db.current.jobAcls[job.id]!.push({ principal: "bob", privileges: ["CAN_VIEW"] });
    renderWithProviders(<JobsPage />, { url: `${URL}?run=${job.id}&runtab=permissions`, principal: "bob" });
    const panel = await screen.findByRole("dialog", { name: /SQL run/ });
    expect(await within(panel).findByText(/Cancelling needs CAN_MANAGE_RUN/)).toBeInTheDocument();
    expect(within(panel).queryByRole("button", { name: "Cancel run" })).not.toBeInTheDocument();
    expect(within(panel).queryByRole("tab", { name: "Permissions" })).not.toBeInTheDocument();
    expect(db.current.requests.some((r) => r.path.endsWith("/permissions"))).toBe(false);
  });

  it("lets a CAN_MANAGE_RUN holder cancel but not manage the ACL", async () => {
    bobIsAMember();
    caller.principal = "bob";
    const job = seedJob({ status: "running", attempt: 1 });
    db.current.jobAcls[job.id]!.push({ principal: "bob", privileges: ["CAN_MANAGE_RUN"] });
    renderWithProviders(<JobsPage />, { url: `${URL}?run=${job.id}`, principal: "bob" });
    const panel = await screen.findByRole("dialog", { name: /SQL run/ });
    expect(await within(panel).findByRole("button", { name: "Cancel run" })).toBeInTheDocument();
    expect(within(panel).queryByRole("tab", { name: "Permissions" })).not.toBeInTheDocument();
  });

  it("gives a workspace admin cancel and the ACL on a run someone else owns", async () => {
    const job = seedJob({ status: "pending", owner: "carl" });
    renderWithProviders(<JobsPage />, { url: `${URL}?run=${job.id}` });
    const panel = await screen.findByRole("dialog", { name: /SQL run/ });
    expect(await within(panel).findByRole("button", { name: "Cancel run" })).toBeInTheDocument();
    expect(within(panel).getByRole("tab", { name: "Permissions" })).toBeInTheDocument();
  });

  it("counts the latest runs per state and narrows the page by kind and run-as", async () => {
    seedJob({ status: "failed", error: "boom\ntrace", attempt: 3, finished_at: 5 });
    seedJob({ status: "succeeded", attempt: 1, finished_at: 9, kind: "serve_copy", owner: "carl", payload: { target_table: "m1" } });
    const { user } = renderWithProviders(<JobsPage />, { url: URL });
    const tiles = await screen.findByRole("group", { name: "Runs by state" });
    expect(await within(tiles).findByRole("button", { name: /Failed\s*1/ })).toBeInTheDocument();
    expect(within(tiles).getByRole("button", { name: /All runs\s*2/ })).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByText("boom")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /Mart copy/ }));
    expect(currentUrl().searchParams.get("kind")).toBe("serve_copy");
    expect(screen.getAllByRole("row")).toHaveLength(2);
    await user.click(screen.getByRole("button", { name: "Run as me" }));
    expect(currentUrl().searchParams.get("mine")).toBe("1");
    expect(await screen.findByText("No matches")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Clear filters" }));
    expect(currentUrl().searchParams.get("kind")).toBeNull();
    expect(screen.getAllByRole("row")).toHaveLength(3);
  });

  it("opens the submit dialog with the n key", async () => {
    const { user } = renderWithProviders(<JobsPage />, { url: URL });
    await screen.findByText("No runs yet");
    await user.keyboard("n");
    expect(screen.getByRole("dialog", { name: "Submit SQL job" })).toBeInTheDocument();
  });
});
