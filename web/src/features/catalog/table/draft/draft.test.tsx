import { screen, waitFor, within } from "@testing-library/react";
import { http, HttpResponse } from "msw";
import type { Access } from "@/features/permissions/use-access";
import type { UpdateTable } from "@/lib/api/endpoints/catalog";
import type { TableInfo } from "@/lib/api/types";
import { ai, seedServingEndpoint } from "@/test/msw/fake-ai";
import { seedCatalog, seedSchema, seedTable } from "@/test/msw/fake-db";
import { server } from "@/test/msw/server";
import { renderWithProviders } from "@/test/render";
import { draftBlock } from "./draft-action";
import { DraftDialog } from "./draft-dialog";
import { defaultEndpoint, draftEndpoints } from "./endpoints";
import { acceptedBody, diffRows, draftMessages, DraftFormatError, parseDraft, samplesFrom, TABLE_ROW } from "./prompt";
import { sampleStatement } from "./samples";

const COLUMNS = [{ name: "id" }, { name: "region" }, { name: "email" }];

function access(over: Partial<Access["can"]> = {}, known = true): Access {
  const can = { select: true, modify: true, manage: false, ...over } as Access["can"];
  return {
    known,
    can,
    missing: (p: string) => (p === "SELECT" && !can.select) || (p === "MODIFY" && !can.modify) ? `Needs ${p} on sales.raw.orders.` : null,
    ask: "Ask its owner ann.",
  } as unknown as Access;
}

describe("draft prompt", () => {
  it("sends M1 metadata only, and sample values only when given", () => {
    const table = seedTable("sales", "raw", "orders");
    const [system, user] = draftMessages({ table });
    expect(system!.role).toBe("system");
    expect(system!.content).toContain("JSON only");
    const input = JSON.parse(user!.content) as { table: string; columns: { name: string; comment?: string; sample_values?: string[] }[] };
    expect(input.table).toBe("sales.raw.orders");
    expect(input.columns.map((c) => c.name)).toEqual(["id", "region", "email"]);
    expect(input.columns[1]!.comment).toBe("Sales region code");
    expect(user!.content).not.toContain("sample_values");
    const withSamples = JSON.parse(draftMessages({ table, samples: { region: ["eu", "us"] } })[1]!.content) as typeof input;
    expect(withSamples.columns[1]!.sample_values).toEqual(["eu", "us"]);
  });

  it("reads the model's JSON through fences and prose, matching columns case-insensitively", () => {
    const draft = parseDraft('Here you go:\n```json\n{"table": " One row per order. ", "columns": {"ID": "Order id", "nope": "x", "email": ""}}\n```', COLUMNS);
    expect(draft).toEqual({ table: "One row per order.", columns: { id: "Order id" } });
    expect(() => parseDraft("no json here", COLUMNS)).toThrow(DraftFormatError);
  });

  it("diffs against the current comments and builds the updateTable body of the accepted lines", () => {
    const table = { comment: "Orders", columns: seedTable("sales", "raw", "o2").columns };
    const rows = diffRows(table, { table: "One row per order.", columns: { id: "Order id", region: "Sales region code" } });
    expect(rows.map((r) => r.key)).toEqual([TABLE_ROW, "id"]);
    expect(acceptedBody(rows, new Set(), {})).toBeNull();
    expect(acceptedBody(rows, new Set([TABLE_ROW, "id"]), { id: " Order key " })).toEqual({ comment: "One row per order.", columns: [{ name: "id", comment: "Order key" }] });
    expect(acceptedBody(rows, new Set(["id"]), {})).toEqual({ columns: [{ name: "id", comment: "Order id" }] });
  });

  it("keeps a few short distinct sample values and quotes the sample statement", () => {
    const s = samplesFrom([{ name: "a" }, { name: "b" }], [[1, null], [1, { k: 1 }], [2, "x".repeat(80)], [3, ""], [4, "y"]]);
    expect(s.a).toEqual(["1", "2", "3"]);
    expect(s.b).toEqual(['{"k":1}', "x".repeat(60), "y"]);
    expect(sampleStatement("sales.raw.select")).toBe('SELECT * FROM sales.raw."select" LIMIT 20');
  });

  it("offers chat endpoints the caller can query, preferring the last pick, then the workspace default", () => {
    const chat = seedServingEndpoint("chat-a", { caller_level: "CAN_QUERY" }, { served_entities: [{ name: "c", entity_name: "openai", external_model: { connection: "openai", provider_model: "gpt", task: "chat" } }] });
    const embed = seedServingEndpoint("embed", { caller_level: "CAN_MANAGE" }, { served_entities: [{ name: "e", entity_name: "openai", external_model: { connection: "openai", provider_model: "emb", task: "embeddings" } }] });
    const viewOnly = seedServingEndpoint("chat-b", { caller_level: "CAN_VIEW" });
    const managed = seedServingEndpoint("chat-c", { caller_level: "CAN_MANAGE" });
    const usable = draftEndpoints([viewOnly, managed, embed, chat]);
    expect(usable.map((e) => e.name)).toEqual(["chat-a", "chat-c"]);
    expect(defaultEndpoint(usable, [null, "chat-c"])).toBe("chat-c");
    expect(defaultEndpoint(usable, ["gone", "chat-b"])).toBe("chat-a");
  });

  it("is disabled with the reason without MODIFY, on system and foreign tables and without the AI platform", () => {
    const table = seedTable("sales", "raw", "orders");
    const on = { system: false, aiEnabled: true };
    expect(draftBlock(table, access(), on)).toBeNull();
    expect(draftBlock(table, access({ modify: false }), on)).toBe("Needs MODIFY on sales.raw.orders. Ask its owner ann.");
    expect(draftBlock(table, access(), { ...on, system: true })).toMatch(/read-only/);
    expect(draftBlock({ ...table, table_type: "FOREIGN" as TableInfo["table_type"] }, access(), on)).toMatch(/foreign table/);
    expect(draftBlock(table, access(), { ...on, aiEnabled: false })).toMatch(/AI platform/);
  });
});

