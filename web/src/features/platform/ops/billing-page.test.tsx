import { screen, waitFor, within } from "@testing-library/react";
import { renderWithProviders } from "@/test/render";
import { PlatformBillingPage } from "./billing-page";

const render = (url = "/platform/billing") => renderWithProviders(<PlatformBillingPage />, { url, workspace: null, principal: "staff" });

describe("PlatformBillingPage", () => {
  it("lists accounts with their plan and month-to-date rated amount", async () => {
    render();
    const table = await screen.findByRole("table", { name: "Billing accounts" });
    const row = await within(table).findByRole("row", { name: /Acme/ });
    expect(within(row).getByText("Trial")).toBeInTheDocument();
    expect(within(row).getByText("$4.50")).toBeInTheDocument();
    expect(within(row).getByText("no payment method")).toBeInTheDocument();
  });

  it("issues a credit note on a finalized invoice instead of editing it", async () => {
    const { user } = render("/platform/billing?tab=invoices");
    const row = await screen.findByRole("row", { name: /DEV-2026-10-0001/ });
    await user.click(row);
    const panel = await screen.findByRole("dialog", { name: "DEV-2026-10-0001" });
    expect(within(panel).queryByRole("button", { name: "Adjust" })).not.toBeInTheDocument();
    await user.click(await within(panel).findByRole("button", { name: "Credit note" }));
    const dialog = screen.getByRole("dialog", { name: "Issue credit note" });
    await user.type(within(dialog).getByLabelText("Amount"), "2.34");
    await user.type(within(dialog).getByLabelText("Reason"), "Outage on the 3rd");
    await user.click(within(dialog).getByRole("button", { name: "Issue" }));
    expect(await screen.findByText("Credit note issued")).toBeInTheDocument();
    expect(await within(panel).findByText(/Outage on the 3rd/)).toBeInTheDocument();
  });

  it("creates a new price version from the latest one", async () => {
    const { user } = render("/platform/billing?tab=prices");
    expect(await screen.findByRole("row", { name: /standard/ })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "New version" }));
    const dialog = screen.getByRole("dialog", { name: "New price version" });
    const price = within(dialog).getByRole("textbox", { name: /per unit/ });
    await user.clear(price);
    await user.type(price, "0.12");
    await user.click(within(dialog).getByRole("button", { name: "Create version" }));
    expect(await screen.findByText("standard v2 created")).toBeInTheDocument();
    await waitFor(() => expect(screen.getAllByRole("row", { name: /standard/ })).toHaveLength(2));
  });

  it("runs a billing pass on demand", async () => {
    const { user } = render();
    await user.click(screen.getByRole("button", { name: "Run billing now" }));
    expect(await screen.findByText("Billing pass done")).toBeInTheDocument();
  });
});
