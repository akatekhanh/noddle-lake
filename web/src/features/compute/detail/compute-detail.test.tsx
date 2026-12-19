import { screen, within } from "@testing-library/react";
import { db, seedCatalog } from "@/test/msw/fake-db";
import { computeState, seedCompute } from "@/test/msw/fake-compute";
import { caller } from "@/test/msw/fake-metastore";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import { ComputeDetail } from "./compute-detail";

function render(id: string, tab?: string, principal = "ann") {
  const url = `/w/default/compute/${id}${tab ? `?tab=${tab}` : ""}`;
  return renderWithProviders(<ComputeDetail id={id} />, { url, params: { workspace: "default", id }, principal });
}

/** The stat tile around a label. */
function tile(label: string): HTMLElement {
  return screen.getByText(label).closest<HTMLElement>(".rounded-lg")!;
}

describe("ComputeDetail", () => {
  it("shows the configuration and saves a resize for CAN_MANAGE", async () => {
    const pool = seedCompute({ name: "etl", size: "Small", max_workers: 2, state: "running" });
    const { user } = render(pool.id);
    expect(await screen.findByRole("heading", { name: "etl" })).toBeInTheDocument();
    expect(screen.getByText("Small (8 threads, 16 GB)")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Stop etl" })).toBeInTheDocument();

    await user.click(screen.getByRole("combobox", { name: "Size" }));
    await user.click(await screen.findByRole("option", { name: "Large - 32 threads, 64 GB" }));
    await user.clear(screen.getByLabelText("Max workers"));
    await user.type(screen.getByLabelText("Max workers"), "4");
    await user.click(screen.getByRole("button", { name: "Save changes" }));
    expect(await screen.findByText("etl updated.")).toBeInTheDocument();
    expect(pool).toMatchObject({ size: "Large", max_workers: 4 });
  });

  it("disables settings, start/stop and delete for a CAN_USE holder, naming the privilege", async () => {
    const pool = seedCompute({ name: "shared", owner: "bob", state: "running" });
    computeState().acls[pool.id]!.push({ principal: "ann", privileges: ["CAN_USE"] });
    render(pool.id);
    expect(await screen.findByText(/Renaming and resizing need CAN_MANAGE/)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Stop shared" })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Stop" })).toHaveAccessibleDescription("Starting and stopping need CAN_MANAGE on this compute.");
    expect(screen.getByRole("button", { name: "Delete" })).toBeDisabled();
  });

  it("shows an attached compute's connection settings and rotates its secret once", async () => {
    seedCatalog("lake");
    const spark = seedCompute({ name: "ext", engine: "spark", kind: "job_pool", run_mode: "attached", state: "running" });
    const { user } = render(spark.id, "connection");
    const card = await screen.findByRole("region", { name: "Spark configuration" });
    expect(card).toHaveTextContent("spark.sql.catalog.lake.type");
    expect(card).toHaveTextContent("<client-secret>");
    expect(screen.getByRole("region", { name: "spark-submit flags" })).toHaveTextContent("--conf spark.sql.catalog.lake.uri=");
    expect(screen.getByText("compute-ext", { selector: "span" })).toBeInTheDocument();
    expect(screen.getByText("lake", { selector: "span" })).toBeInTheDocument();
    expect(screen.queryByText(/secret-/)).not.toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Rotate secret" }));
    const confirm = screen.getByRole("dialog", { name: "Rotate secret" });
    expect(confirm).toHaveTextContent("stops working immediately");
    await user.click(within(confirm).getByRole("button", { name: "Rotate secret" }));
    const shown = await screen.findByRole("dialog", { name: "New secret" });
    const issued = computeState().secrets[spark.id]![0]!;
    expect(within(shown).getByText(issued)).toBeInTheDocument();
    await user.click(within(shown).getByRole("button", { name: "Done" }));
    expect(screen.queryByText(issued)).not.toBeInTheDocument();
  });

  it("renders a Trino catalog properties file and no Connection tab for managed computes", async () => {
    const trino = seedCompute({ name: "bi", engine: "trino", kind: "sql_warehouse", run_mode: "attached" });
    const first = render(trino.id, "connection");
    expect(await screen.findByRole("region", { name: "Trino catalog properties" })).toHaveTextContent("connector.name=iceberg");
    first.unmount();

    const duck = seedCompute({ name: "duck" });
    render(duck.id, "connection");
    expect(await screen.findByRole("heading", { name: "duck" })).toBeInTheDocument();
    expect(screen.queryByRole("tab", { name: "Connection" })).not.toBeInTheDocument();
  });

  it("explains that the connection needs CAN_MANAGE", async () => {
    const spark = seedCompute({ name: "ext", engine: "spark", run_mode: "attached", owner: "bob" });
    computeState().acls[spark.id]!.push({ principal: "ann", privileges: ["CAN_MONITOR"] });
    render(spark.id, "connection");
    expect(await screen.findByText(/You don.t have CAN_MANAGE on this compute/)).toBeInTheDocument();
  });

  it("grants and revokes compute ACL levels; IS_OWNER is never grantable", async () => {
    const pool = seedCompute({ name: "etl" });
    const { user } = render(pool.id, "permissions");
    const table = await screen.findByRole("table", { name: "Permissions on compute etl" });
    expect(within(table).getByText("IS_OWNER")).toBeInTheDocument();
    expect(screen.getByText(/CAN_USE < CAN_MONITOR < CAN_MANAGE < IS_OWNER/)).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Grant" }));
    const dialog = screen.getByRole("dialog", { name: "Grant access" });
    await user.type(within(dialog).getByLabelText("Principal"), "analysts");
    await user.click(within(dialog).getByRole("combobox", { name: "Level" }));
    expect(screen.getAllByRole("option").map((o) => o.textContent)).toEqual(["CAN_USE", "CAN_MONITOR", "CAN_MANAGE"]);
    await user.click(screen.getByRole("option", { name: "CAN_MONITOR" }));
    await user.click(within(dialog).getByRole("button", { name: "Grant" }));
    expect(await within(table).findByText("analysts")).toBeInTheDocument();
    expect(computeState().acls[pool.id]).toContainEqual({ principal: "analysts", privileges: ["CAN_MONITOR"] });

    await user.click(screen.getByRole("button", { name: "Revoke CAN_MONITOR from analysts" }));
    await user.click(within(screen.getByRole("dialog", { name: "Revoke access" })).getByRole("button", { name: "Revoke" }));
    await vi.waitFor(() => expect(computeState().acls[pool.id]!.some((a) => a.principal === "analysts")).toBe(false));
  });

  it("shows a no-permission state on Permissions without CAN_MANAGE", async () => {
    const pool = seedCompute({ name: "shared", owner: "bob" });
    computeState().acls[pool.id]!.push({ principal: "ann", privileges: ["CAN_USE"] });
    render(pool.id, "permissions");
    expect(await screen.findByText(/needs CAN_MANAGE on it/)).toBeInTheDocument();
  });

  it("mounts the compute health panel: state, jobs, failures and agent heartbeats", async () => {
    const pool = seedCompute({ name: "etl", state: "error", state_message: "worker exited", running_jobs: 1, queued_jobs: 3 });
    render(pool.id, "health");
    const agents = await screen.findByRole("list", { name: "Agents" });
    expect(within(agents).getByText("agent-1")).toBeInTheDocument();
    expect(tile("Failures")).toHaveTextContent("1");
    expect(tile("Running jobs")).toHaveTextContent("3 queued");
    expect(screen.getByRole("region", { name: "State over time" })).toBeInTheDocument();
  });

  it("explains that health needs CAN_MONITOR", async () => {
    const pool = seedCompute({ name: "shared", owner: "bob" });
    computeState().acls[pool.id]!.push({ principal: "ann", privileges: ["CAN_USE"] });
    render(pool.id, "health");
    expect(await screen.findByText("You need CAN_MONITOR on shared to see its health.")).toBeInTheDocument();
  });

  it("acts on Compute.caller_level: a workspace admin who does not own it manages but cannot delete", async () => {
    db.current.accountAdmins.push("ann");
    const pool = seedCompute({ name: "team", owner: "bob", state: "running" });
    render(pool.id);
    expect(await screen.findByRole("button", { name: "Stop team" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Save changes" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Delete" })).toHaveAccessibleDescription("Only the owner of this compute can delete it.");
  });

  it("deletes the compute for its owner after confirmation", async () => {
    const pool = seedCompute({ name: "old" });
    caller.principal = "ann";
    const { user } = render(pool.id);
    await user.click(await screen.findByRole("button", { name: "Delete" }));
    const dialog = screen.getByRole("dialog", { name: "Delete compute" });
    await user.click(within(dialog).getByRole("button", { name: "Delete compute" }));
    expect(await screen.findByText("Compute old deleted.")).toBeInTheDocument();
    expect(computeState().computes).toHaveLength(0);
    expect(currentUrl().pathname).toBe("/w/default/compute");
  });

  it("says when the compute does not exist", async () => {
    render("00000000-0000-4000-8000-00000000dead");
    expect(await screen.findByText("No such compute")).toBeInTheDocument();
  });
});
