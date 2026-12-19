import { screen, within } from "@testing-library/react";
import { db, seedCatalog, seedInstance, seedSchema, seedTable } from "@/test/msw/fake-db";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import { DatabasesPage } from "./databases-page";

function jobOf(id: string) {
  return db.current.jobs.find((job) => job.id === id)!;
}

describe("DatabasesPage", () => {
  it("creates an instance and follows its provisioning job until it is available", async () => {
    const { user } = renderWithProviders(<DatabasesPage />, { url: "/w/default/oltp" });
    expect(await screen.findByText("No database instances yet")).toBeInTheDocument();
    await user.click(screen.getAllByRole("button", { name: "Create instance" })[0]!);
    await user.type(screen.getByLabelText("Name"), "Bad-Name");
    await user.click(screen.getByRole("button", { name: "Create" }));
    expect(screen.getByText(/Lowercase letters, digits and underscores/)).toBeInTheDocument();
    await user.clear(screen.getByLabelText("Name"));
    await user.type(screen.getByLabelText("Name"), "orders_db");
    await user.click(screen.getByRole("button", { name: "Create" }));
    expect(await screen.findByText("Instance orders_db is provisioning.")).toBeInTheDocument();
    expect(currentUrl().searchParams.get("drawer")).toBe("orders_db");

    const instance = db.current.instances[0]!;
    const panel = await screen.findByRole("dialog", { name: "orders_db" });
    expect(await within(panel).findByText("Queued")).toBeInTheDocument();
    expect(within(panel).getByText("Waiting for a data-plane agent")).toBeInTheDocument();
    expect(within(panel).getByRole("button", { name: "Create synced table" })).toBeDisabled();

    // The agent provisions it: the job succeeds and the instance becomes available.
    Object.assign(jobOf(instance.last_job_id), { status: "succeeded", attempt: 1 });
    instance.state = "AVAILABLE";
    expect(await within(panel).findByText("Available", {}, { timeout: 5000 })).toBeInTheDocument();
    expect(within(panel).getByRole("button", { name: "Create synced table" })).toBeEnabled();
  });

  it("creates, refreshes and deletes a synced table from a lake table", async () => {
    seedCatalog("lake");
    seedSchema("lake", "sales");
    seedTable("lake", "sales", "orders");
    seedInstance("app");
    const { user } = renderWithProviders(<DatabasesPage />, { url: "/w/default/oltp?drawer=app" });
    const panel = await screen.findByRole("dialog", { name: "app" });
    expect(await within(panel).findByText("No synced tables")).toBeInTheDocument();
    await user.click(within(panel).getByRole("button", { name: "Create synced table" }));
    const dialog = screen.getByRole("dialog", { name: "Create synced table" });
    await user.click(within(dialog).getByRole("combobox", { name: "Source catalog" }));
    await user.click(await screen.findByRole("option", { name: "lake" }));
    await user.click(within(dialog).getByRole("combobox", { name: "Source schema" }));
    await user.click(await screen.findByRole("option", { name: "sales" }));
    await user.click(within(dialog).getByRole("combobox", { name: "Source table" }));
    await user.click(await screen.findByRole("option", { name: "orders" }));
    await user.click(within(dialog).getByRole("combobox", { name: "Mode" }));
    await user.click(await screen.findByRole("option", { name: "Triggered" }));
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    expect(await screen.findByText("Syncing lake.sales.orders into orders.")).toBeInTheDocument();
    expect(db.current.syncedTables[0]).toMatchObject({ source_table: "lake.sales.orders", target_table: "orders", mode: "TRIGGERED" });

    const row = await within(panel).findByRole("row", { name: /orders/ });
    expect(await within(row).findByText("Queued")).toBeInTheDocument();
    const synced = db.current.syncedTables[0]!;
    Object.assign(jobOf(synced.last_job_id), { status: "succeeded", attempt: 1 });
    Object.assign(synced, { synced_snapshot_id: 1, synced_at: Date.now() });
    expect(await within(row).findByText("Synced", {}, { timeout: 5000 })).toBeInTheDocument();
    expect(await within(row).findByText(/Holds snapshot 1/)).toBeInTheDocument();

    await user.click(within(row).getByRole("button", { name: "Refresh orders" }));
    expect(await screen.findByText("Refresh of orders queued.")).toBeInTheDocument();

    await user.click(within(row).getByRole("button", { name: "Delete orders" }));
    const confirm = screen.getByRole("dialog", { name: "Delete synced table" });
    expect(confirm).toHaveTextContent("is dropped from instance app");
    await user.click(within(confirm).getByRole("button", { name: "Delete and drop" }));
    expect(await screen.findByText("Synced table deleted; orders is being dropped.")).toBeInTheDocument();
    expect(db.current.syncedTables).toHaveLength(0);
  });

  it("creates a change feed into a lake table and shows its backfill state", async () => {
    seedCatalog("lake");
    seedSchema("lake", "sales");
    seedTable("lake", "sales", "orders");
    seedInstance("app");
    const { user } = renderWithProviders(<DatabasesPage />, { url: "/w/default/oltp?drawer=app&itab=feeds" });
    const panel = await screen.findByRole("dialog", { name: "app" });
    await user.click(await within(panel).findByRole("button", { name: "Create change feed" }));
    const dialog = screen.getByRole("dialog", { name: "Create change feed" });
    await user.type(within(dialog).getByLabelText("Postgres source table"), "public.orders");
    await user.click(within(dialog).getByRole("combobox", { name: "Lake target catalog" }));
    await user.click(await screen.findByRole("option", { name: "lake" }));
    await user.click(within(dialog).getByRole("combobox", { name: "Lake target schema" }));
    await user.click(await screen.findByRole("option", { name: "sales" }));
    await user.click(within(dialog).getByRole("combobox", { name: "Lake target table" }));
    await user.click(await screen.findByRole("option", { name: "orders" }));
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    expect(await screen.findByText(/Change feed from public.orders created/)).toBeInTheDocument();
    const row = await within(panel).findByRole("row", { name: /public.orders/ });
    expect(within(row).getByText(/the first run backfills existing rows/)).toBeInTheDocument();

    await user.click(within(row).getByRole("button", { name: "Delete public.orders" }));
    const confirm = screen.getByRole("dialog", { name: "Delete change feed" });
    expect(confirm).toHaveTextContent("replication slot and publication");
    await user.click(within(confirm).getByRole("button", { name: "Delete and drop slot" }));
    expect(await screen.findByText(/Change feed deleted; slot lake_feed_1 is being dropped./)).toBeInTheDocument();
  });

  it("grants CAN_USE on the instance and never offers IS_OWNER", async () => {
    seedInstance("app");
    const { user } = renderWithProviders(<DatabasesPage />, { url: "/w/default/oltp?drawer=app&itab=permissions" });
    const panel = await screen.findByRole("dialog", { name: "app" });
    await user.click(await within(panel).findByRole("button", { name: "Grant" }));
    const dialog = screen.getByRole("dialog", { name: "Grant access" });
    await user.type(within(dialog).getByLabelText("Principal"), "analysts");
    await user.click(within(dialog).getByRole("combobox", { name: "Level" }));
    expect(screen.queryByRole("option", { name: "IS_OWNER" })).not.toBeInTheDocument();
    await user.click(await screen.findByRole("option", { name: "CAN_USE" }));
    await user.click(within(dialog).getByRole("button", { name: "Grant" }));
    expect(await screen.findByText("Privileges updated.")).toBeInTheDocument();
    expect(db.current.instanceAcls.app).toContainEqual({ principal: "analysts", privileges: ["CAN_USE"] });
  });
});
