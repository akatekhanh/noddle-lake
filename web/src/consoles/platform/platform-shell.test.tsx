import { screen } from "@testing-library/react";
import { platformCaller } from "@/test/msw/fake-tenancy";
import { renderWithProviders } from "@/test/render";
import { PlatformShell } from "./platform-shell";

describe("PlatformShell", () => {
  it("has its own nav and user menu and no way into an account or workspace console", async () => {
    const { user } = renderWithProviders(<PlatformShell principal="staff">platform body</PlatformShell>, { url: "/platform/accounts", workspace: null });
    expect(await screen.findByText("platform body")).toBeInTheDocument();
    expect(screen.getAllByRole("link", { name: "Accounts" })[0]).toHaveAttribute("href", "/platform/accounts");
    expect(screen.queryByRole("button", { name: /^Workspace:|^Console:/ })).not.toBeInTheDocument();
    await user.click(screen.getAllByRole("button", { name: "Signed in as staff" })[0]!);
    expect(await screen.findByText("Platform admin")).toBeInTheDocument();
    expect(screen.queryByRole("link", { name: /Account console/ })).not.toBeInTheDocument();
  });

  it("shows a calm page instead of the console to a name that is not a platform admin", async () => {
    platformCaller.principal = "alice";
    renderWithProviders(<PlatformShell principal="alice">platform body</PlatformShell>, { url: "/platform/accounts", workspace: null });
    expect(await screen.findByText("Not a platform admin")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Sign in as someone else" })).toBeInTheDocument();
    expect(screen.queryByText("platform body")).not.toBeInTheDocument();
  });
});
