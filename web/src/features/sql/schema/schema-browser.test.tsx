import { screen, within } from "@testing-library/react";
import { BROWSE_ONLY_HINT } from "@/components/patterns";
import { seedCatalog, seedSchema, seedTable } from "@/test/msw/fake-db";
import { renderWithProviders } from "@/test/render";
import { SqlTree } from "./sql-tree";

function seed() {
  seedCatalog("sales");
  seedSchema("sales", "raw");
  seedTable("sales", "raw", "orders");
  // Listed through BROWSE only.
  Object.assign(seedTable("sales", "raw", "payroll", "hr-lead"), { browse_only: true });
  // Listed, owned by someone else, no grant: no SELECT (from effective permissions).
  seedTable("sales", "raw", "leads", "bob");
  Object.assign(seedCatalog("finance", "cfo"), { browse_only: true });
}

const item = (name: string) => screen.getByRole("treeitem", { name });
const actions = (name: string) => within(item(name).closest("li")!);

describe("SQL schema browser access cues", () => {
  it("locks browse-only and no-SELECT tables and disables their data actions, with the reason", async () => {
    seed();
    const onInsert = vi.fn();
    const onQuery = vi.fn();
    const { user } = renderWithProviders(<SqlTree navigate={() => undefined} onInsert={onInsert} onQuery={onQuery} />);
    await user.click(await screen.findByRole("treeitem", { name: "sales" }));
    await user.click(await screen.findByRole("treeitem", { name: "raw" }));
    await screen.findByRole("treeitem", { name: "payroll" });

    // Browse only: from the listing itself.
    expect(item("payroll")).toHaveAttribute("data-locked");
    expect(item("payroll")).toHaveAccessibleDescription(`${BROWSE_ONLY_HINT} Ask its owner hr-lead or a catalog admin.`);
    const insert = actions("payroll").getByRole("button", { name: "Insert sales.raw.payroll" });
    expect(insert).toHaveAttribute("aria-disabled", "true");
    await user.click(insert);
    await user.click(actions("payroll").getByRole("button", { name: "Query sales.raw.payroll" }));
    expect(onInsert).not.toHaveBeenCalled();
    expect(onQuery).not.toHaveBeenCalled();

    // No SELECT: once the caller's effective permissions are in.
    await vi.waitFor(() => expect(item("leads")).toHaveAttribute("data-locked"));
    expect(item("leads")).toHaveAccessibleDescription("You don't have SELECT on this table. Ask its owner bob or a catalog admin.");

    // Readable: no lock, actions work.
    expect(item("orders")).not.toHaveAttribute("data-locked");
    await user.click(actions("orders").getByRole("button", { name: "Query sales.raw.orders" }));
    expect(onQuery).toHaveBeenCalledWith("sales.raw.orders");
    await user.click(actions("orders").getByRole("button", { name: "Insert sales.raw.orders" }));
    expect(onInsert).toHaveBeenCalledWith("sales.raw.orders");
  });

  it("mutes a browse-only catalog but still lets the caller open it", async () => {
    seed();
    const onInsert = vi.fn();
    const { user } = renderWithProviders(<SqlTree navigate={() => undefined} onInsert={onInsert} />);
    const finance = await screen.findByRole("treeitem", { name: "finance" });
    expect(finance).toHaveAttribute("data-locked");
    expect(finance).toHaveClass("text-muted");
    finance.focus();
    await user.keyboard("{Shift>}{Enter}{/Shift}");
    expect(onInsert).not.toHaveBeenCalled();
    await user.keyboard("{ArrowRight}");
    expect(finance).toHaveAttribute("aria-expanded", "true");
  });
});
