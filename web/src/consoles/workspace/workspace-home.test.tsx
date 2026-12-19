import { screen, within } from "@testing-library/react";
import { caller } from "@/test/msw/fake-metastore";
import { renderWithProviders } from "@/test/render";
import { recordRecent } from "@/components/kit";
import { WorkspaceHome } from "./workspace-home";
import { WorkspaceShell } from "./workspace-shell";

describe("WorkspaceHome", () => {
  beforeEach(() => {
    caller.principal = "root";
    window.localStorage.clear();
  });

  it("offers the product's areas, the caller's workspaces and a Home nav link", async () => {
    renderWithProviders(
      <WorkspaceShell workspace="default">
        <WorkspaceHome />
      </WorkspaceShell>,
      { url: "/w/default", workspace: null, principal: "root" },
    );
    expect(await screen.findByRole("heading", { name: "default", level: 1 })).toBeInTheDocument();
    const start = screen.getByRole("navigation", { name: /areas$/ });
    expect(within(start).getByRole("link", { name: /^Catalog/ })).toHaveAttribute("href", "/w/default/catalog");
    expect(screen.getByText("Nothing opened yet")).toBeInTheDocument();
    expect(await screen.findByRole("link", { name: /^default/ })).toHaveAttribute("aria-current", "page");
    const home = screen.getAllByRole("link", { name: "Home" })[0]!;
    expect(home).toHaveAttribute("href", "/w/default");
    expect(home).toHaveAttribute("aria-current", "page");
  });

  it("lists recently opened pages of this console", async () => {
    recordRecent("ws.-.root.default", { href: "/w/default/catalog/main", label: "main", kind: "Catalog", area: "catalog" });
    renderWithProviders(
      <WorkspaceShell workspace="default">
        <WorkspaceHome />
      </WorkspaceShell>,
      { url: "/w/default", workspace: null, principal: "root" },
    );
    const card = (await screen.findByRole("heading", { name: /Jump back in/ })).closest("section")!;
    expect(await within(card).findByRole("link", { name: /main/ })).toHaveAttribute("href", "/w/default/catalog/main");
  });
});
