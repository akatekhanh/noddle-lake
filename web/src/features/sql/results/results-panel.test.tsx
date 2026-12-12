import { fireEvent, screen, within } from "@testing-library/react";
import type { QueryResult } from "@/lib/gateway/run-query";
import { ApiError } from "@/lib/api/errors";
import { renderWithProviders } from "@/test/render";
import type { TabRun } from "../run/use-statement-runs";
import { ResultsPanel } from "./results-panel";

const PATH = "/w/default/sql";

/** jsdom's Blob has no text(); read it the old way. */
function readBlob(blob: Blob): Promise<string> {
  return new Promise((resolve) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result));
    reader.readAsText(blob);
  });
}

function succeeded(result: QueryResult): TabRun {
  return { kind: "warehouse", sql: "SELECT 1", phase: "succeeded", startedAt: 1, result, durationMs: 42, bytesRead: 2048, elapsedMs: 50 };
}

const typed: QueryResult = {
  columns: [
    { name: "id", type: "INTEGER" },
    { name: "note", type: "VARCHAR" },
    { name: "at", type: "TIMESTAMP" },
    { name: "ok", type: "BOOLEAN" },
    { name: "tags", type: "LIST" },
    { name: "nothing", type: "NULL" },
  ],
  rows: [
    [1, "a long note ".repeat(10), "2026-01-01T10:00:00", true, ["x", "y"], null],
    [2, null, "2026-01-02T10:00:00", false, [], null],
  ],
  row_count: 2,
  truncated: false,
};

