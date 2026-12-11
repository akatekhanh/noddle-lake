import { screen, within } from "@testing-library/react";
import { db, seedCatalog, TEST_WORKSPACE } from "@/test/msw/fake-db";
import { renderWithProviders } from "@/test/render";
import { WorkspacesPanel } from "./workspaces-panel";

describe("WorkspacesPanel", () => {
  it("isolates a catalog after confirmation and binds a workspace", async () => {
    const catalog = seedCatalog("sales", "ann");
    const { user } = renderWithProviders(<WorkspacesPanel catalog={catalog} />);
    await user.click(await screen.findByRole("button", { name: "Isolate" }));
    const confirm = screen.getByRole("dialog", { name: "Isolate the catalog" });
    await user.click(within(confirm).getByRole("button", { name: "Isolate" }));
    expect(await screen.findByText("Catalog isolated.")).toBeInTheDocument();
    expect(db.current.catalogs[0]!.isolation_mode).toBe("ISOLATED");

    await user.click(screen.getByRole("button", { name: "Bind workspace" }));
    const dialog = screen.getByRole("dialog", { name: "Bind a workspace" });
    await user.click(within(dialog).getAllByRole("combobox")[0]!);
    await user.click(await screen.findByRole("option", { name: "default" }));
    await user.click(within(dialog).getByRole("button", { name: "Bind" }));
    expect(await screen.findByText("Workspace bound.")).toBeInTheDocument();
    expect(db.current.bindings.sales).toEqual([{ workspace_id: TEST_WORKSPACE.id, binding_type: "BINDING_TYPE_READ_WRITE" }]);
  });

  it("is read-only without MANAGE", async () => {
    const catalog = seedCatalog("hr", "carl");
    renderWithProviders(<WorkspacesPanel catalog={catalog} />);
    expect(await screen.findByText("No bindings")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Isolate" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Bind workspace" })).not.toBeInTheDocument();
  });
});
