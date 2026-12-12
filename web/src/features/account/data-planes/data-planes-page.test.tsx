import { screen, within } from "@testing-library/react";
import { db } from "@/test/msw/fake-db";
import { caller } from "@/test/msw/fake-metastore";
import { renderWithProviders } from "@/test/render";
import { DataPlanesPage } from "./data-planes-page";

describe("DataPlanesPage", () => {
  beforeEach(() => {
    caller.principal = "root";
  });

  it("shows the deployment mode and the connected agents", async () => {
    const now = Date.now();
    db.current.dataPlanes = {
      deployment_mode: "hybrid",
      agents: [
        {
          agent_id: "agent-1",
          version: "0.3.0",
          capabilities: ["sql", "sync_table"],
          connected_at: now - 3 * 60_000,
          last_heartbeat_at: now - 10_000,
          free_slots: 3,
          running_jobs: 1,
        },
      ],
    };
    renderWithProviders(<DataPlanesPage />, { url: "/account/data-planes", workspace: null, principal: "root" });
    expect(await screen.findByText("Hybrid")).toBeInTheDocument();
    const row = await within(await screen.findByRole("table", { name: "Connected agents" })).findByRole("row", { name: /agent-1/ });
    expect(within(row).getByText("v0.3.0")).toBeInTheDocument();
    expect(within(row).getByText("sync_table")).toBeInTheDocument();
    expect(within(row).getByText(/s ago|just now/)).toBeInTheDocument();
    expect(within(row).getByText("3")).toBeInTheDocument();
  });

  it("explains an empty data plane", async () => {
    renderWithProviders(<DataPlanesPage />, { url: "/account/data-planes", workspace: null, principal: "root" });
    expect(await screen.findByText("No agent connected")).toBeInTheDocument();
    expect(screen.getByText("SaaS")).toBeInTheDocument();
  });
});
