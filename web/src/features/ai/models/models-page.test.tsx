import { screen, within } from "@testing-library/react";
import { db, seedCatalog, seedSchema } from "@/test/msw/fake-db";
import { seedModel } from "@/test/msw/fake-uc-objects";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import { ModelsPage } from "./models-page";

function seed() {
  seedCatalog("main");
  seedSchema("main", "ml");
  seedCatalog("sandbox");
  seedSchema("sandbox", "exp");
  seedModel("main", "ml", "churn", [{}, {}, { status: "PENDING_REGISTRATION" }], { aliases: [{ alias_name: "champion", version_num: 2 }] });
  seedModel("sandbox", "exp", "ranker", [{}]);
}

describe("ModelsPage", () => {
  it("lists registered models across catalogs with aliases and links to their catalog pages", async () => {
    seed();
    renderWithProviders(<ModelsPage />, { url: "/w/default/models" });
    const table = await screen.findByRole("table", { name: "Registered models" });
    const churn = await within(table).findByRole("row", { name: /main\.ml\.churn/ });
    expect(within(churn).getByRole("link", { name: "main.ml.churn" })).toHaveAttribute("href", "/w/default/catalog/main/ml/churn?type=model");
    expect(within(churn).getByText("@champion v2")).toBeInTheDocument();
    expect(within(table).getByRole("row", { name: /sandbox\.exp\.ranker/ })).toBeInTheDocument();
    // One listRegisteredModels call without catalog/schema, no catalog walk.
    expect(db.current.requests.filter((r) => r.path === "/api/2.1/unity-catalog/models")).toHaveLength(1);
    expect(db.current.requests.some((r) => r.path.endsWith("/schemas"))).toBe(false);
  });

  it("opens versions and aliases in a slide-over and serves an alias from there", async () => {
    seed();
    const { user } = renderWithProviders(<ModelsPage />, { url: "/w/default/models" });
    await user.click(await screen.findByRole("button", { name: "Versions of main.ml.churn" }));
    expect(currentUrl().searchParams.get("model")).toBe("main.ml.churn");
    const panel = await screen.findByRole("dialog", { name: "main.ml.churn" });
    const versions = await within(panel).findByRole("table", { name: "Versions of main.ml.churn" });
    expect(within(versions).getByRole("button", { name: "Serve version 3" })).toBeDisabled();
    await user.click(within(panel).getByRole("button", { name: "Serve @champion" }));

    const editor = await screen.findByRole("dialog", { name: "Create serving endpoint" });
    expect(within(editor).getByRole("combobox", { name: "Served entity 1 model" })).toHaveTextContent("main.ml.churn");
    expect(within(editor).getByRole("combobox", { name: "Served entity 1 version" })).toHaveTextContent("@champion (version 2)");
  });
});
