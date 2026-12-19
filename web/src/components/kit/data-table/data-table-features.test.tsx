import { screen, within } from "@testing-library/react";
import { renderWithProviders } from "@/test/render";
import { EmptyState } from "../empty-state";
import { DataTable } from "./data-table";
import type { Column } from "./types";

type Row = { id: string; size: number };

const columns: Column<Row>[] = [
  { id: "id", header: "Id", mono: true, cell: (r) => r.id, headerHint: "The run id" },
  { id: "size", header: "Size", numeric: true, cell: (r) => r.size, sortValue: (r) => r.size },
];
const rows: Row[] = Array.from({ length: 30 }, (_, i) => ({ id: `r${i}`, size: i }));

describe("DataTable features", () => {
  it("selects rows and the visible page without opening the row", async () => {
    const onChange = vi.fn();
    const onRowClick = vi.fn();
    const { user } = renderWithProviders(
      <DataTable aria-label="T" columns={columns} rows={rows} rowKey={(r) => r.id} empty={null} selection={{ selected: ["r1"], onChange }} onRowClick={onRowClick} />,
    );
    await user.click(screen.getByRole("checkbox", { name: "Select r2" }));
    expect(onChange).toHaveBeenLastCalledWith(["r1", "r2"]);
    expect(onRowClick).not.toHaveBeenCalled();
    const all = screen.getByRole("checkbox", { name: "Select all rows on this page" }) as HTMLInputElement;
    expect(all.indeterminate).toBe(true);
    await user.click(all);
    expect(onChange.mock.lastCall![0]).toHaveLength(25);
  });

  it("renders row actions that never trigger the row click, and marks the active row", async () => {
    const onRowClick = vi.fn();
    const act = vi.fn();
    const { user } = renderWithProviders(
      <DataTable
        aria-label="T"
        columns={columns}
        rows={rows.slice(0, 3)}
        rowKey={(r) => r.id}
        empty={null}
        activeKey="r1"
        onRowClick={onRowClick}
        rowActions={(r) => (
          <button type="button" onClick={() => act(r.id)}>
            Act {r.id}
          </button>
        )}
      />,
    );
    await user.click(screen.getByRole("button", { name: "Act r2" }));
    expect(act).toHaveBeenCalledWith("r2");
    expect(onRowClick).not.toHaveBeenCalled();
    const active = screen.getAllByRole("row").find((row) => row.dataset.active)!;
    expect(within(active).getByText("r1")).toBeInTheDocument();
    expect(screen.getByRole("columnheader", { name: "Actions" })).toBeInTheDocument();
  });

  it("aligns numeric cells right with tabular digits, ids in monospace, and turns paging off", () => {
    renderWithProviders(<DataTable aria-label="T" columns={columns} rows={rows} rowKey={(r) => r.id} empty={null} paged={false} density="compact" />);
    expect(screen.getAllByRole("row")).toHaveLength(31);
    expect(screen.queryByRole("button", { name: "Next page" })).not.toBeInTheDocument();
    const cells = within(screen.getAllByRole("row")[1]!).getAllByRole("cell");
    expect(cells[0]!.className).toContain("ident");
    expect(cells[1]!.className).toContain("text-right");
    expect(cells[1]!.className).toContain("num");
    expect(screen.getByRole("button", { name: "About Id" })).toBeInTheDocument();
  });

  it("shows a refresh bar while refetching, rows kept", () => {
    renderWithProviders(<DataTable aria-label="T" columns={columns} rows={rows.slice(0, 2)} rowKey={(r) => r.id} empty={<EmptyState kind="no-data" />} fetching />);
    expect(screen.getByRole("progressbar", { name: "Refreshing" })).toBeInTheDocument();
    expect(screen.getByText("r1")).toBeInTheDocument();
  });
});
