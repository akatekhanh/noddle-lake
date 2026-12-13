import { screen, waitFor, within } from "@testing-library/react";
import { seedFakeBilling } from "@/test/msw/fake-billing";
import { renderWithProviders } from "@/test/render";
import { BillingPage } from "./billing-page";

const render = (url = "/account/billing") => renderWithProviders(<BillingPage />, { url, workspace: null });

describe("BillingPage (account)", () => {
  it("shows this cycle's rated amount and moves a trial to pay as you go after a payment method", async () => {
    const { user } = render();
    expect(await screen.findByText("$4.50")).toBeInTheDocument();
    const switchPlan = screen.getByRole("button", { name: "Switch to pay as you go" });
    expect(switchPlan).toBeDisabled();
    await user.click(screen.getByRole("button", { name: "Add payment method" }));
    expect(await screen.findByText("Payment method on file")).toBeInTheDocument();
    await waitFor(() => expect(screen.getByRole("button", { name: "Switch to pay as you go" })).toBeEnabled());
    await user.click(screen.getByRole("button", { name: "Switch to pay as you go" }));
    expect(await screen.findByText("Pay as you go from the next hour")).toBeInTheDocument();
  });

  it("lists invoices and opens one with its lines", async () => {
    const { user } = render("/account/billing?tab=invoices");
    const table = await screen.findByRole("table", { name: "Invoices" });
    const row = await within(table).findByRole("row", { name: /DEV-2026-10-0001/ });
    expect(within(row).getAllByText("$12.34").length).toBeGreaterThan(0);
    await user.click(row);
    const panel = await screen.findByRole("dialog", { name: "DEV-2026-10-0001" });
    expect(await within(panel).findByRole("table", { name: "Invoice lines" })).toBeInTheDocument();
    expect(within(panel).getByText("Amount due")).toBeInTheDocument();
  });

  it("creates and deletes a budget", async () => {
    const { user } = render("/account/billing?tab=budgets");
    await user.click(await screen.findByRole("button", { name: "New budget" }));
    const dialog = screen.getByRole("dialog", { name: "New budget" });
    await user.type(within(dialog).getByLabelText("Name"), "Monthly cap");
    await user.type(within(dialog).getByLabelText("Amount per month"), "250");
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    const row = await screen.findByRole("row", { name: /Monthly cap/ });
    expect(within(row).getByText("$250.00")).toBeInTheDocument();
    expect(within(row).getByText("50%, 80%, 100%")).toBeInTheDocument();
    await user.click(within(row).getByRole("button", { name: "Delete" }));
    await user.click(within(screen.getByRole("dialog", { name: "Delete this budget?" })).getByRole("button", { name: "Delete" }));
    await waitFor(() => expect(screen.queryByRole("row", { name: /Monthly cap/ })).not.toBeInTheDocument());
  });

  it("shows a reached hard cap on its budget", async () => {
    seedFakeBilling((s) => {
      s.budgets = [
        { id: "b-1", name: "Team cap", scope_kind: "account", scope_value: null, amount_micros: 10_000_000, thresholds: [100], hard_cap: true, spent_micros: 12_000_000, capped: true, created_by: "admin", updated_at: 0 },
      ];
    });
    render("/account/billing?tab=budgets");
    const row = await screen.findByRole("row", { name: /Team cap/ });
    expect(within(row).getByText("hard cap reached")).toBeInTheDocument();
    expect(within(row).getByText(/New compute starts in this scope are refused/)).toBeInTheDocument();
  });

  it("offers only the plan, payment method, invoices and credits while suspended", async () => {
    seedFakeBilling((s) => {
      s.suspendedFor = "trial_ended";
    });
    render("/account/billing?tab=budgets");
    expect(await screen.findByText("This account is suspended")).toBeInTheDocument();
    const tabs = screen.getAllByRole("tab").map((t) => t.textContent);
    expect(tabs).toEqual(["Overview", "Invoices", "Credits"]);
    expect(screen.queryByRole("button", { name: "New budget" })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Add payment method" })).toBeInTheDocument();
  });
});
