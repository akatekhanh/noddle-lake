import { screen, within } from "@testing-library/react";
import { http, HttpResponse } from "msw";
import type { SyncedTable } from "@/lib/api/types";
import { ai } from "@/test/msw/fake-ai";
import { seedCatalog, seedInstance, seedSchema } from "@/test/msw/fake-db";
import { server } from "@/test/msw/server";
import { renderWithProviders } from "@/test/render";
import type { CreateFeatureSpec, CreateOnlineTable, FeatureSpec, OnlineTable } from "./api";
import { FeatureSpecsPage } from "./feature-specs-page";
import { FeatureTablesPage } from "./feature-tables-page";
import { defaultTarget, instanceOptions } from "./publish-online";

type User = ReturnType<typeof renderWithProviders>["user"];

const LAKE = "*/api/1.0/lake";

async function pick(user: User, label: string, option: string) {
  await user.click(screen.getByRole("combobox", { name: label }));
  await user.click(await screen.findByRole("option", { name: option }));
}

function synced(extra: Partial<SyncedTable> = {}): SyncedTable {
  return {
    id: "11111111-1111-4111-8111-111111111111",
    instance_id: "22222222-2222-4222-8222-222222222222",
    source_table: "main.fs.customers",
    source_table_id: "33333333-3333-4333-8333-333333333333",
    target_table: "online.fs__customers",
    mode: "TRIGGERED",
    snapshot_id: 9,
    synced_snapshot_id: 9,
    last_job_id: "44444444-4444-4444-8444-444444444444",
    created_by: "ann",
    created_at: Date.now() - 3_600_000,
    synced_at: Date.now() - 60_000,
    ...extra,
  };
}

function online(extra: Partial<OnlineTable> = {}): OnlineTable {
  return {
    feature_table: "main.fs.customers",
    feature_table_id: "33333333-3333-4333-8333-333333333333",
    primary_keys: ["customer_id"],
    database_instance: "features_db",
    synced_table: synced(),
    state: "ONLINE",
    source_snapshot_id: 9,
    behind_source: false,
    ...extra,
  };
}

/** Online tables and feature specs over MSW, recording the writes. */
function serve(state: { online: OnlineTable[]; specs: FeatureSpec[] }) {
  const writes: { op: string; body: unknown }[] = [];
  server.use(
    http.get(`${LAKE}/online-tables`, () => HttpResponse.json({ online_tables: state.online })),
    http.post(`${LAKE}/online-tables`, async ({ request }) => {
      const body = (await request.json()) as CreateOnlineTable;
      writes.push({ op: "createOnlineTable", body });
      const created = online({ feature_table: body.feature_table, database_instance: body.database_instance, state: "PROVISIONING", synced_table: synced({ synced_snapshot_id: null, synced_at: null }) });
      state.online.push(created);
      return HttpResponse.json(created, { status: 201 });
    }),
    http.get(`${LAKE}/feature-specs`, () => HttpResponse.json({ feature_specs: state.specs })),
    http.post(`${LAKE}/feature-specs`, async ({ request }) => {
      const body = (await request.json()) as CreateFeatureSpec;
      writes.push({ op: "createFeatureSpec", body });
      const spec: FeatureSpec = { full_name: body.full_name, lookups: body.lookups ?? [], functions: body.functions ?? [], outputs: ["spend_30d"], owner: "ann" };
      state.specs.push(spec);
      return HttpResponse.json(spec, { status: 201 });
    }),
  );
  return writes;
}

const customers = { full_name: "main.fs.customers", primary_keys: ["customer_id"], owner: "ann", comment: null };
const orders = { full_name: "main.fs.orders", primary_keys: ["order_id"], owner: "ann", comment: null };

