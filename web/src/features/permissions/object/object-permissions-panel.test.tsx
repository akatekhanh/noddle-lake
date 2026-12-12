import { screen, within } from "@testing-library/react";
import { db, TEST_WORKSPACE } from "@/test/msw/fake-db";
import { caller } from "@/test/msw/fake-metastore";
import { permissions, seedObjectAcl } from "@/test/msw/fake-permissions";
import { renderWithProviders } from "@/test/render";
import { withoutDirect } from "./acl-model";
import { ObjectPermissionsPanel } from "./object-permissions-panel";

describe("ObjectPermissionsPanel", () => {
  beforeEach(() => {
    db.current.members[TEST_WORKSPACE.id] = [{ principal: "ann", roles: ["WORKSPACE_ADMIN"] }];
  });

  it("shows direct entries and inherited ones with their source", async () => {
    seedObjectAcl("secret-scopes", "s1", [{ principal: "ann", level: "MANAGE" }, { principal: "bob", level: "READ" }], [
      { principal: "carol", level: "WRITE", from: "secret-scopes/parent" },
    ]);
    renderWithProviders(<ObjectPermissionsPanel objectType="secret-scopes" objectId="s1" objectLabel="secret scope s1" manageLevel="MANAGE" />, {
      url: "/w/default/settings",
    });
    const admins = await screen.findByRole("row", { name: /admins/ });
    expect(admins).toHaveTextContent("from workspace admins");
    expect(within(admins).getByText("MANAGE")).toBeInTheDocument();
    expect(within(admins).queryByRole("button", { name: /Remove/ })).not.toBeInTheDocument();
    expect(screen.getByRole("row", { name: /carol/ })).toHaveTextContent("from secret scopes parent");
    expect(await screen.findByText("Levels: READ < WRITE < MANAGE. Inherited entries come from workspace admins or a parent object and are changed there.")).toBeInTheDocument();
  });

  it("adds with PATCH and removes with a PUT that keeps every other direct entry", async () => {
    seedObjectAcl("compute-policies", "p1", [{ principal: "bob", level: "CAN_USE" }, { principal: "carol", level: "CAN_USE" }]);
    const { user } = renderWithProviders(<ObjectPermissionsPanel objectType="compute-policies" objectId="p1" objectLabel="compute policy p1" />, {
      url: "/w/default/settings",
    });
    await user.click(await screen.findByRole("button", { name: "Grant" }));
    const grant = screen.getByRole("dialog", { name: "Grant access" });
    await user.type(within(grant).getByLabelText("Principal"), "dave");
    await user.click(within(grant).getByRole("button", { name: "Grant" }));
    expect(await screen.findByRole("row", { name: /dave/ })).toBeInTheDocument();
    expect(permissions.current.writes[0]).toMatchObject({ method: "PATCH", body: { access_control_list: [{ principal: "dave", level: "CAN_USE" }] } });

    await user.click(within(screen.getByRole("row", { name: /bob/ })).getByRole("button", { name: "Remove CAN_USE from bob" }));
    const confirm = screen.getByRole("dialog", { name: "Remove access" });
    expect(confirm).toHaveTextContent("Every other direct entry is sent again unchanged");
    await user.click(within(confirm).getByRole("button", { name: "Remove" }));
    expect(await screen.findAllByText("Privileges updated.")).toHaveLength(2);
    expect(permissions.current.writes[1]).toEqual({
      method: "PUT",
      key: "compute-policies/p1",
      body: { access_control_list: [{ principal: "carol", level: "CAN_USE" }, { principal: "dave", level: "CAN_USE" }] },
    });
    expect(screen.queryByRole("row", { name: /bob/ })).not.toBeInTheDocument();
  });

  it("renders a calm no-permission state without the manage level", async () => {
    caller.principal = "bob";
    db.current.members[TEST_WORKSPACE.id] = [{ principal: "bob", roles: ["MEMBER"] }];
    renderWithProviders(<ObjectPermissionsPanel objectType="tokens" objectId={TEST_WORKSPACE.id} objectLabel="tokens" />, { url: "/w/default/settings", principal: "bob" });
    expect(await screen.findByText(/needs CAN_MANAGE on it/)).toBeInTheDocument();
  });

  it("never sends IS_OWNER in a PUT body", () => {
    const body = withoutDirect(
      {
        object_type: "jobs",
        object_id: "j1",
        access_control_list: [
          { principal: "ann", all_permissions: [{ permission_level: "IS_OWNER", inherited: false }] },
          { principal: "bob", all_permissions: [{ permission_level: "CAN_VIEW", inherited: false }, { permission_level: "CAN_MANAGE", inherited: true }] },
        ],
      },
      "nobody",
      "CAN_VIEW",
    );
    expect(body).toEqual({ access_control_list: [{ principal: "bob", permission_level: "CAN_VIEW" }] });
  });
});
