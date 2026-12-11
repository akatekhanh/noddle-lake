import { screen } from "@testing-library/react";
import { caller } from "@/test/msw/fake-metastore";
import { renderWithProviders } from "@/test/render";
import { AccountShell } from "./account-shell";

describe("AccountShell", () => {
  it("shows the account console to account admins", async () => {
    caller.principal = "root";
    renderWithProviders(<AccountShell>admin body</AccountShell>, { url: "/account/workspaces", workspace: null, principal: "root" });
    expect(await screen.findByText("admin body")).toBeInTheDocument();
    expect(screen.getAllByRole("link", { name: "Workspaces" })[0]).toHaveAttribute("aria-current", "page");
    expect(screen.getAllByRole("link", { name: "Identity" }).length).toBeGreaterThan(0);
    expect(screen.getAllByRole("link", { name: "Data planes" }).length).toBeGreaterThan(0);
  });

  it("sends everyone else back to their workspaces", async () => {
    renderWithProviders(<AccountShell>admin body</AccountShell>, { url: "/account", workspace: null });
    expect(await screen.findByText("The account console is for account admins")).toBeInTheDocument();
    expect(screen.queryByText("admin body")).not.toBeInTheDocument();
  });
});
