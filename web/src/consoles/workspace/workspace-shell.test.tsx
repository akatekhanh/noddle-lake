import { screen } from "@testing-library/react";
import { db } from "@/test/msw/fake-db";
import { caller } from "@/test/msw/fake-metastore";
import { renderWithProviders } from "@/test/render";
import { WorkspaceShell } from "./workspace-shell";

describe("WorkspaceShell", () => {
  it("renders the area for a member, with workspace-rooted nav and calls", async () => {
    caller.principal = "root";
    const { user } = renderWithProviders(<WorkspaceShell workspace="default">area body</WorkspaceShell>, {
      url: "/w/default/catalog/sales",
      workspace: null,
    });
    expect(await screen.findByText("area body")).toBeInTheDocument();
    const catalogLink = screen.getAllByRole("link", { name: "Catalog" })[0]!;
    expect(catalogLink).toHaveAttribute("href", "/w/default/catalog");
    expect(catalogLink).toHaveAttribute("aria-current", "page");
    for (const label of ["SQL", "Jobs", "Databases", "Settings"]) expect(screen.getAllByRole("link", { name: label }).length).toBeGreaterThan(0);
    // Account-level calls never carry the route's workspace; only the
    // product lookup (getCurrentPrincipal as the calling workspace) does.
    const scoped = db.current.requests.filter((r) => r.workspace !== "-");
    expect(scoped.every((r) => r.path === "/api/1.0/lake/me" && r.workspace === "default")).toBe(true);

    await user.click(screen.getAllByRole("button", { name: "Workspace: default" })[0]!);
    expect(await screen.findByRole("menuitem", { name: "Account console" })).toHaveAttribute("href", "/account");
  });

  it("persists the collapsed sidebar", async () => {
    const { user } = renderWithProviders(<WorkspaceShell workspace="default">x</WorkspaceShell>, { url: "/w/default/catalog", workspace: null });
    await user.click(screen.getAllByRole("button", { name: "Collapse sidebar" })[0]!);
    expect(window.localStorage.getItem("lake.sidebar.collapsed")).toBe("1");
    expect(screen.getByRole("complementary", { name: "Sidebar" }).className).toContain("w-[52px]");
  });

  it("refuses a workspace the caller is not a member of", async () => {
    renderWithProviders(<WorkspaceShell workspace="secret">area body</WorkspaceShell>, { url: "/w/secret/catalog", workspace: null });
    expect(await screen.findByText("You are not a member of secret")).toBeInTheDocument();
    expect(screen.queryByText("area body")).not.toBeInTheDocument();
    expect(screen.queryByRole("menuitem", { name: "Account console" })).not.toBeInTheDocument();
  });
});
