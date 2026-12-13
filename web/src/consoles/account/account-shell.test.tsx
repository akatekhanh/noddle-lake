import { screen } from "@testing-library/react";
import { seedFakeBilling } from "@/test/msw/fake-billing";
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

  it("keeps only Billing for an account suspended by billing", async () => {
    caller.principal = "root";
    seedFakeBilling((s) => {
      s.suspendedFor = "trial_ended";
    });
    renderWithProviders(<AccountShell>admin body</AccountShell>, { url: "/account/workspaces", workspace: null, principal: "root" });
    expect(await screen.findByText("This account is suspended")).toBeInTheDocument();
    expect(screen.getByText("Unavailable while the account is suspended")).toBeInTheDocument();
    expect(screen.queryByText("admin body")).not.toBeInTheDocument();
    expect(screen.getAllByRole("link", { name: "Billing" }).length).toBeGreaterThan(0);
    expect(screen.queryByRole("link", { name: "Workspaces" })).not.toBeInTheDocument();
  });

  it("shows the Billing area itself while suspended", async () => {
    caller.principal = "root";
    seedFakeBilling((s) => {
      s.suspendedFor = "billing";
    });
    renderWithProviders(<AccountShell>billing body</AccountShell>, { url: "/account/billing", workspace: null, principal: "root" });
    expect(await screen.findByText("billing body")).toBeInTheDocument();
    expect(screen.getByText(/An invoice is more than 30 days overdue/)).toBeInTheDocument();
  });
});
