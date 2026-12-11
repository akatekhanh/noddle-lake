import { screen, within } from "@testing-library/react";
import { db, TEST_WORKSPACE } from "@/test/msw/fake-db";
import { caller } from "@/test/msw/fake-metastore";
import { renderWithProviders } from "@/test/render";
import { SettingsPage } from "./settings-page";

describe("SettingsPage", () => {
  it("lets a workspace admin manage members", async () => {
    db.current.members[TEST_WORKSPACE.id] = [{ principal: "ann", roles: ["WORKSPACE_ADMIN"] }];
    const { user } = renderWithProviders(<SettingsPage />, { workspace: { ...TEST_WORKSPACE, level: "WORKSPACE_ADMIN" } });
    expect(await screen.findByRole("row", { name: /ann/ })).toBeInTheDocument();
    await user.type(screen.getByLabelText("User or group"), "analysts");
    await user.click(screen.getByRole("button", { name: "Add" }));
    expect(await screen.findByRole("row", { name: /analysts/ })).toBeInTheDocument();
  });

  it("shows members read-only to a member", async () => {
    caller.principal = "bob";
    db.current.members[TEST_WORKSPACE.id] = [
      { principal: "ann", roles: ["WORKSPACE_ADMIN"] },
      { principal: "bob", roles: ["MEMBER"] },
    ];
    renderWithProviders(<SettingsPage />, { principal: "bob", workspace: { ...TEST_WORKSPACE, level: "MEMBER" } });
    const row = await screen.findByRole("row", { name: /ann/ });
    expect(within(row).getByText("Workspace admin")).toBeInTheDocument();
    expect(screen.getByText(/Only workspace admins can change them/)).toBeInTheDocument();
    expect(screen.queryByLabelText("User or group")).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /Remove/ })).not.toBeInTheDocument();
  });
});
