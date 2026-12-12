import { screen, within } from "@testing-library/react";
import { db, testMetastore } from "@/test/msw/fake-db";
import { caller } from "@/test/msw/fake-metastore";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import { MetastoreDetail } from "./metastore-detail";
import { MetastoresPage } from "./metastores-page";

const ID = testMetastore().metastore_id;

describe("Account console > Catalog", () => {
  beforeEach(() => {
    caller.principal = "root";
  });

  it("lists the metastores with region, admin, catalogs and workspaces, and opens one", async () => {
    const { user } = renderWithProviders(<MetastoresPage />, { url: "/account/catalog", workspace: null, principal: "root" });
    const row = await screen.findByRole("row", { name: /dev-metastore/ });
    expect(within(row).getByText("local")).toBeInTheDocument();
    expect(within(row).getByText("root")).toBeInTheDocument();
    expect(within(row).getByText("2")).toBeInTheDocument();
    expect(within(row).getByText("1")).toBeInTheDocument();
    await user.click(row);
    expect(currentUrl().pathname).toBe(`/account/catalog/${ID}`);
  });

  it("shows the metastore's facts, workspaces and the External data tab", async () => {
    renderWithProviders(<MetastoreDetail id={ID} />, { url: `/account/catalog/${ID}`, workspace: null, principal: "root" });
    expect(await screen.findByRole("heading", { name: "dev-metastore", level: 1 })).toBeInTheDocument();
    expect(screen.getByText("s3://lake/metastore")).toBeInTheDocument();
    expect(screen.getByText(ID)).toBeInTheDocument();
    const workspaces = screen.getByRole("list", { name: "Assigned workspaces" });
    expect(within(workspaces).getByRole("link", { name: "Members of default" })).toHaveAttribute(
      "href",
      "/account/workspaces?drawer=00000000-0000-4000-8000-000000000001",
    );
    expect(screen.getByRole("tab", { name: "External data" })).toBeInTheDocument();
  });

  it("changes the metastore admin to a group", async () => {
    const { user } = renderWithProviders(<MetastoreDetail id={ID} />, { url: `/account/catalog/${ID}`, workspace: null, principal: "root" });
    await user.click(await screen.findByRole("button", { name: "Change admin" }));
    const dialog = screen.getByRole("dialog", { name: "Change metastore admin" });
    await user.type(within(dialog).getByLabelText("User or group"), "root");
    await user.click(within(dialog).getByRole("button", { name: "Change admin" }));
    expect(within(dialog).getByText("root is already the metastore admin.")).toBeInTheDocument();
    await user.clear(within(dialog).getByLabelText("User or group"));
    await user.type(within(dialog).getByLabelText("User or group"), "analysts");
    await user.click(within(dialog).getByRole("button", { name: "Change admin" }));
    expect(await screen.findByText("analysts is now the metastore admin.")).toBeInTheDocument();
    expect(db.current.metastores[0]!.owner).toBe("analysts");
  });

  it("turns external access on only after a confirmation that names EXTERNAL USE SCHEMA", async () => {
    const { user } = renderWithProviders(<MetastoreDetail id={ID} />, { url: `/account/catalog/${ID}`, workspace: null, principal: "root" });
    const card = (await screen.findByRole("heading", { name: "External data access" })).closest("section")!;
    expect(within(card).getByText("Off")).toBeInTheDocument();
    await user.click(within(card).getByRole("button", { name: "Turn on" }));
    const confirm = screen.getByRole("dialog", { name: "Turn on external data access" });
    expect(confirm).toHaveTextContent("EXTERNAL USE SCHEMA still has to be granted");
    expect(db.current.metastores[0]!.external_access_enabled).toBe(false);
    await user.click(within(confirm).getByRole("button", { name: "Turn on" }));
    expect(await screen.findByText("External data access turned on.")).toBeInTheDocument();
    expect(db.current.metastores[0]!.external_access_enabled).toBe(true);
    expect(await within(card).findByText("On")).toBeInTheDocument();
  });

  it("grants CREATE CATALOG on the Permissions tab when the caller is the metastore admin", async () => {
    const { user } = renderWithProviders(<MetastoreDetail id={ID} />, { url: `/account/catalog/${ID}?tab=permissions`, workspace: null, principal: "root" });
    expect(await screen.findByText(/holds every privilege on this metastore/)).toBeInTheDocument();
    await user.click(await screen.findByRole("button", { name: "Grant" }));
    const dialog = await screen.findByRole("dialog", { name: "Grant privileges" });
    expect(within(dialog).getByText(/CREATE CATALOG/)).toBeInTheDocument();
    expect(within(dialog).queryByText(/^SELECT$/)).not.toBeInTheDocument();
  });

  it("shows the metastore's grants read-only to an account admin who is not its admin", async () => {
    db.current.metastores[0]!.owner = "data-admins";
    db.current.grants[`metastore:${ID}`] = [{ principal: "root", privileges: ["CREATE CATALOG"] }];
    renderWithProviders(<MetastoreDetail id={ID} />, { url: `/account/catalog/${ID}?tab=permissions`, workspace: null, principal: "root" });
    expect(await screen.findByRole("table", { name: `Grants on ${ID}` })).toBeInTheDocument();
    expect(await screen.findByText("Only the metastore admin (data-admins) grants privileges on the metastore.")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Grant" })).not.toBeInTheDocument();
  });
});
