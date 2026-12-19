import { screen, waitFor, within } from "@testing-library/react";
import { db, seedCatalog, seedSchema } from "@/test/msw/fake-db";
import { seedModel, seedVolume, ucObjects } from "@/test/msw/fake-uc-objects";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import { SchemaDetail } from "../schema/schema-detail";
import { FunctionDetail } from "./function-detail";
import { ModelDetail } from "./model-detail";
import { VolumeDetail } from "./volume-detail";

/** A gated create button, once the schema's effective permissions have enabled it. */
async function enabledButton(name: string) {
  await waitFor(() => expect(screen.getByRole("button", { name })).toBeEnabled());
  return screen.getByRole("button", { name });
}

beforeEach(() => {
  seedCatalog("sales", "ann");
  seedSchema("sales", "raw", "ann");
});

describe("Catalog explorer > volumes", () => {
  it("creates a managed volume from the schema's Volumes tab and opens it", async () => {
    const { user } = renderWithProviders(<SchemaDetail catalog="sales" schema="raw" />, { url: "/w/default/catalog/sales/raw?tab=volumes" });
    expect(await screen.findByText("No volumes you can see")).toBeInTheDocument();
    await user.click(await enabledButton("Create volume"));
    const dialog = screen.getByRole("dialog", { name: "Create volume" });
    await user.type(within(dialog).getByLabelText("Name"), "landing");
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    expect(await screen.findByText("Volume sales.raw.landing created.")).toBeInTheDocument();
    expect(ucObjects.current.creates[0]).toEqual({
      kind: "volumes",
      body: { catalog_name: "sales", schema_name: "raw", name: "landing", volume_type: "MANAGED" },
    });
    expect(`${currentUrl().pathname}${currentUrl().search}`).toBe("/w/default/catalog/sales/raw/landing?type=volume");
  });

  it("requires a storage location for an external volume", async () => {
    const { user } = renderWithProviders(<SchemaDetail catalog="sales" schema="raw" />, { url: "/w/default/catalog/sales/raw?tab=volumes" });
    await user.click(await enabledButton("Create volume"));
    const dialog = screen.getByRole("dialog", { name: "Create volume" });
    await user.type(within(dialog).getByLabelText("Name"), "partner_drop");
    await user.click(within(dialog).getByRole("combobox", { name: "Type" }));
    await user.click(await screen.findByRole("option", { name: /External/ }));
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    expect(within(dialog).getByText("Enter an s3:// path inside an external location.")).toBeInTheDocument();
    await user.type(within(dialog).getByLabelText("Storage location"), "s3://partner/drop");
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    expect(await screen.findByText("Volume sales.raw.partner_drop created.")).toBeInTheDocument();
    expect(ucObjects.current.volumes[0]).toMatchObject({ volume_type: "EXTERNAL", storage_location: "s3://partner/drop" });
  });

  it("shows a volume's type and location, and grants READ VOLUME from its Permissions tab", async () => {
    seedVolume("sales", "raw", "landing");
    const { user } = renderWithProviders(<VolumeDetail catalog="sales" schema="raw" volume="landing" />, {
      url: "/w/default/catalog/sales/raw/landing?type=volume",
    });
    expect(await screen.findByRole("heading", { name: "landing", level: 1 })).toBeInTheDocument();
    expect(await screen.findByText("s3://lake/sales/raw/volumes/landing")).toBeInTheDocument();
    await user.click(screen.getByRole("tab", { name: "Permissions" }));
    await user.click(await screen.findByRole("button", { name: "Grant" }));
    const dialog = await screen.findByRole("dialog", { name: "Grant privileges" });
    expect(within(dialog).getByText("WRITE VOLUME")).toBeInTheDocument();
    expect(within(dialog).getByText("READ METADATA")).toBeInTheDocument();
    expect(within(dialog).queryByText("SELECT")).not.toBeInTheDocument();
    await user.type(within(dialog).getByLabelText("Principal"), "analysts");
    await user.click(within(dialog).getByRole("checkbox", { name: "READ VOLUME" }));
    await user.click(within(dialog).getByRole("button", { name: "Grant" }));
    expect(await screen.findByRole("row", { name: /analysts/ })).toBeInTheDocument();
    expect(db.current.grants["volume:sales.raw.landing"]).toEqual([{ principal: "analysts", privileges: ["READ VOLUME"] }]);
  });
});

