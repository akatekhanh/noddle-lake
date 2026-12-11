import { screen, within } from "@testing-library/react";
import { db, TEST_WORKSPACE } from "@/test/msw/fake-db";
import { caller } from "@/test/msw/fake-metastore";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import { WorkspacesPage } from "./workspaces-page";

describe("WorkspacesPage", () => {
  beforeEach(() => {
    caller.principal = "root";
  });

  it("lists every workspace with member counts and creates one", async () => {
    db.current.members[TEST_WORKSPACE.id] = [
      { principal: "ann", roles: ["MEMBER"] },
      { principal: "root", roles: ["WORKSPACE_ADMIN"] },
    ];
    const { user } = renderWithProviders(<WorkspacesPage />, { url: "/account/workspaces", workspace: null, principal: "root" });
    const row = await screen.findByRole("row", { name: /default/ });
    expect(within(row).getByText("2")).toBeInTheDocument();
    expect(within(row).getByText("1")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Create workspace" }));
    await user.type(screen.getByLabelText("Name"), "sales");
    await user.click(screen.getByRole("button", { name: "Create" }));
    expect(await screen.findByText("Workspace sales created.")).toBeInTheDocument();
    expect(await screen.findByRole("row", { name: /sales/ })).toBeInTheDocument();
    expect(screen.getAllByRole("link", { name: "Open" })[0]).toHaveAttribute("href", "/w/default/catalog");
  });

  it("adds a member, changes a level and removes a member in the workspace slide-over", async () => {
    db.current.members[TEST_WORKSPACE.id] = [{ principal: "root", roles: ["WORKSPACE_ADMIN"] }];
    const { user } = renderWithProviders(<WorkspacesPage />, { url: "/account/workspaces", workspace: null, principal: "root" });
    await user.click(await screen.findByText("default"));
    expect(currentUrl().searchParams.get("drawer")).toBe(TEST_WORKSPACE.id);
    const panel = await screen.findByRole("dialog", { name: "default" });
    expect(await within(panel).findByRole("row", { name: /root/ })).toBeInTheDocument();

    await user.type(within(panel).getByLabelText("User or group"), "bob");
    await user.click(within(panel).getByRole("button", { name: "Add" }));
    expect(await screen.findByText("bob added to default as member.")).toBeInTheDocument();
    expect(db.current.members[TEST_WORKSPACE.id]).toContainEqual({ principal: "bob", roles: ["MEMBER"] });

    await user.click(within(panel).getByRole("combobox", { name: "Level of bob" }));
    await user.click(await screen.findByRole("option", { name: "Workspace admin" }));
    expect(await screen.findByText("bob is now workspace admin.")).toBeInTheDocument();
    expect(db.current.members[TEST_WORKSPACE.id]!.find((m) => m.principal === "bob")!.roles).toContain("WORKSPACE_ADMIN");

    await user.click(within(panel).getByRole("button", { name: "Remove bob" }));
    const confirm = screen.getByRole("dialog", { name: "Remove member" });
    expect(confirm).toHaveTextContent("is removed from default");
    await user.click(within(confirm).getByRole("button", { name: "Remove" }));
    expect(await screen.findByText("bob removed from default.")).toBeInTheDocument();
    expect(db.current.members[TEST_WORKSPACE.id]!.some((m) => m.principal === "bob")).toBe(false);
  });

  it("lists the members of a workspace the account admin is not a member of", async () => {
    db.current.members[TEST_WORKSPACE.id] = [{ principal: "ann", roles: ["WORKSPACE_ADMIN"] }];
    const { user } = renderWithProviders(<WorkspacesPage />, { url: `/account/workspaces?drawer=${TEST_WORKSPACE.id}`, workspace: null, principal: "root" });
    const panel = await screen.findByRole("dialog", { name: "default" });
    expect(await within(panel).findByRole("row", { name: /ann/ })).toBeInTheDocument();
    expect(within(panel).queryByText("Member list hidden")).not.toBeInTheDocument();
    await user.type(within(panel).getByLabelText("User or group"), "carl");
    await user.click(within(panel).getByRole("button", { name: "Add" }));
    expect(await within(panel).findByRole("row", { name: /carl/ })).toBeInTheDocument();
    expect(within(panel).getByRole("row", { name: /ann/ })).toBeInTheDocument();
  });
});
