import { screen, within } from "@testing-library/react";
import { http, HttpResponse } from "msw";
import { db, seedAuditEvent, TEST_WORKSPACE } from "@/test/msw/fake-db";
import { caller } from "@/test/msw/fake-metastore";
import { server } from "@/test/msw/server";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import { AUDIT_PAGE_SIZE } from "@/features/audit/queries";
import { AccountAuditPage } from "./audit-page";

const URL = "/account/audit";
const render = (url = URL) => renderWithProviders(<AccountAuditPage />, { url, workspace: null, principal: "root" });
const lastQuery = () => db.current.auditQueries.at(-1)!;

describe("AccountAuditPage", () => {
  beforeEach(() => {
    caller.principal = "root";
  });

  it("lists events newest first with principal flags, workspace and outcome", async () => {
    seedAuditEvent({ principal: "bob", action: "listCatalogs", event_time: Date.now() - 120_000 });
    seedAuditEvent({
      principal: "etl",
      internal: true,
      job_id: crypto.randomUUID(),
      action: "updatePermissions",
      service: "permissions",
      status_code: 403,
      error_code: "PERMISSION_DENIED",
    });
    render();
    await screen.findByRole("row", { name: /updatePermissions/ });
    const rows = screen.getAllByRole("row");
    expect(rows).toHaveLength(3);
    const denied = rows[1]!;
    expect(within(denied).getByText("updatePermissions")).toBeInTheDocument();
    expect(within(denied).getByText("internal")).toBeInTheDocument();
    expect(within(denied).getByText("job")).toBeInTheDocument();
    expect(within(denied).getByText("Failure")).toBeInTheDocument();
    expect(within(denied).getByText("PERMISSION_DENIED")).toBeInTheDocument();
    expect(within(denied).getByText(TEST_WORKSPACE.name)).toBeInTheDocument();
    expect(within(rows[2]!).getByText("Success")).toBeInTheDocument();
    expect(lastQuery().get("start_time")).not.toBeNull();
    expect(lastQuery().get("max_results")).toBe(String(AUDIT_PAGE_SIZE));
  });

  it("builds the API query from the filters and keeps them in the URL", async () => {
    seedAuditEvent({ principal: "bob", status_code: 404, error_code: "NOT_FOUND" });
    seedAuditEvent({ principal: "carl" });
    const { user } = render();
    await screen.findByRole("row", { name: /carl/ });

    await user.type(screen.getByRole("searchbox", { name: "Principal" }), "bob{Enter}");
    expect(currentUrl().searchParams.get("principal")).toBe("bob");
    await vi.waitFor(() => expect(screen.queryByRole("row", { name: /carl/ })).not.toBeInTheDocument());
    expect(screen.getAllByRole("row")).toHaveLength(2);
    expect(lastQuery().get("principal")).toBe("bob");

    await user.click(screen.getByRole("combobox", { name: "Outcome" }));
    await user.click(await screen.findByRole("option", { name: "Failure" }));
    expect(currentUrl().searchParams.get("outcome")).toBe("failure");
    await screen.findByRole("row", { name: /NOT_FOUND/ });
    expect(lastQuery().get("outcome")).toBe("failure");

    await user.click(screen.getByRole("combobox", { name: "Workspace" }));
    await user.click(await screen.findByRole("option", { name: TEST_WORKSPACE.name }));
    expect(currentUrl().searchParams.get("ws")).toBe(TEST_WORKSPACE.id);
    await vi.waitFor(() => expect(lastQuery().get("workspace_id")).toBe(TEST_WORKSPACE.id));

    await user.click(screen.getByRole("combobox", { name: "Time window" }));
    await user.click(await screen.findByRole("option", { name: "All retained" }));
    await vi.waitFor(() => expect(currentUrl().searchParams.get("window")).toBe("all"));
    await vi.waitFor(() => expect(lastQuery().get("start_time")).toBeNull());

    await user.click(screen.getByRole("button", { name: "Clear filters" }));
    expect(currentUrl().search).toBe("");
    expect(await screen.findByRole("row", { name: /carl/ })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Clear filters" })).not.toBeInTheDocument();
  });

  it("sends a custom range as start and end times", async () => {
    render(`${URL}?window=custom&from=1000&to=5000`);
    expect(await screen.findByText("No matches")).toBeInTheDocument();
    expect(screen.getByLabelText("From")).toBeInTheDocument();
    expect(lastQuery().get("start_time")).toBe("1000");
    expect(lastQuery().get("end_time")).toBe("5000");
  });

  it("pages older events with the page token in the URL", async () => {
    const base = Date.now() - 3_600_000;
    for (let i = 0; i <= AUDIT_PAGE_SIZE; i += 1) seedAuditEvent({ event_time: base + i * 1000, path: `/api/call/${i}` });
    const { user } = render();
    await screen.findByRole("row", { name: new RegExp(`/api/call/${AUDIT_PAGE_SIZE}\\b`) });
    expect(screen.queryByRole("row", { name: /\/api\/call\/0\b/ })).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Older" }));
    expect(currentUrl().searchParams.get("cursor")).toBe(String(AUDIT_PAGE_SIZE));
    expect(await screen.findByRole("row", { name: /\/api\/call\/0\b/ })).toBeInTheDocument();
    expect(lastQuery().get("page_token")).toBe(String(AUDIT_PAGE_SIZE));
    expect(screen.getByRole("button", { name: "Older" })).toBeDisabled();
    await user.click(screen.getByRole("button", { name: "Newest" }));
    expect(currentUrl().searchParams.get("cursor")).toBeNull();
  });

  it("opens an event in a slide-over with every field and its request parameters", async () => {
    const event = seedAuditEvent({
      action: "updatePermissions",
      service: "permissions",
      method: "PATCH",
      path: "/api/2.1/unity-catalog/permissions/catalog/sales",
      user_agent: "duckdb/2.0",
      request_params: { changes: [{ principal: "bob", add: ["SELECT"] }] } as never,
    });
    const { user } = render();
    await user.click(await screen.findByRole("row", { name: /updatePermissions/ }));
    expect(currentUrl().searchParams.get("event")).toBe(event.event_id);
    const panel = screen.getByRole("dialog", { name: "updatePermissions" });
    expect(within(panel).getByText("duckdb/2.0")).toBeInTheDocument();
    expect(within(panel).getByText(event.event_id)).toBeInTheDocument();
    expect(within(panel).getByText("PATCH /api/2.1/unity-catalog/permissions/catalog/sales")).toBeInTheDocument();
    const params = within(panel).getByLabelText("Request parameters");
    expect(params.textContent).toBe(JSON.stringify({ changes: [{ principal: "bob", add: ["SELECT"] }] }, null, 2));
    await user.click(within(panel).getByRole("button", { name: "Close panel" }));
    expect(currentUrl().searchParams.get("event")).toBeNull();
  });

  it("says when the window holds no events", async () => {
    render();
    expect(await screen.findByText("No events in this window")).toBeInTheDocument();
  });

  it("shows a failed load with a retry", async () => {
    server.use(http.get("*/api/1.0/lake/audit-events", () => HttpResponse.json({ error_code: "INTERNAL_ERROR", message: "boom" }, { status: 500 })));
    const { user } = render(`${URL}?window=7d`);
    expect(await screen.findByText("Something went wrong on the server")).toBeInTheDocument();
    server.resetHandlers();
    await user.click(screen.getByRole("button", { name: "Retry" }));
    expect(await screen.findByText("No matches")).toBeInTheDocument();
  });
});
