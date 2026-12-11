import { screen, within } from "@testing-library/react";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import { EmptyState } from "../empty-state";
import { DataTable } from "./data-table";
import type { Column } from "./types";

type Row = { name: string; size: number; note: string; pii: boolean };

const columns: Column<Row>[] = [
  { id: "name", header: "Name", cell: (r) => r.name, sortValue: (r) => r.name, flags: (r) => (r.pii ? ["pii"] : []) },
  { id: "size", header: "Size", numeric: true, cell: (r) => r.size, sortValue: (r) => r.size },
  { id: "note", header: "Note", flex: true, cell: (r) => r.note },
];

const rows: Row[] = Array.from({ length: 30 }, (_, i) => ({ name: `t${String(i).padStart(2, "0")}`, size: 30 - i, note: "x", pii: i === 0 }));

function names() {
  return screen.getAllByRole("row").slice(1).map((row) => within(row).getAllByRole("cell")[0]!.textContent);
}

describe("DataTable", () => {
  it("shows skeleton rows while loading", () => {
    renderWithProviders(<DataTable aria-label="T" columns={columns} rows={undefined} rowKey={(r) => r.name} empty={null} />);
    expect(document.querySelectorAll("[data-skeleton]").length).toBeGreaterThan(0);
  });

  it("renders the empty state for no rows", () => {
    renderWithProviders(<DataTable aria-label="T" columns={columns} rows={[]} rowKey={(r) => r.name} empty={<EmptyState kind="no-data" />} />);
    expect(screen.getByText("Nothing here yet")).toBeInTheDocument();
  });

  it("pages and sorts through the URL", async () => {
    const { user } = renderWithProviders(
      <DataTable aria-label="T" columns={columns} rows={rows} rowKey={(r) => r.name} empty={null} defaultSort={{ id: "name", desc: false }} />,
    );
    expect(screen.getAllByRole("row")).toHaveLength(26);
    expect(names()[0]).toBe("t00pii");
    expect(screen.getByText("pii")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Next page" }));
    expect(currentUrl().searchParams.get("page")).toBe("2");
    expect(names()).toHaveLength(5);
    await user.click(screen.getByRole("button", { name: "Size" }));
    expect(currentUrl().searchParams.get("sort")).toBe("size");
    expect(currentUrl().searchParams.get("page")).toBeNull();
    expect(names()[0]).toBe("t29");
    expect(screen.getByRole("columnheader", { name: /Size/ })).toHaveAttribute("aria-sort", "ascending");
  });
});
