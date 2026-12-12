import { screen, within } from "@testing-library/react";
import { db, seedAuditEvent, TEST_WORKSPACE } from "@/test/msw/fake-db";
import { caller } from "@/test/msw/fake-metastore";
import { currentUrl } from "@/test/navigation-mock";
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

  it("shows a workspace admin this workspace's audit log, without a workspace filter", async () => {
    db.current.members[TEST_WORKSPACE.id] = [{ principal: "ann", roles: ["WORKSPACE_ADMIN"] }];
    seedAuditEvent({ principal: "bob", action: "submitJob", service: "jobs", method: "POST", path: "/api/1.0/lake/jobs" });
    seedAuditEvent({ principal: "eve", workspace_id: crypto.randomUUID() });
    const { user } = renderWithProviders(<SettingsPage />, { url: "/w/default/settings", workspace: { ...TEST_WORKSPACE, level: "WORKSPACE_ADMIN" } });
    await user.click(await screen.findByRole("tab", { name: "Audit log" }));
    expect(currentUrl().searchParams.get("tab")).toBe("audit");
    const row = await screen.findByRole("row", { name: /submitJob/ });
    expect(within(row).getByText("bob")).toBeInTheDocument();
    expect(screen.queryByRole("row", { name: /eve/ })).not.toBeInTheDocument();
    expect(screen.queryByRole("combobox", { name: "Workspace" })).not.toBeInTheDocument();
    expect(screen.queryByRole("columnheader", { name: "Workspace" })).not.toBeInTheDocument();
    expect(db.current.requests.some((r) => r.path === `/api/1.0/lake/workspaces/${TEST_WORKSPACE.id}/audit-events`)).toBe(true);
    await user.click(row);
    expect(screen.getByRole("dialog", { name: "submitJob" })).toHaveTextContent("This action keeps no request parameters.");
  });

  it("hides the audit log from a member who is not an admin", async () => {
    caller.principal = "bob";
    db.current.members[TEST_WORKSPACE.id] = [{ principal: "bob", roles: ["MEMBER"] }];
    renderWithProviders(<SettingsPage />, { url: "/w/default/settings?tab=audit", principal: "bob", workspace: { ...TEST_WORKSPACE, level: "MEMBER" } });
    expect(await screen.findByRole("row", { name: /bob/ })).toBeInTheDocument();
    expect(screen.queryByRole("tab", { name: "Audit log" })).not.toBeInTheDocument();
    expect(screen.queryByRole("table", { name: "Audit events" })).not.toBeInTheDocument();
    expect(db.current.requests.some((r) => r.path.endsWith("/audit-events"))).toBe(false);
  });

  it("renders a calm permission state when the server refuses the audit log", async () => {
    caller.principal = "bob";
    db.current.members[TEST_WORKSPACE.id] = [{ principal: "bob", roles: ["MEMBER"] }];
    renderWithProviders(<SettingsPage />, { url: "/w/default/settings?tab=audit", principal: "bob", workspace: { ...TEST_WORKSPACE, level: "WORKSPACE_ADMIN" } });
    expect(await screen.findByText("The audit log is for admins")).toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });
});
