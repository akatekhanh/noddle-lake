import { screen, waitFor, within } from "@testing-library/react";
import { computeState, seedCompute } from "@/test/msw/fake-compute";
import { insightsState, seedHealth, seedHistory, seedProfile } from "@/test/msw/fake-insights";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import { InsightsPage } from "./insights-page";

const URL = "/w/default/insights";

function lastQuery() {
  return insightsState().historyQueries.at(-1)!;
}

/** A warehouse owned by bob on which ann holds `level`. */
function bobsWarehouse(level: string | null) {
  const compute = seedCompute({ kind: "sql_warehouse", name: "shared", owner: "bob", state: "running" });
  computeState().acls[compute.id] = [{ principal: "bob", privileges: ["IS_OWNER"] }, ...(level ? [{ principal: "ann", privileges: [level] }] : [])];
  return compute;
}

describe("Query insights", () => {
  it("filters history by principal, compute, status, time range and duration", async () => {
    const mine = seedCompute({ kind: "sql_warehouse", name: "analytics" });
    const shared = bobsWarehouse("CAN_MONITOR");
    seedHistory({ compute_id: mine.id, statement_kind: "SELECT", started_at: Date.now() - 60_000 });
    seedHistory({ compute_id: shared.id, compute_name: "shared", principal: "bob", statement_kind: "MERGE", started_at: Date.now() - 120_000 });
    const { user } = renderWithProviders(<InsightsPage />, { url: URL });

    const table = await screen.findByRole("table", { name: "Query history" });
    expect(await within(table).findByText("SELECT")).toBeInTheDocument();
    expect(within(table).getByText("MERGE")).toBeInTheDocument();
    expect(Number(lastQuery().get("start_time"))).toBeGreaterThan(Date.now() - 86_400_000 - 5_000);

    await user.type(screen.getByLabelText("Principal"), "bob{Enter}");
    await waitFor(() => expect(lastQuery().get("principal")).toBe("bob"));
    await waitFor(() => expect(within(table).queryByText("SELECT")).not.toBeInTheDocument());

    await user.click(screen.getByRole("combobox", { name: "Compute" }));
    await user.click(await screen.findByRole("option", { name: "shared" }));
    await user.click(screen.getByRole("combobox", { name: "Status" }));
    await user.click(await screen.findByRole("option", { name: "Failed" }));
    await user.click(screen.getByRole("combobox", { name: "Time range" }));
    await user.click(await screen.findByRole("option", { name: "Last 7 days" }));
    await user.click(screen.getByRole("combobox", { name: "Minimum duration" }));
    await user.click(await screen.findByRole("option", { name: "At least 1 min" }));
    await waitFor(() => expect(lastQuery().get("min_duration_ms")).toBe("60000"));
    const query = lastQuery();
    expect(query.get("compute_id")).toBe(shared.id);
    expect(query.get("status")).toBe("failed");
    expect(Number(query.get("start_time"))).toBeLessThan(Date.now() - 6 * 86_400_000);
    expect(await screen.findByText("No queries")).toBeInTheDocument();
    expect(currentUrl().searchParams.get("range")).toBe("7d");
  });

  it("shows slow and failed views as preset filters", async () => {
    const compute = seedCompute({ kind: "sql_warehouse", name: "analytics" });
    seedHistory({ compute_id: compute.id, statement_kind: "SELECT", duration_ms: 45_000, started_at: Date.now() - 1000 });
    seedHistory({ compute_id: compute.id, statement_kind: "INSERT", status: "failed", error_class: "PERMISSION_DENIED", started_at: Date.now() - 2000 });
    const { user } = renderWithProviders(<InsightsPage />, { url: `${URL}?view=slow` });
    const table = await screen.findByRole("table", { name: "Query history" });
    expect(await within(table).findByText("SELECT")).toBeInTheDocument();
    expect(lastQuery().get("min_duration_ms")).toBe("10000");
    expect(within(table).queryByText("INSERT")).not.toBeInTheDocument();

    await user.click(screen.getByRole("tab", { name: "Failed" }));
    expect(await screen.findByText("INSERT")).toBeInTheDocument();
    expect(lastQuery().get("status")).toBe("failed");
    expect(screen.queryByRole("combobox", { name: "Status" })).not.toBeInTheDocument();
    expect(screen.getByText("PERMISSION_DENIED")).toBeInTheDocument();
  });

  it("opens an entry and loads its text and profile from the data plane", async () => {
    const compute = seedCompute({ kind: "sql_warehouse", name: "analytics" });
    const entry = seedHistory({ compute_id: compute.id, started_at: Date.now() - 1000 });
    seedProfile(entry.statement_id);
    const { user } = renderWithProviders(<InsightsPage />, { url: URL });
    await user.click(await screen.findByRole("row", { name: /SELECT/ }));
    const panel = await screen.findByRole("dialog", { name: "SELECT by ann" });
    expect(within(panel).getByText("sales.raw.orders")).toBeInTheDocument();
    expect(within(panel).queryByLabelText("Statement text")).not.toBeInTheDocument();
    expect(insightsState().profileCalls).toHaveLength(0);

    await user.click(within(panel).getByRole("button", { name: "Profile" }));
    expect(await within(panel).findByLabelText("Statement text")).toHaveTextContent("GROUP BY region");
    const operators = within(panel).getByRole("table", { name: "Operators" });
    expect(within(operators).getByText("TABLE_SCAN")).toBeInTheDocument();
    expect(within(operators).getByText("3.0 MB")).toBeInTheDocument();
    expect(insightsState().profileCalls).toEqual([entry.statement_id]);
  });

  it("gates the profile: refused without authorship or CAN_MONITOR, unavailable while running", async () => {
    const shared = bobsWarehouse("CAN_MONITOR");
    const done = seedHistory({ compute_id: shared.id, compute_name: "shared", principal: "bob", statement_kind: "MERGE", started_at: Date.now() - 1000 });
    seedHistory({ compute_id: shared.id, compute_name: "shared", principal: "bob", statement_kind: "UPDATE", status: "running", started_at: Date.now() - 500 });
    seedProfile(done.statement_id);
    const { user } = renderWithProviders(<InsightsPage />, { url: URL });

    await user.click(await screen.findByRole("row", { name: /UPDATE/ }));
    let panel = await screen.findByRole("dialog", { name: "UPDATE by bob" });
    expect(within(panel).getByText(/available once the statement finishes/)).toBeInTheDocument();
    expect(within(panel).queryByRole("button", { name: "Profile" })).not.toBeInTheDocument();
    await user.click(within(panel).getByRole("button", { name: "Close panel" }));

    // CAN_MONITOR is revoked after the list loaded: the data plane refuses the profile.
    computeState().acls[shared.id] = [{ principal: "bob", privileges: ["IS_OWNER"] }];
    await user.click(await screen.findByRole("row", { name: /MERGE/ }));
    panel = await screen.findByRole("dialog", { name: "MERGE by bob" });
    await user.click(within(panel).getByRole("button", { name: "Profile" }));
    expect(await within(panel).findByText("No access to this profile")).toBeInTheDocument();
    expect(within(panel).getByText(/Only the statement's author and CAN_MONITOR holders of shared/)).toBeInTheDocument();
    expect(within(panel).queryByLabelText("Statement text")).not.toBeInTheDocument();
  });

  it("shows compute health with a state timeline and sparklines, and explains CAN_MONITOR", async () => {
    const now = Date.now();
    const warehouse = seedCompute({ kind: "sql_warehouse", name: "analytics", state: "running" });
    bobsWarehouse("CAN_USE");
    seedHealth({
      compute_id: warehouse.id,
      state: "running",
      timeline: [
        { at: now - 50 * 60_000, state: "starting", message: "first query" },
        { at: now - 48 * 60_000, state: "running", message: null },
      ],
      running_jobs: 2,
      queued_jobs: 3,
      failures: 1,
      restarts: 0,
      samples: [
        { at: now - 20 * 60_000, cpu_pct: 20, memory_bytes: 1024 ** 3, spill_bytes: 0, running: 1, queued: 0 },
        { at: now - 10 * 60_000, cpu_pct: 64, memory_bytes: 2 * 1024 ** 3, spill_bytes: 5 * 1024 ** 2, running: 2, queued: 3 },
      ],
      agents: [{ id: "agent-1", last_heartbeat_at: now - 5000, connected: true }],
    });
    renderWithProviders(<InsightsPage />, { url: `${URL}?view=health` });

    expect(await screen.findByRole("img", { name: /Worker CPU: latest 64%, low 20%, high 64%/ })).toBeInTheDocument();
    expect(screen.getByRole("img", { name: /Queued jobs: latest 3/ })).toBeInTheDocument();
    expect(screen.getByRole("img", { name: /Worker memory: latest 2.0 GB/ })).toBeInTheDocument();
    const key = screen.getByRole("list", { name: "Timeline key" });
    expect(within(key).getByText("Starting")).toBeInTheDocument();
    expect(within(key).getByText("Running")).toBeInTheDocument();
    expect(screen.getByText("first query")).toBeInTheDocument();
    expect(screen.getByText(/Spilled to disk: 5.0 MB/)).toBeInTheDocument();
    expect(within(screen.getByRole("list", { name: "Agents" })).getByText("agent-1")).toBeInTheDocument();
    expect(await screen.findByText("You need CAN_MONITOR on shared to see its health.")).toBeInTheDocument();
  });
});
