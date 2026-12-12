import { screen, within } from "@testing-library/react";
import { db, seedInstance } from "@/test/msw/fake-db";
import { oltpDailyState, seedBackup } from "@/test/msw/fake-oltp";
import { renderWithProviders } from "@/test/render";
import { DatabasesPage } from "./databases-page";

const URL = "/w/default/oltp?drawer=app";

async function panel() {
  return screen.findByRole("dialog", { name: "app" });
}

describe("Database instances for daily use", () => {
  it("issues a short-lived login from the data plane, with copyable strings and a countdown, and keeps none", async () => {
    seedInstance("app");
    const { user, client } = renderWithProviders(<DatabasesPage />, { url: URL });
    await user.click(await within(await panel()).findByRole("button", { name: "Connect" }));
    const dialog = await screen.findByRole("dialog", { name: "Connect to app" });
    expect(await within(dialog).findByRole("timer")).toHaveTextContent(/Expires in (59:5\d|1:00:00)/);
    expect(within(dialog).queryByText("pw-1")).not.toBeInTheDocument();
    expect(within(dialog).getByText(/PGPASSWORD=\*{8} psql "host=pg.data-plane.test port=5432/)).toBeInTheDocument();

    await user.click(within(dialog).getByRole("button", { name: "Copy psql command" }));
    expect(await navigator.clipboard.readText()).toMatch(/^PGPASSWORD='pw-1' psql "host=pg\.data-plane\.test port=5432 dbname=db_\w+ user=lake_ann sslmode=require"$/);
    await user.click(within(dialog).getByRole("button", { name: "Copy JDBC URL" }));
    expect(await navigator.clipboard.readText()).toMatch(/^jdbc:postgresql:\/\/pg\.data-plane\.test:5432\/db_\w+\?user=lake_ann&password=pw-1&sslmode=require$/);
    await user.click(within(dialog).getByRole("button", { name: "Show password" }));
    expect(within(dialog).getByText("pw-1")).toBeInTheDocument();

    // Never stored: not in the query cache, not in storage; a new opening asks again.
    expect(JSON.stringify(client.getQueryCache().getAll().map((q) => q.state.data))).not.toContain("pw-1");
    for (let i = 0; i < window.localStorage.length; i += 1) expect(window.localStorage.getItem(window.localStorage.key(i)!)).not.toContain("pw-1");
    await user.click(within(dialog).getByRole("button", { name: "Done" }));
    await user.click(within(await panel()).getByRole("button", { name: "Connect" }));
    const again = await screen.findByRole("dialog", { name: "Connect to app" });
    await within(again).findByRole("timer");
    expect(oltpDailyState().credentials).toHaveLength(2);
  });

  it("shows when a login has expired and asks for a new one", async () => {
    seedInstance("app");
    oltpDailyState().credentialTtlMs = 1500;
    const { user } = renderWithProviders(<DatabasesPage />, { url: URL });
    await user.click(await within(await panel()).findByRole("button", { name: "Connect" }));
    const dialog = await screen.findByRole("dialog", { name: "Connect to app" });
    expect(await within(dialog).findByText("This login has expired.", {}, { timeout: 4000 })).toBeInTheDocument();
    expect(within(dialog).queryByRole("button", { name: "Copy psql command" })).not.toBeInTheDocument();
    oltpDailyState().credentialTtlMs = 3_600_000;
    await user.click(within(dialog).getByRole("button", { name: "New login" }));
    expect(await within(dialog).findByText(/Expires in/)).toBeInTheDocument();
  });

  it("stops the instance, then starts it with a new capacity", async () => {
    seedInstance("app");
    const { user } = renderWithProviders(<DatabasesPage />, { url: URL });
    const view = await panel();
    await user.click(await within(view).findByRole("button", { name: "Stop" }));
    const confirm = screen.getByRole("dialog", { name: "Stop instance" });
    expect(confirm).toHaveTextContent("keeps its data but refuses connections");
    await user.click(within(confirm).getByRole("button", { name: "Stop instance" }));
    expect(await screen.findByText("Instance app stopped.")).toBeInTheDocument();
    expect(await within(view).findByText("Stopped")).toBeInTheDocument();
    expect(within(view).getByRole("button", { name: "Connect" })).toBeDisabled();

    await user.click(within(view).getByRole("button", { name: "Start" }));
    const start = screen.getByRole("dialog", { name: "Start instance" });
    await user.click(within(start).getByRole("combobox", { name: "Capacity" }));
    await user.click(await screen.findByRole("option", { name: "CU_4" }));
    await user.click(within(start).getByRole("button", { name: "Start" }));
    expect(await screen.findByText("Instance app is starting.")).toBeInTheDocument();
    expect(oltpDailyState().stateChanges).toEqual([
      { name: "app", state: "stopped" },
      { name: "app", state: "running", capacity: "CU_4" },
    ]);
    expect(await within(view).findByText("CU_4")).toBeInTheDocument();
    expect(within(view).getByRole("button", { name: "Connect" })).toBeEnabled();
  });

  it("offers stop and backups only to CAN_MANAGE holders", async () => {
    seedInstance("app", { owner: "bob" });
    db.current.instanceAcls.app = [
      { principal: "bob", privileges: ["IS_OWNER"] },
      { principal: "ann", privileges: ["CAN_USE"] },
    ];
    const { user } = renderWithProviders(<DatabasesPage />, { url: `${URL}&itab=backups` });
    const view = await panel();
    expect(await within(view).findByText("Stopping and starting need CAN_MANAGE on the instance.")).toBeInTheDocument();
    expect(within(view).getByRole("button", { name: "Stop" })).toBeDisabled();
    expect(within(view).getByRole("button", { name: "Back up now" })).toBeDisabled();
    expect(within(view).getByRole("button", { name: "Connect" })).toBeEnabled();
    await user.click(within(view).getByRole("button", { name: "Connect" }));
    expect(await screen.findByRole("timer")).toBeInTheDocument();
  });

  it("lists backups and takes one now", async () => {
    seedInstance("app");
    seedBackup("app");
    const { user } = renderWithProviders(<DatabasesPage />, { url: `${URL}&itab=backups` });
    const view = await panel();
    const table = await within(view).findByRole("table", { name: "Backups of app" });
    expect(await within(table).findByText("scheduled")).toBeInTheDocument();
    expect(within(table).getByText("5.0 MB")).toBeInTheDocument();
    await user.click(within(view).getByRole("button", { name: "Back up now" }));
    expect(await screen.findByText("Backup of app started.")).toBeInTheDocument();
    expect(await within(table).findByText("manual")).toBeInTheDocument();
    expect(oltpDailyState().backups.app).toHaveLength(2);
  });
});