describe("Catalog explorer > object access cues", () => {
  it("shows the owner's access on a volume and keeps Delete enabled", async () => {
    seedVolume("sales", "raw", "landing");
    renderWithProviders(<VolumeDetail catalog="sales" schema="raw" volume="landing" />, { url: "/w/default/catalog/sales/raw/landing?type=volume" });
    const chips = await screen.findByLabelText("Your access");
    expect(await within(chips).findByText("READ VOLUME")).toBeInTheDocument();
    expect(within(chips).getByText("owner")).toBeInTheDocument();
    await waitFor(() => expect(screen.getByRole("button", { name: "Delete" })).toBeEnabled());
  });

  it("shows a function seen through a schema grant as EXECUTE only, Delete disabled with the reason", async () => {
    seedCatalog("ops", "bob");
    seedSchema("ops", "ml", "bob");
    ucObjects.current.functions.push({
      name: "score",
      full_name: "ops.ml.score",
      catalog_name: "ops",
      schema_name: "ml",
      owner: "bob",
      comment: null,
      created_at: 1,
      created_by: "bob",
      updated_at: null,
      input_params: [],
      data_type: "DOUBLE",
      routine_body: "SQL",
      routine_definition: "1",
    });
    db.current.grants["schema:ops.ml"] = [{ principal: "ann", privileges: ["EXECUTE", "USE SCHEMA"] }];
    renderWithProviders(<FunctionDetail catalog="ops" schema="ml" fn="score" />, { url: "/w/default/catalog/ops/ml/score?type=function" });
    const chips = await screen.findByLabelText("Your access");
    expect(await within(chips).findByText("EXECUTE")).toBeInTheDocument();
    expect(await screen.findByText(/Needs MANAGE on function ops\.ml\.score\./)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Delete" })).toBeDisabled();
  });
});

describe("Catalog explorer > create cues", () => {
  it("shows Create volume disabled with the missing privilege to a caller without it", async () => {
    seedSchema("sales", "ext", "bob");
    renderWithProviders(<SchemaDetail catalog="sales" schema="ext" />, { url: "/w/default/catalog/sales/ext?tab=volumes" });
    const button = await screen.findByRole("button", { name: "Create volume" });
    expect(await screen.findByText(/Needs USE SCHEMA and CREATE VOLUME on schema sales\.ext/)).toBeInTheDocument();
    expect(button).toBeDisabled();
  });
});

describe("Catalog explorer > functions", () => {
  it("creates a SQL function with parsed parameters and shows its signature", async () => {
    const { user } = renderWithProviders(<SchemaDetail catalog="sales" schema="raw" />, { url: "/w/default/catalog/sales/raw?tab=functions" });
    await user.click(await enabledButton("Create function"));
    const dialog = screen.getByRole("dialog", { name: "Create function" });
    await user.type(within(dialog).getByLabelText("Name"), "mask_email");
    await user.type(within(dialog).getByLabelText("Parameters"), "email string");
    await user.type(within(dialog).getByLabelText("Returns"), "string");
    await user.type(within(dialog).getByLabelText("Definition"), "concat('***', substr(email, 4))");
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    expect(await screen.findByText("Function sales.raw.mask_email created.")).toBeInTheDocument();
    expect(ucObjects.current.functions[0]).toMatchObject({ input_params: [{ name: "email", type_text: "STRING" }], data_type: "STRING" });

    renderWithProviders(<FunctionDetail catalog="sales" schema="raw" fn="mask_email" />, { url: "/w/default/catalog/sales/raw/mask_email?type=function" });
    expect(await screen.findByText("mask_email(email STRING) RETURNS STRING")).toBeInTheDocument();
  });
});

describe("Catalog explorer > models", () => {
  it("creates a model from the Models tab", async () => {
    const { user } = renderWithProviders(<SchemaDetail catalog="sales" schema="raw" />, { url: "/w/default/catalog/sales/raw?tab=models" });
    await user.click(await enabledButton("Create model"));
    const dialog = screen.getByRole("dialog", { name: "Create model" });
    await user.type(within(dialog).getByLabelText("Name"), "churn");
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    expect(await screen.findByText("Model sales.raw.churn created.")).toBeInTheDocument();
    expect(currentUrl().search).toBe("?type=model");
  });

  it("lists versions with status, registers one, moves an alias and removes it", async () => {
    seedModel("sales", "raw", "churn", [{}, { status: "FAILED_REGISTRATION" }], { aliases: [{ alias_name: "champion", version_num: 1 }] });
    const { user } = renderWithProviders(<ModelDetail catalog="sales" schema="raw" model="churn" />, {
      url: "/w/default/catalog/sales/raw/churn?type=model",
    });
    const table = await screen.findByRole("table", { name: "Versions of sales.raw.churn" });
    expect(await within(table).findByText("Failed registration")).toBeInTheDocument();
    expect(within(table).getByText("@champion")).toBeInTheDocument();

    await user.click(await enabledButton("New version"));
    const create = screen.getByRole("dialog", { name: "New version" });
    await user.type(within(create).getByLabelText("Source"), "s3://lake/models/churn/v3");
    await user.click(within(create).getByRole("button", { name: "Register" }));
    expect(await within(table).findByText("Pending registration")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Move @champion" }));
    const alias = screen.getByRole("dialog", { name: "Move alias" });
    await user.click(within(alias).getByRole("combobox", { name: "Version" }));
    await user.click(await screen.findByRole("option", { name: /Version 2/ }));
    expect(within(alias).getByText("Moves @champion from version 1 to version 2.")).toBeInTheDocument();
    await user.click(within(alias).getByRole("button", { name: "Move alias" }));
    expect(await screen.findByText("@champion now points at version 2.")).toBeInTheDocument();
    expect(ucObjects.current.models[0]!.aliases).toEqual([{ alias_name: "champion", version_num: 2 }]);

    await user.click(screen.getByRole("button", { name: "Remove @champion" }));
    const confirm = screen.getByRole("dialog", { name: "Remove alias" });
    await user.click(within(confirm).getByRole("button", { name: "Remove alias" }));
    expect(await screen.findByText("Alias @champion removed from sales.raw.churn.")).toBeInTheDocument();
    expect(ucObjects.current.models[0]!.aliases).toEqual([]);
    expect(await screen.findByText(/No aliases yet/)).toBeInTheDocument();
  });

  it("shows the caller's access and gates version, alias and delete actions with the reason (G1)", async () => {
    seedCatalog("ops", "bob");
    seedSchema("ops", "ml", "bob");
    seedModel("ops", "ml", "churn", [{}], { owner: "bob", aliases: [{ alias_name: "champion", version_num: 1 }] });
    db.current.grants["registered_model:ops.ml.churn"] = [{ principal: "ann", privileges: ["EXECUTE"] }];
    renderWithProviders(<ModelDetail catalog="ops" schema="ml" model="churn" />, { url: "/w/default/catalog/ops/ml/churn?type=model" });
    const chips = await screen.findByLabelText("Your access");
    expect(await within(chips).findByText("EXECUTE")).toBeInTheDocument();
    expect(within(chips).queryByText("MANAGE")).not.toBeInTheDocument();
    expect(await screen.findByText(/Needs CREATE MODEL VERSION on model ops\.ml\.churn/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "New version" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Move @champion" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Delete" })).toBeDisabled();
    expect(screen.getAllByText(/Needs MANAGE on model ops\.ml\.churn\. Ask its owner bob or a catalog admin\./).length).toBeGreaterThan(0);
  });

  it("offers CREATE MODEL VERSION and EXECUTE on a model's Permissions tab", async () => {
    seedModel("sales", "raw", "churn");
    const { user } = renderWithProviders(<ModelDetail catalog="sales" schema="raw" model="churn" />, {
      url: "/w/default/catalog/sales/raw/churn?type=model&tab=permissions",
    });
    await user.click(await screen.findByRole("button", { name: "Grant" }));
    const dialog = await screen.findByRole("dialog", { name: "Grant privileges" });
    expect(within(dialog).getByText("CREATE MODEL VERSION")).toBeInTheDocument();
    expect(within(dialog).getByText("EXECUTE")).toBeInTheDocument();
  });
});
