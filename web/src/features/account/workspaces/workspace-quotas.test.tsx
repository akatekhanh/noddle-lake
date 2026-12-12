import { screen, within } from "@testing-library/react";
import { db, testAccount } from "@/test/msw/fake-db";
import { caller } from "@/test/msw/fake-metastore";
import { renderWithProviders } from "@/test/render";
import { WorkspacesPage } from "./workspaces-page";

const render = () => renderWithProviders(<WorkspacesPage />, { url: "/account/workspaces", workspace: null, principal: "root", account: "dev" });

async function openCreate(user: ReturnType<typeof render>["user"]) {
  await user.click(screen.getByRole("button", { name: "Create workspace" }));
  return screen.getByRole("dialog", { name: "Create workspace" });
}

describe("Workspace quotas (tenancy.quotas)", () => {
  beforeEach(() => {
    caller.principal = "root";
  });

  it("shows the account's mode, status and usage against each quota", async () => {
    db.current.account = testAccount({ display_name: "Acme", quotas: { max_workspaces: 3, workspace_creations_per_day: 2 } });
    render();
    const card = (await screen.findByRole("heading", { name: "Acme" })).closest("section")!;
    expect(within(card).getByText("SaaS")).toBeInTheDocument();
    expect(within(card).getByText("Active")).toBeInTheDocument();
    expect(await within(card).findByRole("meter", { name: "Workspaces" })).toHaveAttribute("aria-valuetext", "1 of 3");
    expect(within(card).getByRole("meter", { name: "Created in the last 24 hours" })).toHaveAttribute("aria-valuetext", "0 of 2");
  });

  it("refuses a create past max_workspaces inline with RESOURCE_EXHAUSTED and creates nothing", async () => {
    db.current.account = testAccount({ quotas: { max_workspaces: 1, workspace_creations_per_day: 5 } });
    const { user } = render();
    await screen.findByRole("meter", { name: "Workspaces" });
    const dialog = await openCreate(user);
    expect(within(dialog).getByText(/1 of 1/)).toBeInTheDocument();
    await user.type(within(dialog).getByLabelText("Name"), "sales");
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    const alert = await within(dialog).findByRole("alert");
    expect(alert).toHaveTextContent("Workspace quota reached");
    expect(alert).toHaveTextContent("workspaces (1 of 1)");
    expect(alert).toHaveTextContent("platform team");
    expect(db.current.workspaces.map((w) => w.name)).toEqual(["default"]);
  });

  it("refuses past workspace_creations_per_day too", async () => {
    db.current.account = testAccount({ quotas: { max_workspaces: 10, workspace_creations_per_day: 1 } });
    db.current.workspacesCreatedLast24h = 1;
    const { user } = render();
    const dialog = await openCreate(user);
    await user.type(within(dialog).getByLabelText("Name"), "sales");
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    expect(await within(dialog).findByText("Workspace quota reached")).toBeInTheDocument();
    expect(await within(dialog).findByText(/created in the last 24 hours \(1 of 1\)/)).toBeInTheDocument();
  });

  it("requires a data plane in a hybrid account and sends it", async () => {
    db.current.account = testAccount({ deployment_mode: "hybrid" });
    db.current.dataPlaneRegistrations.push({ id: "00000000-0000-4000-8000-0000000000d2", name: "eu-prod", kind: "customer", agents: [] });
    const { user } = render();
    await screen.findByText("Hybrid");
    const dialog = await openCreate(user);
    await user.type(within(dialog).getByLabelText("Name"), "sales");
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    expect(await within(dialog).findByText("Pick the data plane the workspace runs on.")).toBeInTheDocument();
    expect(db.current.workspaceCreates).toEqual([]);
    await user.click(within(dialog).getByRole("combobox", { name: "Data plane" }));
    const options = await screen.findAllByRole("option");
    expect(options.map((o) => o.textContent)).toEqual(["eu-prod"]);
    await user.click(options[0]!);
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    expect(await screen.findByText("Workspace sales created.")).toBeInTheDocument();
    expect(db.current.workspaceCreates).toEqual([{ name: "sales", data_plane_id: "00000000-0000-4000-8000-0000000000d2" }]);
  });

  it("points a hybrid account without a data plane to registering one", async () => {
    db.current.account = testAccount({ deployment_mode: "hybrid" });
    const { user } = render();
    await screen.findByText("Hybrid");
    const dialog = await openCreate(user);
    expect(await within(dialog).findByRole("link", { name: "Data planes" })).toHaveAttribute("href", "/account/data-planes");
    expect(within(dialog).getByRole("button", { name: "Create" })).toBeDisabled();
  });

  it("sends no data plane in a saas account", async () => {
    const { user } = render();
    await screen.findByText("SaaS");
    const dialog = await openCreate(user);
    expect(within(dialog).queryByRole("combobox", { name: "Data plane" })).not.toBeInTheDocument();
    await user.type(within(dialog).getByLabelText("Name"), "sales");
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    expect(await screen.findByText("Workspace sales created.")).toBeInTheDocument();
    expect(db.current.workspaceCreates).toEqual([{ name: "sales" }]);
  });
});
