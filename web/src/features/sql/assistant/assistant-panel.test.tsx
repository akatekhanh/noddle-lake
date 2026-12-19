import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { http, HttpResponse } from "msw";
import { WorkspaceProductProvider } from "@/consoles/workspace/workspace-context";
import { ai, seedServingEndpoint } from "@/test/msw/fake-ai";
import { FAKE_AI_GATEWAY_URL } from "@/test/msw/fake-db";
import { caller } from "@/test/msw/fake-metastore";
import { server } from "@/test/msw/server";
import { renderWithProviders } from "@/test/render";
import { findSqlEditor, selectSql, sqlText, typeSql } from "../editor/codemirror/testing";
import { QueryError } from "../results/query-error";
import { SqlWorkbench } from "../sql-workbench";
import type { AssistantRequest } from "./assistant-client";

const PATH = "/w/default/sql";
const SQL = "SELECT customer_id, sum(amount) AS revenue\nFROM main.sales.orders\nGROUP BY 1";

function frame(event: string, data: unknown): string {
  return `event: ${event}\ndata: ${JSON.stringify(data)}\n\n`;
}

/** The workspace's chat default and the assistant behind the fake AI gateway; returns the request bodies. */
function fakeAssistant(chatEndpoint: string | null, refuse?: { status: number; code: string; message: string }) {
  const bodies: AssistantRequest[] = [];
  server.use(
    http.get("*/api/1.0/lake/workspaces/:id/ai-functions", () => HttpResponse.json({ chat_endpoint: chatEndpoint, embedding_endpoint: null, task_endpoints: {} })),
    http.post(`${FAKE_AI_GATEWAY_URL}/api/1.0/ai/assistant/chat`, async ({ request }) => {
      bodies.push((await request.json()) as AssistantRequest);
      if (refuse) return HttpResponse.json({ error_code: refuse.code, message: refuse.message }, { status: refuse.status });
      const answer = `Here it is:\n\`\`\`sql\n${SQL}\n\`\`\`\nIt sums each customer's orders.`;
      const sse =
        frame("context", { endpoint: "chat-prod", grounded: ["main.sales.orders"], grounding: "ok" }) +
        frame("delta", { text: answer.slice(0, 20) }) +
        frame("delta", { text: answer.slice(20) }) +
        frame("done", { sql: SQL, explanation: "It sums each customer's orders.", tables_used: ["main.sales.orders"] });
      return new HttpResponse(sse, { headers: { "content-type": "text/event-stream" } });
    }),
  );
  return bodies;
}

function renderWorkbench(products: ("lakehouse" | "ai")[] = ["lakehouse", "ai"], known = true) {
  return renderWithProviders(
    <WorkspaceProductProvider value={{ product: "lakehouse", enabled: products, select: () => undefined, known }}>
      <SqlWorkbench />
    </WorkspaceProductProvider>,
    { url: PATH },
  );
}

async function openAssistant(user: ReturnType<typeof renderWorkbench>["user"]) {
  await findSqlEditor();
  await user.click(screen.getByRole("button", { name: "Assistant" }));
  return screen.findByRole("region", { name: "Assistant" });
}

