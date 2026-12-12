import { screen, waitFor, within } from "@testing-library/react";
import { db } from "@/test/msw/fake-db";
import { platformCaller, seedAccount } from "@/test/msw/fake-tenancy";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import { AccountsPage } from "./accounts-page";

const render = (url = "/platform/accounts") => renderWithProviders(<AccountsPage />, { url, workspace: null, principal: "staff" });

describe("AccountsPage", () => {
  it("lists accounts as records and filters by status on the server and by mode", async () => {
    seedAccount({ name: "acme", display_name: "Acme Corp", deployment_mode: "saas", workspace_count: 3 });
    seedAccount({ name: "globex", deployment_mode: "hybrid", status: "suspended", suspended_at: Date.now() });
    seedAccount({ name: "initech", deployment_mode: "byoc" });
    render("/platform/accounts?status=suspended");
    const table = await screen.findByRole("table", { name: "Accounts" });
    const row = await within(table).findByRole("row", { name: /globex/ });
    expect(within(row).getByText("Hybrid")).toBeInTheDocument();
    expect(within(row).getByText("Suspended")).toBeInTheDocument();
    expect(within(table).queryByRole("row", { name: /acme/ })).not.toBeInTheDocument();
  });

  it("filters closing accounts on the server", async () => {
    seedAccount({ name: "acme" });
    seedAccount({ name: "globex", status: "closing" });
    render("/platform/accounts?status=closing");
    const table = await screen.findByRole("table", { name: "Accounts" });
    const row = await within(table).findByRole("row", { name: /globex/ });
    expect(within(row).getByText("Closing")).toBeInTheDocument();
    expect(within(table).queryByRole("row", { name: /acme/ })).not.toBeInTheDocument();
  });

  it("filters by mode on the client", async () => {
    seedAccount({ name: "acme", display_name: "Acme Corp", workspace_count: 3 });
    seedAccount({ name: "initech", deployment_mode: "byoc" });
    render("/platform/accounts?mode=byoc");
    const table = await screen.findByRole("table", { name: "Accounts" });
    expect(await within(table).findByRole("row", { name: /initech/ })).toBeInTheDocument();
    expect(within(table).queryByRole("row", { name: /acme/ })).not.toBeInTheDocument();
  });

  it("creates a saas account with default quotas and the lakehouse product", async () => {
    const { user } = render();
    await user.click(await screen.findByRole("button", { name: "Create account" }));
    const dialog = screen.getByRole("dialog", { name: "Create account" });
    expect(within(dialog).getByLabelText("Max workspaces")).toHaveValue("10");
    expect(within(dialog).getByLabelText("Workspace creations per day")).toHaveValue("5");
    await user.type(within(dialog).getByLabelText("Name"), "acme");
    await user.type(within(dialog).getByLabelText("First account admin"), "alice");
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    expect(await screen.findByText("Account acme created.")).toBeInTheDocument();
    expect(screen.queryByRole("dialog", { name: "Create account" })).not.toBeInTheDocument();
    expect(db.current.accounts[0]).toMatchObject({
      name: "acme",
      deployment_mode: "saas",
      products: ["lakehouse", "ai"],
      engines: [],
      quotas: { max_workspaces: 10, workspace_creations_per_day: 5, max_running_workers: 64 },
    });
    expect(await screen.findByRole("row", { name: /acme/ })).toBeInTheDocument();
  });

  it("refuses an invalid name, no product and a bad quota before calling", async () => {
    const { user } = render();
    await user.click(await screen.findByRole("button", { name: "Create account" }));
    const dialog = screen.getByRole("dialog", { name: "Create account" });
    await user.type(within(dialog).getByLabelText("Name"), "Acme Corp");
    await user.click(within(dialog).getByLabelText(/Lakehouse platform/));
    await user.click(within(dialog).getByLabelText(/AI platform/));
    const quota = within(dialog).getByLabelText("Max workspaces");
    await user.clear(quota);
    await user.type(quota, "-1");
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    expect(within(dialog).getByText(/lowercase letters, digits and hyphens \(up/)).toBeInTheDocument();
    expect(within(dialog).getByText("Pick at least one product.")).toBeInTheDocument();
    expect(within(dialog).getByText("A whole number, 0 or more.")).toBeInTheDocument();
    expect(db.current.accounts).toHaveLength(0);
  });

  it("shows a byoc account's deployment token once, with a warning", async () => {
    const { user } = render();
    await user.click(await screen.findByRole("button", { name: "Create account" }));
    const dialog = screen.getByRole("dialog", { name: "Create account" });
    await user.type(within(dialog).getByLabelText("Name"), "initech");
    await user.type(within(dialog).getByLabelText("First account admin"), "bill");
    await user.click(within(dialog).getByRole("combobox", { name: "Deployment mode" }));
    await user.click(await screen.findByRole("option", { name: "BYOC" }));
    await user.click(within(dialog).getByLabelText(/AI platform/));
    await user.click(within(dialog).getByLabelText(/Spark/));
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    const created = await screen.findByRole("dialog", { name: "Account created" });
    expect(within(created).getByText("Shown once")).toBeInTheDocument();
    expect(within(created).getByLabelText("Deployment token")).toHaveValue(`dt_${db.current.accounts[0]!.id.replaceAll("-", "")}`);
    expect(db.current.accounts[0]!.products).toEqual(["lakehouse"]);
    expect(db.current.accounts[0]!.engines).toEqual(["spark"]);
    await user.click(within(created).getByRole("button", { name: "Done" }));
    expect(screen.queryByLabelText("Deployment token")).not.toBeInTheDocument();
  });

  it("suspends an account after confirmation and edits its quotas", async () => {
    const account = seedAccount({ name: "acme", usage: { workspaces: 10, workspaces_created_last_24h: 1 } });
    const { user } = render();
    await user.click(await screen.findByText("acme"));
    expect(currentUrl().searchParams.get("drawer")).toBe(account.id);
    const panel = await screen.findByRole("dialog", { name: "acme" });
    expect(within(panel).getByRole("meter", { name: "Workspaces" })).toHaveAttribute("aria-valuetext", "10 of 10");
    expect(within(panel).getByText("Limit reached")).toBeInTheDocument();

    const max = within(panel).getByLabelText("Max workspaces");
    await user.clear(max);
    await user.type(max, "20");
    const workers = within(panel).getByLabelText("Max running compute workers");
    expect(workers).toHaveValue("64");
    await user.clear(workers);
    await user.type(workers, "32");
    await user.click(within(panel).getByRole("button", { name: "Save changes" }));
    expect(await screen.findByText("Account acme updated.")).toBeInTheDocument();
    expect(db.current.accounts[0]!.quotas).toEqual({ max_workspaces: 20, workspace_creations_per_day: 5, max_running_workers: 32 });

    await user.click(within(panel).getByLabelText(/Lakehouse platform/));
    expect(within(panel).getByText("Pick at least one product.")).toBeInTheDocument();
    expect(within(panel).getByRole("button", { name: "Save changes" })).toBeDisabled();
    await user.click(within(panel).getByLabelText(/AI platform/));
    await user.click(within(panel).getByRole("button", { name: "Save changes" }));
    await waitFor(() => expect(db.current.accounts[0]!.products).toEqual(["ai"]));

    await user.click(within(panel).getByRole("button", { name: "Suspend" }));
    const confirm = screen.getByRole("dialog", { name: "Suspend account" });
    expect(confirm).toHaveTextContent("PERMISSION_DENIED");
    expect(db.current.accounts[0]!.status).toBe("active");
    await user.click(within(confirm).getByRole("button", { name: "Suspend" }));
    expect(await screen.findByText("Account acme suspended.")).toBeInTheDocument();
    expect(db.current.accounts[0]!.status).toBe("suspended");
    expect(await within(panel).findByRole("button", { name: "Reactivate" })).toBeInTheDocument();
  });

  it("shows a byoc deployment's release and last contact, nothing inside the account", async () => {
    const account = seedAccount({
      name: "initech",
      deployment_mode: "byoc",
      deployment: { release_channel: "stable", version: "0.5.0", last_seen_at: Date.now() - 120_000 },
    });
    render(`/platform/accounts?drawer=${account.id}`);
    const panel = await screen.findByRole("dialog", { name: "initech" });
    expect(await within(panel).findByText("BYOC deployment")).toBeInTheDocument();
    expect(within(panel).getByText("stable")).toBeInTheDocument();
    expect(within(panel).getByText("0.5.0")).toBeInTheDocument();
    expect(within(panel).getByText("2 min ago")).toBeInTheDocument();
    for (const inside of ["Catalogs", "Members", "Jobs", "Audit log"]) expect(within(panel).queryByText(inside)).not.toBeInTheDocument();
  });

  it("shows the refusal to a caller who is not a platform admin", async () => {
    platformCaller.principal = "alice";
    render();
    expect(await screen.findByText("Permission denied")).toBeInTheDocument();
  });

  it("turns an add-on engine off with a warning that its computes stop", async () => {
    const account = seedAccount({ name: "acme", engines: ["spark", "trino"] });
    const { user } = render(`/platform/accounts?drawer=${account.id}`);
    const panel = await screen.findByRole("dialog", { name: "acme" });
    expect(await within(panel).findByText("DuckDB, Spark, Trino")).toBeInTheDocument();
    expect(within(panel).getByText(/native, always on/)).toBeInTheDocument();
    await user.click(within(panel).getByLabelText(/Trino/));
    expect(within(panel).getByRole("status")).toHaveTextContent("turning off Trino stops every Trino compute");
    await user.click(within(panel).getByRole("button", { name: "Save changes" }));
    expect(await screen.findByText("Account acme updated.")).toBeInTheDocument();
    expect(db.current.accounts[0]!.engines).toEqual(["spark"]);
  });
});
