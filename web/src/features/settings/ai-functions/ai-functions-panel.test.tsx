import { screen, waitFor, within } from "@testing-library/react";
import { http, HttpResponse } from "msw";
import type { AiFunctionSettings, UpdateAiFunctionSettings } from "@/lib/api/endpoints/ai-functions";
import { seedServingEndpoint } from "@/test/msw/fake-ai";
import { db, TEST_WORKSPACE } from "@/test/msw/fake-db";
import { caller } from "@/test/msw/fake-metastore";
import { server } from "@/test/msw/server";
import { renderWithProviders } from "@/test/render";
import { SettingsPage } from "../settings-page";

const URL = "/w/default/settings?tab=ai-functions";

/** The workspace's AI function settings behind GET/PUT, with the PUT bodies and an optional refusal. */
function fakeSettings(initial: AiFunctionSettings, refuse?: { status: number; code: string }) {
  const state = { current: initial, writes: [] as UpdateAiFunctionSettings[] };
  server.use(
    http.get("*/api/1.0/lake/workspaces/:id/ai-functions", () => HttpResponse.json(state.current)),
    http.put("*/api/1.0/lake/workspaces/:id/ai-functions", async ({ request }) => {
      const body = (await request.json()) as UpdateAiFunctionSettings;
      if (refuse) return HttpResponse.json({ error_code: refuse.code, message: `${refuse.code}: no` }, { status: refuse.status });
      state.writes.push(body);
      state.current = { ...body, updated_by: "ann", updated_at: Date.now() };
      return HttpResponse.json(state.current);
    }),
  );
  return state;
}

function seedEndpoints() {
  seedServingEndpoint("chat-prod", {}, { served_entities: [{ name: "c", entity_name: "openai", external_model: { connection: "openai", provider_model: "gpt", task: "chat" } }] });
  seedServingEndpoint("embed-small", {}, { served_entities: [{ name: "e", entity_name: "openai", external_model: { connection: "openai", provider_model: "emb", task: "embeddings" } }] });
}

describe("Settings > AI functions", () => {
  it("lets a workspace admin set the defaults and a per-function override", async () => {
    seedEndpoints();
    const state = fakeSettings({ chat_endpoint: null, embedding_endpoint: null, task_endpoints: {} });
    db.current.members[TEST_WORKSPACE.id] = [{ principal: "ann", roles: ["WORKSPACE_ADMIN"] }];
    const { user } = renderWithProviders(<SettingsPage />, { url: URL, workspace: { ...TEST_WORKSPACE, level: "WORKSPACE_ADMIN" } });

    const table = await screen.findByRole("table", { name: "AI task functions" });
    expect(within(within(table).getByRole("row", { name: /ai_gen/ })).getAllByText("No endpoint - calls fail").length).toBeGreaterThan(0);
    const save = screen.getByRole("button", { name: "Save" });
    expect(save).toBeDisabled();

    await user.click(screen.getByRole("combobox", { name: "Chat endpoint" }));
    // The chat picker leaves embeddings-only endpoints out.
    expect(screen.queryByRole("option", { name: /embed-small/ })).not.toBeInTheDocument();
    await user.click(await screen.findByRole("option", { name: /chat-prod/ }));
    await user.click(screen.getByRole("combobox", { name: "Endpoint for ai_similarity" }));
    await user.click(await screen.findByRole("option", { name: /embed-small/ }));
    expect(within(within(table).getByRole("row", { name: /ai_gen/ })).getByText("chat default")).toBeInTheDocument();
    expect(within(within(table).getByRole("row", { name: /ai_similarity/ })).getByText("override")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByText("AI function defaults saved.")).toBeInTheDocument();
    expect(state.writes).toEqual([{ chat_endpoint: "chat-prod", embedding_endpoint: null, task_endpoints: { ai_similarity: "embed-small" } }]);
    await waitFor(() => expect(screen.getByRole("button", { name: "Save" })).toBeDisabled());
    expect(screen.getByText(/Last changed by ann/)).toBeInTheDocument();
  });

  it("shows members the defaults read-only, with the reason", async () => {
    seedEndpoints();
    fakeSettings({ chat_endpoint: "chat-prod", embedding_endpoint: "embed-small", task_endpoints: { ai_translate: "gone-endpoint" } });
    caller.principal = "bob";
    db.current.members[TEST_WORKSPACE.id] = [{ principal: "bob", roles: ["MEMBER"] }];
    renderWithProviders(<SettingsPage />, { url: URL, principal: "bob", workspace: { ...TEST_WORKSPACE, level: "MEMBER" } });

    expect(await screen.findByText(/Read only: you can see these defaults; changing them needs WORKSPACE_ADMIN/)).toBeInTheDocument();
    expect(screen.getByRole("combobox", { name: "Chat endpoint" })).toBeDisabled();
    expect(screen.getByRole("combobox", { name: "Chat endpoint" })).toHaveTextContent("chat-prod");
    expect(screen.getByRole("button", { name: "Save" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Save" })).toHaveAccessibleDescription("Needs WORKSPACE_ADMIN in this workspace.");
    // An override naming an endpoint the member cannot list still shows.
    const row = screen.getByRole("row", { name: /ai_translate/ });
    expect(within(row).getByRole("combobox", { name: "Endpoint for ai_translate" })).toHaveTextContent("gone-endpoint");
  });

  it("turns a refused save into the access cue, not a raw error", async () => {
    seedEndpoints();
    fakeSettings({ chat_endpoint: null, embedding_endpoint: null, task_endpoints: {} }, { status: 403, code: "PERMISSION_DENIED" });
    db.current.members[TEST_WORKSPACE.id] = [{ principal: "ann", roles: ["WORKSPACE_ADMIN"] }];
    const { user } = renderWithProviders(<SettingsPage />, { url: URL, workspace: { ...TEST_WORKSPACE, level: "WORKSPACE_ADMIN" } });
    await user.click(await screen.findByRole("combobox", { name: "Chat endpoint" }));
    await user.click(await screen.findByRole("option", { name: /chat-prod/ }));
    await user.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByText(/changing them needs WORKSPACE_ADMIN/)).toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });
});
