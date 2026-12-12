import { screen, within } from "@testing-library/react";
import { db } from "@/test/msw/fake-db";
import { groupId } from "@/test/msw/fake-account";
import { identity, seedServicePrincipal, seedUser } from "@/test/msw/fake-identity";
import { caller } from "@/test/msw/fake-metastore";
import { renderWithProviders } from "@/test/render";
import { IdentityPage } from "./identity-page";

const PATCH_OP = "urn:ietf:params:scim:api:messages:2.0:PatchOp";
const ADMIN = [{ value: "account_admin" as const }];

function rolePatch(op: "add" | "remove") {
  return { schemas: [PATCH_OP], Operations: [{ op, path: "roles", value: [{ value: "account_admin" }] }] };
}

function open(url: string) {
  return renderWithProviders(<IdentityPage />, { url, workspace: null, principal: "root" });
}

describe("Account console > Identity > account admin role (AC-ID-03)", () => {
  beforeEach(() => {
    caller.principal = "root";
  });

  it("flags user account admins and gives, removes and refuses removing the last one", async () => {
    const carol = seedUser("carol@example.com", { roles: ADMIN });
    const dave = seedUser("dave@example.com");
    const { user } = open("/account/identity");

    const carolRow = await screen.findByRole("row", { name: /carol@example.com/ });
    expect(within(carolRow).getByText("Account admin")).toBeInTheDocument();
    expect(within(screen.getByRole("row", { name: /dave@example.com/ })).queryByText("Account admin")).not.toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Make account admin: dave@example.com" }));
    const make = screen.getByRole("dialog", { name: "Make account admin" });
    await user.click(within(make).getByRole("button", { name: "Make account admin" }));
    expect(await screen.findByText("dave@example.com is now an account admin.")).toBeInTheDocument();
    expect(identity.current.scimPatches.at(-1)).toEqual({ resource: `Users/${dave.id}`, body: rolePatch("add") });
    expect(await within(screen.getByRole("row", { name: /dave@example.com/ })).findByText("Account admin")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Remove account admin: carol@example.com" }));
    const remove = screen.getByRole("dialog", { name: "Remove account admin" });
    await user.click(within(remove).getByRole("button", { name: "Remove" }));
    expect(await screen.findByText("carol@example.com is no longer an account admin.")).toBeInTheDocument();
    expect(identity.current.scimPatches.at(-1)).toEqual({ resource: `Users/${carol.id}`, body: rolePatch("remove") });
    expect(identity.current.users.find((u) => u.id === carol.id)!.roles).toEqual([]);

    // dave is now the only account admin: the server refuses and its message shows in the dialog.
    await user.click(await screen.findByRole("button", { name: "Remove account admin: dave@example.com" }));
    const last = screen.getByRole("dialog", { name: "Remove account admin" });
    await user.click(within(last).getByRole("button", { name: "Remove" }));
    expect(await within(last).findByText(/at least one account admin/)).toBeInTheDocument();
    expect(identity.current.users.find((u) => u.id === dave.id)!.roles).toEqual(ADMIN);
  });

  it("gives and removes account admin on a service principal from its slide-over", async () => {
    const sp = seedServicePrincipal("etl-bot", { roles: ADMIN });
    seedUser("carol@example.com", { roles: ADMIN });
    const { user } = open("/account/identity?tab=service-principals");
    const row = await screen.findByRole("row", { name: /etl-bot/ });
    expect(within(row).getByText("Account admin")).toBeInTheDocument();

    await user.click(row);
    const panel = await screen.findByRole("dialog", { name: "etl-bot" });
    await user.click(within(panel).getByRole("button", { name: "Remove account admin" }));
    await user.click(within(screen.getByRole("dialog", { name: "Remove account admin" })).getByRole("button", { name: "Remove" }));
    expect(await screen.findByText("etl-bot is no longer an account admin.")).toBeInTheDocument();
    expect(identity.current.scimPatches.at(-1)).toEqual({ resource: `ServicePrincipals/${sp.id}`, body: rolePatch("remove") });
    expect(within(panel).queryByText("Account admin")).not.toBeInTheDocument();

    await user.click(await within(panel).findByRole("button", { name: "Make account admin" }));
    await user.click(within(screen.getByRole("dialog", { name: "Make account admin" })).getByRole("button", { name: "Make account admin" }));
    expect(await screen.findByText("etl-bot is now an account admin.")).toBeInTheDocument();
    expect(identity.current.scimPatches.at(-1)).toEqual({ resource: `ServicePrincipals/${sp.id}`, body: rolePatch("add") });
    expect(await within(panel).findByText("Account admin")).toBeInTheDocument();
  });

  it("gives and removes account admin on a group without touching its members", async () => {
    const id = groupId("analysts");
    seedUser("carol@example.com", { roles: ADMIN });
    const { user } = open(`/account/identity?tab=groups&drawer=${id}`);
    const panel = await screen.findByRole("dialog", { name: "analysts" });
    const members = db.current.groupMembers.analysts ?? [];

    await user.click(await within(panel).findByRole("button", { name: "Make account admin" }));
    const make = screen.getByRole("dialog", { name: "Make account admin" });
    expect(make).toHaveTextContent("Every member of analysts becomes an account admin");
    await user.click(within(make).getByRole("button", { name: "Make account admin" }));
    expect(await screen.findByText("Members of analysts are now account admins.")).toBeInTheDocument();
    expect(identity.current.scimPatches.at(-1)).toEqual({ resource: `Groups/${id}`, body: rolePatch("add") });
    expect(await within(panel).findByText("Account admin")).toBeInTheDocument();
    expect(await within(screen.getByRole("row", { name: /analysts/, hidden: true })).findByText("Account admin")).toBeInTheDocument();
    expect(db.current.groupMembers.analysts ?? []).toEqual(members);

    await user.click(within(panel).getByRole("button", { name: "Remove account admin" }));
    await user.click(within(screen.getByRole("dialog", { name: "Remove account admin" })).getByRole("button", { name: "Remove" }));
    expect(await screen.findByText("analysts no longer makes its members account admins.")).toBeInTheDocument();
    expect(identity.current.scimPatches.at(-1)).toEqual({ resource: `Groups/${id}`, body: rolePatch("remove") });
    expect(identity.current.accountAdminGroups).toEqual([]);
  });
});
