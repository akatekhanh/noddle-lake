import { screen, within } from "@testing-library/react";
import { db, seedCatalog, seedSchema, seedTable } from "@/test/msw/fake-db";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import { PermissionsPanel } from "./permissions-panel";

describe("PermissionsPanel", () => {
  it("grants privileges valid for the securable type", async () => {
    seedCatalog("sales", "ann");
    const { user } = renderWithProviders(<PermissionsPanel type="table" fullName="sales.raw.orders" owner="ann" />);
    expect(await screen.findByText("No direct grants")).toBeInTheDocument();
    await user.click(await screen.findByRole("button", { name: "Grant" }));
    const dialog = screen.getByRole("dialog", { name: "Grant privileges" });
    expect(within(dialog).queryByLabelText("EXTERNAL USE SCHEMA")).not.toBeInTheDocument();
    await user.type(within(dialog).getByLabelText("Principal"), "bob");
    await user.click(within(dialog).getByLabelText("SELECT"));
    await user.click(within(dialog).getByRole("button", { name: "Grant" }));
    expect(await screen.findByText("Privileges updated.")).toBeInTheDocument();
    const row = screen.getByRole("row", { name: /bob/ });
    expect(within(row).getByText("SELECT")).toBeInTheDocument();
    expect(db.current.grants["table:sales.raw.orders"]).toEqual([{ principal: "bob", privileges: ["SELECT"] }]);
  });

  it("offers EXTERNAL USE SCHEMA on a catalog and lets ALL PRIVILEGES subsume the rest", async () => {
    seedCatalog("sales", "ann");
    const { user } = renderWithProviders(<PermissionsPanel type="catalog" fullName="sales" owner="ann" />);
    await user.click(await screen.findByRole("button", { name: "Grant" }));
    await user.click(screen.getByLabelText("ALL PRIVILEGES"));
    expect(screen.getByLabelText("SELECT")).toBeDisabled();
    expect(screen.getByLabelText("MANAGE")).not.toBeDisabled();
    expect(screen.getByLabelText("EXTERNAL USE SCHEMA")).not.toBeDisabled();
  });

  it("revokes only after confirmation", async () => {
    seedCatalog("sales", "ann");
    seedSchema("sales", "raw", "ann");
    db.current.grants["schema:sales.raw"] = [{ principal: "bob", privileges: ["SELECT", "USE SCHEMA"] }];
    const { user } = renderWithProviders(<PermissionsPanel type="schema" fullName="sales.raw" owner="ann" />);
    await user.click(await screen.findByRole("button", { name: "Revoke SELECT from bob" }));
    const confirm = screen.getByRole("dialog", { name: "Revoke privileges" });
    expect(db.current.grants["schema:sales.raw"]![0]!.privileges).toContain("SELECT");
    await user.click(within(confirm).getByRole("button", { name: "Revoke" }));
    expect(await screen.findByText("Privileges updated.")).toBeInTheDocument();
    expect(db.current.grants["schema:sales.raw"]).toEqual([{ principal: "bob", privileges: ["USE SCHEMA"] }]);
  });

  it("hides grant and revoke from a caller without effective MANAGE", async () => {
    seedCatalog("sales", "carl");
    db.current.grants["table:sales.raw.orders"] = [{ principal: "ann", privileges: ["SELECT"] }];
    renderWithProviders(<PermissionsPanel type="table" fullName="sales.raw.orders" owner="carl" />);
    expect(await screen.findByText("ann")).toBeInTheDocument();
    expect(await screen.findByRole("button", { name: "Explain access" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Grant" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /Revoke/ })).not.toBeInTheDocument();
    expect(screen.getByText(/You see only your own grants/)).toBeInTheDocument();
  });

  it("explains effective access with its sources, for you and for another principal", async () => {
    seedCatalog("sales", "ann");
    seedSchema("sales", "raw", "carl");
    seedTable("sales", "raw", "orders", "carl");
    db.current.grants["catalog:sales"] = [{ principal: "bob", privileges: ["USE CATALOG"] }];
    db.current.grants["schema:sales.raw"] = [{ principal: "bob", privileges: ["ALL PRIVILEGES"] }];
    const { user } = renderWithProviders(<PermissionsPanel type="table" fullName="sales.raw.orders" owner="carl" />, {
      url: "/w/default/catalog/sales/raw/orders?tab=permissions",
    });
    await user.click(await screen.findByRole("button", { name: "Explain access" }));
    expect(currentUrl().searchParams.get("drawer")).toBe("explain");
    const panel = await screen.findByRole("dialog", { name: "Explain access" });
    const list = await within(panel).findByRole("list", { name: "Effective privileges" });
    // ann owns the catalog: MANAGE through ownership of an ancestor, linked.
    expect(within(list).getByText("MANAGE")).toBeInTheDocument();
    expect(within(list).getByText("ownership")).toBeInTheDocument();
    expect(within(list).getByRole("link", { name: "sales" })).toHaveAttribute("href", "/w/default/catalog/sales");

    await user.type(within(panel).getByLabelText("Principal"), "bob");
    await user.click(within(panel).getByRole("button", { name: "Explain" }));
    expect(currentUrl().searchParams.get("who")).toBe("bob");
    expect(await within(panel).findByText("SELECT")).toBeInTheDocument();
    expect(within(panel).getAllByText("inherited").length).toBeGreaterThan(0);
    expect(within(panel).getAllByText("ALL PRIVILEGES").length).toBeGreaterThan(0);
    expect(within(panel).getAllByRole("link", { name: "sales.raw" })[0]).toHaveAttribute("href", "/w/default/catalog/sales/raw");
  });
});