describe("DraftDialog", () => {
  function setup() {
    seedCatalog("sales");
    seedSchema("sales", "raw");
    const table = seedTable("sales", "raw", "orders") as TableInfo;
    seedServingEndpoint("chat-prod", {}, { served_entities: [{ name: "c", entity_name: "openai", external_model: { connection: "openai", provider_model: "gpt", task: "chat" } }] });
    ai.current.chatReply = [JSON.stringify({ table: "One row per order.", columns: { id: "Order id", region: "Sales region code", email: "Buyer email address" } })];
    const saved: UpdateTable[] = [];
    server.use(
      http.get("*/api/1.0/lake/workspaces/:id/ai-functions", () => HttpResponse.json({ chat_endpoint: "chat-prod", embedding_endpoint: null, task_endpoints: {} })),
      http.patch("*/api/2.1/unity-catalog/tables/:name", async ({ request }) => {
        saved.push((await request.json()) as UpdateTable);
        return HttpResponse.json(table);
      }),
    );
    return { table, saved };
  }

  // covers the console half of AC-AI14-13: only accepted lines are saved.
  it("drafts through the gateway and saves only the accepted lines", async () => {
    const { table, saved } = setup();
    const onOpenChange = vi.fn();
    const { user } = renderWithProviders(<DraftDialog open onOpenChange={onOpenChange} table={table} fullName="sales.raw.orders" access={access()} />, {
      url: "/w/default/catalog/sales/raw/orders",
    });
    const dialog = await screen.findByRole("dialog", { name: "Draft descriptions" });
    await waitFor(() => expect(within(dialog).getByRole("combobox", { name: "Serving endpoint" })).toHaveTextContent("chat-prod"));
    await user.click(within(dialog).getByRole("button", { name: "Draft" }));
    const list = await within(dialog).findByRole("list", { name: "Proposed descriptions" });
    // region already says the same: only the table, id and email are proposed.
    expect(within(list).getAllByRole("listitem")).toHaveLength(3);
    const call = ai.current.calls.find((c) => c.op === "createChatCompletion")!;
    expect(call.name).toBe("chat-prod");
    expect(JSON.stringify(call.body)).not.toContain("sample_values");
    await user.click(within(list).getByRole("checkbox", { name: /email/ }));
    const id = within(list).getByRole("textbox", { name: "Proposed comment of id" });
    await user.clear(id);
    await user.type(id, "Order key");
    await user.click(within(dialog).getByRole("button", { name: "Save 2 descriptions" }));
    await waitFor(() => expect(saved).toHaveLength(1));
    expect(saved[0]).toEqual({ comment: "One row per order.", columns: [{ name: "id", comment: "Order key" }] });
    await waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false));
  });

  it("keeps sample values off without SELECT, naming the privilege", async () => {
    const { table } = setup();
    renderWithProviders(<DraftDialog open onOpenChange={() => undefined} table={table} fullName="sales.raw.orders" access={access({ select: false })} />, {
      url: "/w/default/catalog/sales/raw/orders",
    });
    const dialog = await screen.findByRole("dialog", { name: "Draft descriptions" });
    const box = within(dialog).getByRole("checkbox", { name: /Use sample values/ });
    expect(box).toBeDisabled();
    expect(within(dialog).getAllByText(/Needs SELECT on sales\.raw\.orders/).length).toBeGreaterThan(0);
  });
});