describe("SQL assistant panel", () => {
  it("is disabled with the reason without the AI platform", async () => {
    renderWorkbench(["lakehouse"]);
    await findSqlEditor();
    expect(screen.getByRole("button", { name: "Assistant" })).toBeDisabled();
    expect(screen.getByText("The SQL assistant needs the AI platform in this workspace.")).toBeInTheDocument();
  });

  it("is disabled as checking, not refused, while the workspace's products load", async () => {
    renderWorkbench(["lakehouse"], false);
    await findSqlEditor();
    expect(screen.getByRole("button", { name: "Assistant" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Assistant" })).toHaveAccessibleDescription("Checking your access...");
    expect(screen.queryByText("The SQL assistant needs the AI platform in this workspace.")).not.toBeInTheDocument();
  });

  it("says why without a chat default or without CAN_QUERY on it", async () => {
    fakeAssistant(null);
    const first = renderWorkbench();
    let panel = await openAssistant(first.user);
    expect(await within(panel).findByRole("note")).toHaveTextContent("no chat default endpoint");
    first.unmount();

    seedServingEndpoint("chat-prod");
    ai.current.levels[`${caller.principal}:chat-prod`] = "CAN_VIEW";
    fakeAssistant("chat-prod");
    const second = renderWorkbench();
    panel = await openAssistant(second.user);
    expect(await within(panel).findByRole("note")).toHaveTextContent("Needs CAN_QUERY on the serving endpoint chat-prod");
    expect(within(panel).queryByRole("textbox")).not.toBeInTheDocument();
  });

  it("generates SQL, previews the replacement and runs only on click", async () => {
    seedServingEndpoint("chat-prod");
    const bodies = fakeAssistant("chat-prod");
    const { user } = renderWorkbench();
    await typeSql("select 1");
    const panel = await openAssistant(user);
    const box = await within(panel).findByRole("textbox", { name: "Message to the assistant" });
    await user.type(box, "/gen");
    expect(within(panel).getByRole("list", { name: "Commands" })).toHaveTextContent("/generate");
    await user.clear(box);
    await user.type(box, "/generate top customers by revenue{Enter}");

    const proposed = await within(panel).findByLabelText("Proposed SQL");
    expect(proposed).toHaveTextContent("FROM main.sales.orders");
    expect(within(panel).getByText(/Grounded in 1 table you can browse; reads main.sales.orders/)).toBeInTheDocument();
    expect(bodies).toEqual([{ mode: "generate", question: "top customers by revenue", context: {}, endpoint: "chat-prod" }]);
    // Nothing ran: no results, the editor unchanged.
    expect(sqlText()).toBe("select 1");
    expect(screen.queryByRole("table", { name: "Query results" })).not.toBeInTheDocument();

    selectSql(8);
    await user.click(within(panel).getByRole("button", { name: "Insert" }));
    expect(sqlText()).toBe(`select 1\n${SQL}`);

    await user.click(within(panel).getByRole("button", { name: "Replace all" }));
    const dialog = await screen.findByRole("dialog", { name: "Replace the editor's SQL" });
    expect(within(dialog).getByLabelText("Proposed change").querySelectorAll('[data-diff="removed"]')).toHaveLength(1);
    await user.click(within(dialog).getByRole("button", { name: "Replace" }));
    await waitFor(() => expect(sqlText()).toBe(SQL));

    await user.click(within(panel).getByRole("button", { name: "Run" }));
    expect(await screen.findByRole("tab", { name: /Assistant/ })).toHaveAttribute("aria-selected", "true");
  });

  it("explains a selection, toggles with Mod+I and shows refusals as cues", async () => {
    seedServingEndpoint("chat-prod");
    const bodies = fakeAssistant("chat-prod", { status: 429, code: "RESOURCE_EXHAUSTED", message: "RESOURCE_EXHAUSTED: rate limit" });
    renderWorkbench();
    await typeSql("select 1 from t");
    fireEvent.keyDown(window, { key: "i", ctrlKey: true });
    const panel = await screen.findByRole("region", { name: "Assistant" });
    fireEvent.keyDown(window, { key: "i", ctrlKey: true });
    await waitFor(() => expect(screen.queryByRole("region", { name: "Assistant" })).not.toBeInTheDocument());
    expect(panel).not.toBeInTheDocument();

    selectSql(0, 8);
    fireEvent.click(await screen.findByRole("button", { name: "Explain" }));
    const reopened = await screen.findByRole("region", { name: "Assistant" });
    expect(await within(reopened).findByRole("alert")).toBeInTheDocument();
    expect(bodies[0]).toMatchObject({ mode: "explain", sql: "select 1", endpoint: "chat-prod" });
  });

  it("offers Fix with assistant on a failed statement", async () => {
    const onFix = vi.fn();
    const error = Object.assign(new Error("Parser Error: syntax error at or near selec"), { title: "Syntax error" });
    const { user } = renderWithProviders(<QueryError error={error} onFix={onFix} />);
    await user.click(screen.getByRole("button", { name: "Fix with assistant" }));
    expect(onFix).toHaveBeenCalledWith(expect.stringContaining("syntax error at or near selec"));
  });
});