describe("Online tables", () => {
  it("shows each feature table's online state and freshness, and publishes one", async () => {
    ai.current.featureTables.push(customers, orders);
    seedInstance("features_db", { caller_level: "IS_OWNER" });
    seedInstance("readonly_db", { caller_level: "CAN_USE" });
    const writes = serve({ online: [online({ behind_source: true })], specs: [] });
    const { user } = renderWithProviders(<FeatureTablesPage />, { url: "/w/default/features" });
    const table = await screen.findByRole("table", { name: "Feature tables" });
    const live = await within(table).findByRole("row", { name: /main\.fs\.customers/ });
    expect(within(live).getByText("Online")).toBeInTheDocument();
    expect(within(live).getByText("behind source")).toBeInTheDocument();
    expect(within(live).getByText("features_db/online.fs__customers")).toBeInTheDocument();

    const row = within(table).getByRole("row", { name: /main\.fs\.orders/ });
    await user.click(within(row).getByRole("button", { name: "Publish online" }));
    const panel = await screen.findByRole("dialog", { name: "Publish online" });
    expect(within(panel).getByPlaceholderText("online.fs__orders")).toBeInTheDocument();
    await user.click(within(panel).getByRole("combobox", { name: "Database instance" }));
    expect(await screen.findByRole("option", { name: /readonly_db/ })).toHaveAttribute("aria-disabled", "true");
    await user.click(screen.getByRole("option", { name: /features_db/ }));
    await user.click(within(panel).getByRole("button", { name: "Publish" }));
    expect(await screen.findByText("main.fs.orders is being published to features_db.")).toBeInTheDocument();
    expect(writes).toEqual([{ op: "createOnlineTable", body: { feature_table: "main.fs.orders", database_instance: "features_db", mode: "TRIGGERED" } }]);
    expect(await within(table).findByText("Copying")).toBeInTheDocument();
  });

  it("names the missing privilege instead of offering instances it cannot use", () => {
    const opts = instanceOptions([
      { id: "a", name: "mine", workspace_id: "w", owner: "ann", state: "AVAILABLE", caller_level: "CAN_MANAGE" },
      { id: "b", name: "theirs", workspace_id: "w", owner: "bob", state: "AVAILABLE", caller_level: "CAN_USE" },
      { id: "c", name: "starting", workspace_id: "w", owner: "ann", state: "PROVISIONING", caller_level: "IS_OWNER" },
    ] as never);
    expect(opts.map((o) => [o.value, o.disabled, o.hint])).toEqual([
      ["mine", false, undefined],
      ["theirs", true, "needs CAN_MANAGE"],
      ["starting", true, "provisioning"],
    ]);
    expect(defaultTarget("main.Sales-EU.Customer Features")).toBe("online.sales_eu__customer_features");
  });
});

describe("FeatureSpecsPage", () => {
  const spec: FeatureSpec = {
    full_name: "main.fs.churn",
    lookups: [{ table: "main.fs.customers", lookup_key: ["customer_id"], features: ["spend", "visits"], rename: { spend: "spend_30d" } }],
    functions: [{ function: "main.fs.per_visit", bindings: { a: "spend_30d", b: "visits" }, output_name: "spend_per_visit" }],
    outputs: ["spend_30d", "visits", "spend_per_visit"],
    owner: "ann",
    browse_only: true,
  };

  it("lists specs with their outputs and shows one's lookups and example request", async () => {
    serve({ online: [], specs: [spec] });
    const { user } = renderWithProviders(<FeatureSpecsPage />, { url: "/w/default/features/specs" });
    const table = await screen.findByRole("table", { name: "Feature specs" });
    const row = await within(table).findByRole("row", { name: /main\.fs\.churn/ });
    expect(within(row).getByText("spend_per_visit")).toBeInTheDocument();
    await user.click(within(row).getByText("main.fs.churn"));
    const panel = await screen.findByRole("dialog", { name: "main.fs.churn" });
    expect(within(panel).getByText("spend as spend_30d")).toBeInTheDocument();
    expect(within(panel).getByText(/Ask for EXECUTE/)).toBeInTheDocument();
    expect(within(panel).getByText(/"customer_id": "\.\.\."/)).toBeInTheDocument();
  });

  it("creates a spec from a feature table lookup", async () => {
    seedCatalog("main");
    seedSchema("main", "fs");
    ai.current.featureTables.push(customers);
    const writes = serve({ online: [], specs: [] });
    const { user } = renderWithProviders(<FeatureSpecsPage />, { url: "/w/default/features/specs" });
    await screen.findByRole("table", { name: "Feature specs" });
    await user.click(screen.getAllByRole("button", { name: "Create feature spec" })[0]!);
    const panel = await screen.findByRole("dialog", { name: "Create feature spec" });
    await user.click(within(panel).getByRole("button", { name: "Create" }));
    expect(await within(panel).findByText("Pick a feature table.")).toBeInTheDocument();
    await pick(user, "Location catalog", "main");
    await pick(user, "Location schema", "fs");
    await user.type(within(panel).getByLabelText("Spec name"), "churn");
    await pick(user, "Lookup 1 table", "main.fs.customers");
    await user.type(within(panel).getByLabelText("Lookup 1 lookup key"), "customer_id");
    await user.type(within(panel).getByLabelText("Lookup 1 features"), "spend, visits");
    await user.type(within(panel).getByLabelText("Lookup 1 rename"), "spend=spend_30d");
    expect(within(within(panel).getByLabelText("Outputs")).getByText("spend_30d")).toBeInTheDocument();
    await user.click(within(panel).getByRole("button", { name: "Create" }));
    expect(await screen.findByText("Feature spec main.fs.churn created.")).toBeInTheDocument();
    expect(writes[0]).toEqual({
      op: "createFeatureSpec",
      body: {
        full_name: "main.fs.churn",
        lookups: [{ table: "main.fs.customers", lookup_key: ["customer_id"], features: ["spend", "visits"], rename: { spend: "spend_30d" } }],
        functions: [],
      },
    });
  });
});
