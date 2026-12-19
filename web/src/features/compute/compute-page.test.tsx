import { screen, within } from "@testing-library/react";
import { computeState, seedCompute } from "@/test/msw/fake-compute";
import { caller } from "@/test/msw/fake-metastore";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import { ComputePage } from "./compute-page";

function seedFleet() {
  seedCompute({ name: "etl-pool", engine: "duckdb", kind: "job_pool", state: "running", running_jobs: 2, queued_jobs: 1, size: "Medium" });
  seedCompute({ name: "bi-warehouse", engine: "duckdb", kind: "sql_warehouse", state: "stopped" });
  seedCompute({ name: "spark-ext", engine: "spark", kind: "job_pool", run_mode: "attached", state: "running", owner: "bob" });
  // Owned by someone else with no grant to ann: hidden from her.
  seedCompute({ name: "private-pool", owner: "carol" });
  computeState().acls[computeState().computes[2]!.id]!.push({ principal: "ann", privileges: ["CAN_USE"] });
}

describe("ComputePage", () => {
  it("lists the computes the caller can use with engine, kind, state and jobs", async () => {
    seedFleet();
    renderWithProviders(<ComputePage />, { url: "/w/default/compute" });
    const table = await screen.findByRole("table", { name: "Computes" });
    expect(await within(table).findByRole("link", { name: "etl-pool" })).toHaveAttribute("href", expect.stringMatching(/\/w\/default\/compute\//));
    expect(within(table).queryByText("private-pool")).not.toBeInTheDocument();

    const etl = within(table).getByRole("row", { name: /etl-pool/ });
    expect(within(etl).getByText("DuckDB")).toBeInTheDocument();
    expect(within(etl).getByText("native")).toBeInTheDocument();
    expect(within(etl).getByText("Job pool, managed, Medium")).toBeInTheDocument();
    expect(within(etl).getByText("Running")).toBeInTheDocument();
    expect(within(etl).getByLabelText("2 running, 1 queued")).toBeInTheDocument();

    const spark = within(table).getByRole("row", { name: /spark-ext/ });
    expect(within(spark).getByText("add-on")).toBeInTheDocument();
    expect(within(spark).getByText("Job pool, attached")).toBeInTheDocument();
    // Attached computes follow their heartbeats: no start or stop.
    expect(within(spark).queryByRole("button", { name: /Stop|Start/ })).not.toBeInTheDocument();
  });

  it("filters by kind tab, engine and state through the URL", async () => {
    seedFleet();
    const { user } = renderWithProviders(<ComputePage />, { url: "/w/default/compute" });
    await screen.findByRole("table", { name: "Computes" });
    await user.click(screen.getByRole("tab", { name: /SQL warehouses/ }));
    expect(currentUrl().searchParams.get("kind")).toBe("sql_warehouse");
    const table = await screen.findByRole("table", { name: "Computes" });
    expect(within(table).getByText("bi-warehouse")).toBeInTheDocument();
    expect(within(table).queryByText("etl-pool")).not.toBeInTheDocument();

    await user.click(screen.getByRole("tab", { name: /All/ }));
    await user.click(screen.getByRole("combobox", { name: "Engine" }));
    await user.click(await screen.findByRole("option", { name: "Spark" }));
    expect(currentUrl().searchParams.get("engine")).toBe("spark");
    expect(await screen.findByText("spark-ext")).toBeInTheDocument();
    expect(screen.queryByText("etl-pool")).not.toBeInTheDocument();

    await user.click(screen.getByRole("combobox", { name: "State" }));
    await user.click(await screen.findByRole("option", { name: "Stopped" }));
    expect(await screen.findByText("No computes match the current search and filters.")).toBeInTheDocument();
  });

  it("starts and stops a managed compute from its row", async () => {
    const pool = seedCompute({ name: "etl-pool", state: "stopped" });
    const { user } = renderWithProviders(<ComputePage />, { url: "/w/default/compute" });
    await user.click(await screen.findByRole("button", { name: "Start etl-pool" }));
    expect(await screen.findByText("etl-pool is starting.")).toBeInTheDocument();
    const row = screen.getByRole("row", { name: /etl-pool/ });
    expect(await within(row).findByText("Starting")).toBeInTheDocument();

    pool.state = "running";
    expect(await within(row).findByText("Running", {}, { timeout: 5000 })).toBeInTheDocument();
    await user.click(within(row).getByRole("button", { name: "Stop etl-pool" }));
    expect(await screen.findByText(/is stopping after its running jobs finish/)).toBeInTheDocument();
    expect(pool.state).toBe("stopping");
  });

  it("offers start and stop only with CAN_MANAGE (Compute.caller_level)", async () => {
    const pool = seedCompute({ name: "shared", state: "running", owner: "bob" });
    computeState().acls[pool.id]!.push({ principal: "ann", privileges: ["CAN_USE"] });
    seedCompute({ name: "mine", state: "running" });
    caller.principal = "ann";
    renderWithProviders(<ComputePage />, { url: "/w/default/compute" });
    expect(await screen.findByRole("button", { name: "Stop mine" })).toBeInTheDocument();
    expect(screen.getByRole("row", { name: /shared/ })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Stop shared" })).not.toBeInTheDocument();
  });

  it("offers to create compute when there is none", async () => {
    renderWithProviders(<ComputePage />, { url: "/w/default/compute" });
    expect(await screen.findByText("No computes yet")).toBeInTheDocument();
  });
});