describe("results panel", () => {
  it("shows type icons, row numbers, NULL markers and the run's stats", () => {
    renderWithProviders(<ResultsPanel run={succeeded(typed)} warehouse={undefined} />, { url: PATH });
    const grid = screen.getByRole("table", { name: "Query results" });
    expect(within(grid).getByText("Number: INTEGER")).toHaveClass("sr-only");
    expect(within(grid).getByText("Date and time: TIMESTAMP")).toBeInTheDocument();
    expect(within(grid).getByText("Nested (JSON, struct, list or map): LIST")).toBeInTheDocument();
    expect(within(grid).getByRole("rowheader", { name: "2" })).toBeInTheDocument();
    expect(within(grid).getAllByText("NULL").filter((el) => el.closest("td"))).toHaveLength(3);
    expect(within(grid).getAllByText("1").find((el) => el.closest("td"))?.closest("td")).toHaveClass("text-right");
    expect(screen.getByRole("status")).toHaveTextContent("2 rows in 42 ms, 2.0 KB read");
    expect(screen.getByText("6 columns")).toBeInTheDocument();
  });

  it("selects a cell, copies it, and opens its full value in the slide-over", async () => {
    const { user } = renderWithProviders(<ResultsPanel run={succeeded(typed)} warehouse={undefined} />, { url: PATH });
    const grid = screen.getByRole("table", { name: "Query results" });
    await user.click(within(grid).getByText('["x","y"]'));
    expect(screen.getByText("tags, row 1")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Copy cell" }));
    expect(await navigator.clipboard.readText()).toBe('["x","y"]');
    await user.click(screen.getByRole("button", { name: "Open value" }));
    const panel = await screen.findByRole("dialog", { name: "tags" });
    expect(within(panel).getByText(/Row 1 - Nested/)).toBeInTheDocument();
    expect(panel.querySelector("pre")?.textContent).toBe('[\n  "x",\n  "y"\n]');
  });

  it("selects rows and columns, moves with arrows and copies with the keyboard", async () => {
    const { user } = renderWithProviders(<ResultsPanel run={succeeded(typed)} warehouse={undefined} />, { url: PATH });
    const grid = screen.getByRole("table", { name: "Query results" });
    await user.click(within(grid).getByRole("rowheader", { name: "2" }));
    await user.click(screen.getByRole("button", { name: "Copy row" }));
    expect(await navigator.clipboard.readText()).toBe("2\t\t2026-01-02T10:00:00\tfalse\t[]\t");
    await user.click(within(grid).getByRole("button", { name: /^id \(INTEGER\)/ }));
    expect(screen.getByText("Column id")).toBeInTheDocument();
    await user.keyboard("{ArrowRight}{ArrowDown}");
    expect(screen.getByText("note, row 2")).toBeInTheDocument();
    await user.keyboard("{Control>}c{/Control}");
    expect(await screen.findByText("Copied note, row 2.")).toBeInTheDocument();
  });

  it("resizes a column with the keyboard and resets it", async () => {
    const { user } = renderWithProviders(<ResultsPanel run={succeeded(typed)} warehouse={undefined} />, { url: PATH });
    const handle = screen.getByRole("separator", { name: "Resize column id" });
    const before = Number(handle.getAttribute("aria-valuenow"));
    handle.focus();
    await user.keyboard("{ArrowRight}{ArrowRight}");
    expect(Number(handle.getAttribute("aria-valuenow"))).toBe(before + 32);
    fireEvent.doubleClick(handle);
    expect(Number(handle.getAttribute("aria-valuenow"))).toBe(before);
  });

  it("renders a window of a large result, not every row", () => {
    const rows = Array.from({ length: 5000 }, (_, i) => [i, `row ${i}`]);
    const result = { columns: typed.columns.slice(0, 2), rows, row_count: 5000, truncated: true };
    renderWithProviders(<ResultsPanel run={succeeded(result)} warehouse={undefined} />, { url: PATH });
    const grid = screen.getByRole("table", { name: "Query results" });
    expect(grid).toHaveAttribute("aria-rowcount", "5001");
    expect(within(grid).getAllByRole("rowheader").length).toBeLessThan(100);
    expect(screen.getByRole("note")).toHaveTextContent("Truncated");
    expect(screen.getByText("truncated")).toBeInTheDocument();
  });

  it("downloads the rows as CSV or JSON in the browser", async () => {
    const created: Blob[] = [];
    const createObjectURL = vi.fn((blob: Blob) => {
      created.push(blob);
      return "blob:result";
    });
    Object.assign(URL, { createObjectURL, revokeObjectURL: vi.fn() });
    const click = vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => undefined);
    const { user } = renderWithProviders(<ResultsPanel run={succeeded(typed)} warehouse={undefined} />, { url: PATH });
    await user.click(screen.getByRole("button", { name: "Download" }));
    await user.click(await screen.findByRole("menuitem", { name: "Download JSON" }));
    expect(click).toHaveBeenCalledTimes(1);
    const json = JSON.parse(await readBlob(created[0]!));
    expect(json[1]).toEqual({ id: 2, note: null, at: "2026-01-02T10:00:00", ok: false, tags: [], nothing: null });
    expect(await screen.findByText("Downloaded 2 rows as JSON.")).toBeInTheDocument();
    click.mockRestore();
  });

  it("says when a statement returned no rows", () => {
    renderWithProviders(<ResultsPanel run={succeeded({ ...typed, rows: [], row_count: 0 })} warehouse={undefined} />, { url: PATH });
    expect(screen.getByText(/No rows matched/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Download" })).toBeDisabled();
  });

  it("shows engine errors in plain words with Copy error", async () => {
    const error = new ApiError(400, {
      error_code: "INVALID_PARAMETER_VALUE",
      message: 'INVALID_PARAMETER_VALUE: Catalog Error: Table with name nope does not exist!\n\nDid you mean "orders"?\n\nLINE 1: SELECT * FROM nope',
    });
    const run: TabRun = { kind: "warehouse", sql: "SELECT * FROM nope", phase: "failed", startedAt: 1, error };
    const { user } = renderWithProviders(<ResultsPanel run={run} warehouse={undefined} />, { url: PATH });
    const alert = screen.getByRole("alert");
    expect(alert).toHaveTextContent("Unknown name");
    expect(alert).toHaveTextContent("Table with name nope does not exist!");
    expect(alert).not.toHaveTextContent("LINE 1");
    await user.click(screen.getByRole("button", { name: "Copy error" }));
    expect(await navigator.clipboard.readText()).toBe("Unknown name: Table with name nope does not exist!");
  });
});
