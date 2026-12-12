import { screen, within } from "@testing-library/react";
import { ruleSetName } from "@/lib/api/endpoints/identity-objects";
import { db, testAccount } from "@/test/msw/fake-db";
import { groupId } from "@/test/msw/fake-account";
import { changeRuleSetElsewhere, identity, seedServicePrincipal, seedUser } from "@/test/msw/fake-identity";
import { caller } from "@/test/msw/fake-metastore";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import { IdentityPage } from "./identity-page";

const ACCOUNT = testAccount().id;

function open(url: string) {
  return renderWithProviders(<IdentityPage />, { url, workspace: null, principal: "root" });
}

describe("Account console > Identity (users, service principals, roles)", () => {
  beforeEach(() => {
    caller.principal = "root";
  });

  it("adds a user and deactivates one after a confirmation", async () => {
    seedUser("carol@example.com");
    const { user } = open("/account/identity");
    expect(await screen.findByRole("row", { name: /carol@example.com/ })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Add user" }));
    const dialog = screen.getByRole("dialog", { name: "Add user" });
    await user.type(within(dialog).getByLabelText("Email"), "dave");
    await user.click(within(dialog).getByRole("button", { name: "Add user" }));
    expect(within(dialog).getByText("Enter the user's email address.")).toBeInTheDocument();
    await user.type(within(dialog).getByLabelText("Email"), "@example.com");
    await user.click(within(dialog).getByRole("button", { name: "Add user" }));
    expect(await screen.findByText("User dave@example.com added.")).toBeInTheDocument();
    expect(await screen.findByRole("row", { name: /dave@example.com/ })).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Deactivate carol@example.com" }));
    const confirm = screen.getByRole("dialog", { name: "Deactivate user" });
    expect(confirm).toHaveTextContent("grants and ownerships stay");
    await user.click(within(confirm).getByRole("button", { name: "Deactivate" }));
    expect(await screen.findByText("carol@example.com deactivated.")).toBeInTheDocument();
    expect(identity.current.users[0]!.active).toBe(false);
    expect(await within(screen.getByRole("row", { name: /carol@example.com/ })).findByText("Deactivated")).toBeInTheDocument();
  });

  it("shows a new service-principal secret once, lists it without its value and revokes it", async () => {
    const sp = seedServicePrincipal("etl-bot");
    const { user } = open(`/account/identity?tab=service-principals&drawer=${sp.id}`);
    const panel = await screen.findByRole("dialog", { name: "etl-bot" });
    expect(await within(panel).findByText("No secrets")).toBeInTheDocument();
    await user.click(within(panel).getByRole("button", { name: "Generate secret" }));

    const shown = await screen.findByRole("dialog", { name: "New secret" });
    const value = identity.current.secrets[sp.id!]![0]!.value;
    expect(shown).toHaveTextContent("Shown once.");
    expect(shown).toHaveTextContent(value);
    expect(shown).toHaveTextContent(sp.applicationId!);
    await user.click(within(shown).getByRole("button", { name: "Done" }));
    expect(screen.queryByRole("dialog", { name: "New secret" })).not.toBeInTheDocument();

    const table = await within(panel).findByRole("table", { name: "Secrets of etl-bot" });
    expect(await within(table).findByText(`...${value.slice(-4)}`)).toBeInTheDocument();
    expect(document.body).not.toHaveTextContent(value);

    await user.click(within(table).getByRole("button", { name: `Revoke secret ${value.slice(-4)}` }));
    await user.click(within(screen.getByRole("dialog", { name: "Revoke secret" })).getByRole("button", { name: "Revoke" }));
    expect(await screen.findByText("Secret revoked.")).toBeInTheDocument();
    expect(identity.current.secrets[sp.id!]).toEqual([]);
  });

  it("creates a service principal and opens it", async () => {
    const { user } = open("/account/identity?tab=service-principals");
    await user.click(await screen.findByRole("button", { name: "Create service principal" }));
    const dialog = screen.getByRole("dialog", { name: "Create service principal" });
    await user.type(within(dialog).getByLabelText("Display name"), "deployer");
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    expect(await screen.findByText("Service principal deployer created.")).toBeInTheDocument();
    expect(currentUrl().searchParams.get("drawer")).toBe(identity.current.servicePrincipals[0]!.id);
    expect(await screen.findByRole("dialog", { name: "deployer" })).toBeInTheDocument();
  });

  it("grants SERVICE_PRINCIPAL_USER with the rule set's etag and recovers from a concurrent change", async () => {
    const sp = seedServicePrincipal("etl-bot");
    const name = ruleSetName.servicePrincipal(ACCOUNT, sp.applicationId!);
    const { user } = open(`/account/identity?tab=service-principals&drawer=${sp.id}`);
    const panel = await screen.findByRole("dialog", { name: "etl-bot" });
    await user.click(await within(panel).findByRole("tab", { name: "Roles" }));
    expect(await within(panel).findAllByText("Nobody holds it directly.")).toHaveLength(2);

    await user.click(within(panel).getByRole("combobox", { name: "Role" }));
    await user.click(await screen.findByRole("option", { name: "SERVICE_PRINCIPAL_USER" }));
    await user.type(within(panel).getByLabelText("Principal"), "carol");
    await user.click(within(panel).getByRole("button", { name: "Grant role" }));
    expect(await screen.findByText("SERVICE_PRINCIPAL_USER granted to carol.")).toBeInTheDocument();
    expect(identity.current.ruleSetWrites[0]).toEqual({ name, etag: "e0", grant_rules: [{ role: "SERVICE_PRINCIPAL_USER", principals: ["users/carol"] }] });

    // Someone else changes the rule set; the console still holds the old etag.
    changeRuleSetElsewhere(name, [
      { role: "SERVICE_PRINCIPAL_USER", principals: ["users/carol"] },
      { role: "SERVICE_PRINCIPAL_MANAGER", principals: ["groups/platform"] },
    ]);
    await user.type(within(panel).getByLabelText("Principal"), "dave");
    await user.click(within(panel).getByRole("button", { name: "Grant role" }));
    expect(await within(panel).findByText("Changed by someone else.")).toBeInTheDocument();
    const managers = await within(panel).findByLabelText("Holders of SERVICE_PRINCIPAL_MANAGER");
    expect(await within(managers).findByText("platform")).toBeInTheDocument();
    expect(identity.current.ruleSets[name]!.grant_rules).toHaveLength(2);

    // Applying the change again uses the fresh etag and keeps the other writer's rule.
    await user.click(within(panel).getByRole("button", { name: "Grant role" }));
    expect(await screen.findByText("SERVICE_PRINCIPAL_USER granted to dave.")).toBeInTheDocument();
    expect(identity.current.ruleSets[name]!.grant_rules).toEqual([
      { role: "SERVICE_PRINCIPAL_MANAGER", principals: ["groups/platform"] },
      { role: "SERVICE_PRINCIPAL_USER", principals: ["users/carol", "users/dave"] },
    ]);
  });

  it("edits GROUP_ASSUMER on a group's Roles tab", async () => {
    const id = groupId("analysts");
    const { user } = open(`/account/identity?tab=groups&drawer=${id}`);
    const panel = await screen.findByRole("dialog", { name: "analysts" });
    await user.click(await within(panel).findByRole("tab", { name: "Roles" }));
    expect(await within(panel).findByText(/Allows: change membership, delete the group/)).toBeInTheDocument();
    await user.click(within(panel).getByRole("combobox", { name: "Role" }));
    await user.click(await screen.findByRole("option", { name: "GROUP_ASSUMER" }));
    await user.type(within(panel).getByLabelText("Principal"), "erin");
    await user.click(within(panel).getByRole("button", { name: "Grant role" }));
    const holders = await within(panel).findByLabelText("Holders of GROUP_ASSUMER");
    expect(await within(holders).findByText("erin")).toBeInTheDocument();
    await user.click(within(holders).getByRole("button", { name: "Remove GROUP_ASSUMER from erin" }));
    expect(await screen.findByText("GROUP_ASSUMER removed from erin.")).toBeInTheDocument();
    expect(identity.current.ruleSets[ruleSetName.group(ACCOUNT, id)]!.grant_rules).toEqual([]);
    expect(db.current.groups).toContain("analysts");
  });
});
