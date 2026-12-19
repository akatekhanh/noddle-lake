import { screen, waitFor, within } from "@testing-library/react";
import { http, HttpResponse } from "msw";
import { seedServingEndpoint } from "@/test/msw/fake-ai";
import { FAKE_AI_GATEWAY_URL, seedCatalog, seedSchema } from "@/test/msw/fake-db";
import { server } from "@/test/msw/server";
import { renderWithProviders } from "@/test/render";
import { McpPage } from "./mcp-page";
import { clientConfig, serverName, serverPath, serverUrl, TOKEN_PLACEHOLDER } from "./scopes";

const MCP = `${FAKE_AI_GATEWAY_URL}/api/1.0/ai/mcp`;

type Seen = { auth: string | null; body: { method?: string; jsonrpc?: string } };

/** Answer tools/list of `path` with `answer` (a result or an error), recording each request. */
function serve(path: string, answer: Record<string, unknown>): Seen[] {
  const seen: Seen[] = [];
  server.use(
    http.post(`${MCP}${path}`, async ({ request }) => {
      seen.push({ auth: request.headers.get("authorization"), body: (await request.json()) as Seen["body"] });
      return HttpResponse.json({ jsonrpc: "2.0", id: 1, ...answer });
    }),
  );
  return seen;
}

const EXECUTE_SQL = {
  name: "execute_sql",
  title: "Run read-only SQL",
  description: "Run one read-only SQL statement on a SQL warehouse as you.",
  inputSchema: { type: "object", properties: { statement: { type: "string" }, warehouse_id: { type: "string" } }, required: ["statement"] },
};

describe("MCP server URLs and client configuration", () => {
  it("builds each scope's URL, with the governing endpoint as a query option", () => {
    expect(serverPath({ scope: "sql" })).toBe("/sql");
    expect(serverPath({ scope: "functions", catalog: "main" })).toBeNull();
    expect(serverPath({ scope: "functions", catalog: "main", schema: "sales ops" })).toBe("/functions/main/sales%20ops");
    expect(serverPath({ scope: "vector-search", catalog: "main", schema: "docs" })).toBe("/vector-search/main/docs");
    expect(serverPath({ scope: "qa-spaces" })).toBeNull();
    expect(serverUrl("http://gw/", { scope: "qa-spaces", spaceId: "abc", endpoint: "gov bot" })).toBe("http://gw/api/1.0/ai/mcp/qa-spaces/abc?endpoint=gov%20bot");
    expect(serverName({ scope: "functions", catalog: "Main", schema: "sales" })).toBe("lake-functions-main-sales");
    expect(serverName({ scope: "qa-spaces", spaceId: "0123456789abcdef" })).toBe("lake-qa-01234567");
  });

  it("writes a generic client configuration with a token placeholder, never a real token or a vendor name", () => {
    const text = clientConfig("lake-sql", "http://gw/api/1.0/ai/mcp/sql");
    const parsed = JSON.parse(text) as { mcpServers: Record<string, { type: string; url: string; headers: Record<string, string> }> };
    expect(parsed.mcpServers["lake-sql"]).toEqual({ type: "http", url: "http://gw/api/1.0/ai/mcp/sql", headers: { Authorization: `Bearer ${TOKEN_PLACEHOLDER}` } });
    expect(text).not.toMatch(/claude|cursor|openai|databricks|genie/i);
  });
});

describe("McpPage", () => {
  it("shows the SQL server's URL and the tools tools/list gives the signed-in user", async () => {
    const seen = serve("/sql", { result: { tools: [EXECUTE_SQL] } });
    renderWithProviders(<McpPage />, { url: "/w/default/mcp" });

    // The gateway URL comes with the first data token (DataToken.ai_gateway_url).
    await waitFor(() => expect(screen.getByLabelText("Server URL")).toHaveTextContent(`${MCP}/sql`));
    expect(screen.getByLabelText("Client configuration")).toHaveTextContent(`"url": "${MCP}/sql"`);
    expect(screen.getByRole("link", { name: /create one under Settings, Tokens/ })).toHaveAttribute("href", "/w/default/settings?tab=tokens");

    const table = await screen.findByRole("table", { name: "Tools of this MCP server" });
    const row = await within(table).findByRole("row", { name: /execute_sql/ });
    expect(within(row).getByText("statement: string")).toBeInTheDocument();
    expect(within(row).getByText("warehouse_id: string?")).toBeInTheDocument();
    expect(seen[0].body).toMatchObject({ jsonrpc: "2.0", method: "tools/list" });
    expect(seen[0].auth).toMatch(/^Bearer token-/);
  });

  it("adds the governing endpoint to the URL and lists functions of the chosen schema", async () => {
    seedServingEndpoint("gov-bot");
    seedCatalog("main");
    seedSchema("main", "sales");
    serve("/sql", { result: { tools: [] } });
    serve("/functions/main/sales", { result: { tools: [{ name: "net_price", title: "main.sales.net_price", description: "Price after tax", inputSchema: { properties: { price: { type: "number" } }, required: ["price"] } }] } });
    const { user } = renderWithProviders(<McpPage />, { url: "/w/default/mcp" });

    await user.click(screen.getByRole("combobox", { name: /Governing endpoint/ }));
    await user.click(await screen.findByRole("option", { name: "gov-bot" }));
    await waitFor(() => expect(screen.getByLabelText("Server URL")).toHaveTextContent(`${MCP}/sql?endpoint=gov-bot`));

    await user.click(screen.getByRole("radio", { name: "Functions" }));
    expect(screen.queryByLabelText("Server URL")).not.toBeInTheDocument();
    await user.click(screen.getByRole("combobox", { name: "Catalog" }));
    await user.click(await screen.findByRole("option", { name: "main" }));
    await user.click(screen.getByRole("combobox", { name: "Schema" }));
    await user.click(await screen.findByRole("option", { name: "sales" }));
    await waitFor(() => expect(screen.getByLabelText("Server URL")).toHaveTextContent(`${MCP}/functions/main/sales?endpoint=gov-bot`));
    const table = await screen.findByRole("table", { name: "Tools of this MCP server" });
    expect(await within(table).findByText("net_price")).toBeInTheDocument();
    expect(within(table).getByText("price: number")).toBeInTheDocument();
  });

  it("shows a refusal as the missing privilege, never as a raw error", async () => {
    serve("/sql", { error: { code: -31003, message: "PERMISSION_DENIED: you have CAN_USE on no SQL warehouse.", data: { error_code: "PERMISSION_DENIED", privilege: "CAN_USE" } } });
    renderWithProviders(<McpPage />, { url: "/w/default/mcp" });
    expect(await screen.findByText("You don't have CAN_USE on a SQL warehouse")).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole("table", { name: "Tools of this MCP server" })).not.toBeInTheDocument());
  });

  it("says why a server lists no tools", async () => {
    serve("/sql", { result: { tools: [] } });
    renderWithProviders(<McpPage />, { url: "/w/default/mcp" });
    expect(await screen.findByText("No tools you can run here")).toBeInTheDocument();
    expect(screen.getByText(/Tools appear once you hold what they need: CAN_USE on a SQL warehouse/)).toBeInTheDocument();
  });
});
