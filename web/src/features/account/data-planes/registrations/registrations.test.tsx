import { screen, within } from "@testing-library/react";
import { db, testAccount } from "@/test/msw/fake-db";
import { caller } from "@/test/msw/fake-metastore";
import { renderWithProviders } from "@/test/render";
import { DataPlanesPage } from "../data-planes-page";

const render = () => renderWithProviders(<DataPlanesPage />, { url: "/account/data-planes", workspace: null, principal: "root" });

describe("Data plane registrations (tenancy.data_planes)", () => {
  beforeEach(() => {
    caller.principal = "root";
  });

  it("lists the managed data plane read-only in a saas account", async () => {
    render();
    const agents = await screen.findByRole("table", { name: "Agents of managed" });
    const row = within(agents).getByRole("row", { name: /agent-1/ });
    expect(within(row).getByText("Connected")).toBeInTheDocument();
    expect(within(row).queryByRole("button", { name: /Revoke/ })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Register data plane" })).not.toBeInTheDocument();
    expect(await screen.findByText(/Customer data planes are for hybrid accounts/)).toBeInTheDocument();
  });

  it("registers a customer data plane, adds an agent and revokes one after confirmation", async () => {
    db.current.account = testAccount({ deployment_mode: "hybrid" });
    db.current.dataPlaneRegistrations = [];
    const { user } = render();
    await user.click(await screen.findByRole("button", { name: "Register data plane" }));
    const dialog = screen.getByRole("dialog", { name: "Register data plane" });
    await user.type(within(dialog).getByLabelText("Name"), "eu-prod");
    await user.type(within(dialog).getByLabelText("First agent identity"), "agent-eu-1");
    await user.type(within(dialog).getByLabelText("AI gateway URL"), "not a url");
    await user.click(within(dialog).getByRole("button", { name: "Register" }));
    expect(within(dialog).getAllByText("Enter an http(s) URL, or leave it empty.")).toHaveLength(1);
    await user.clear(within(dialog).getByLabelText("AI gateway URL"));
    await user.type(within(dialog).getByLabelText("Query gateway URL"), "https://gw.eu.example.com");
    await user.type(within(dialog).getByLabelText("AI gateway URL"), "https://ai.eu.example.com");
    await user.click(within(dialog).getByRole("button", { name: "Register" }));
    expect(await screen.findByText("Data plane eu-prod registered.")).toBeInTheDocument();
    expect(db.current.dataPlaneRegistrations[0]).toMatchObject({ gateway_url: "https://gw.eu.example.com", ai_gateway_url: "https://ai.eu.example.com" });
    expect(await screen.findByText(/AI gateway https:\/\/ai\.eu\.example\.com/)).toBeInTheDocument();
    const agents = await screen.findByRole("table", { name: "Agents of eu-prod" });
    expect(within(agents).getByRole("row", { name: /agent-eu-1/ })).toHaveTextContent("Not connected");

    await user.click(screen.getByRole("button", { name: "Add agent to eu-prod" }));
    const add = screen.getByRole("dialog", { name: "Add agent" });
    await user.type(within(add).getByLabelText("Agent identity"), "agent-eu-2");
    await user.click(within(add).getByRole("button", { name: "Add" }));
    expect(await screen.findByText("Agent agent-eu-2 added to eu-prod.")).toBeInTheDocument();
    expect(await within(agents).findByRole("row", { name: /agent-eu-2/ })).toBeInTheDocument();

    await user.click(within(agents).getByRole("button", { name: "Revoke agent-eu-1" }));
    const confirm = screen.getByRole("dialog", { name: "Revoke agent" });
    expect(confirm).toHaveTextContent("never accepted again");
    expect(db.current.dataPlaneRegistrations[0]!.agents[0]!.revoked).toBe(false);
    await user.click(within(confirm).getByRole("button", { name: "Revoke" }));
    expect(await screen.findByText("Agent agent-eu-1 revoked.")).toBeInTheDocument();
    expect(db.current.dataPlaneRegistrations[0]!.agents[0]!.revoked).toBe(true);
    expect(await within(agents).findByText("Revoked")).toBeInTheDocument();
  });
});
