import { fireEvent, screen, within } from "@testing-library/react";
import { seedCatalog, seedSchema, seedTable } from "@/test/msw/fake-db";
import { seedWarehouse, warehouseState } from "@/test/msw/fake-warehouse";
import { renderWithProviders } from "@/test/render";
import { SqlWorkbench } from "../sql-workbench";

const PATH = "/w/default/sql";

async function ready() {
  return screen.findByText(/Statements run on analytics as you/);
}

describe("SQL editor", () => {
  it("highlights keywords and literals under the textarea", async () => {
    seedWarehouse();
    const { user } = renderWithProviders(<SqlWorkbench />, { url: PATH });
    await ready();
    const editor = screen.getByLabelText<HTMLTextAreaElement>("SQL");
    await user.type(editor, "SELECT 'x' -- note");
    const layer = editor.parentElement!.querySelector("pre")!;
    expect(layer).toHaveAttribute("aria-hidden");
    expect(within(layer).getByText("SELECT")).toHaveClass("text-accent");
    expect(within(layer).getByText("'x'")).toHaveClass("text-accent-strong");
    expect(within(layer).getByText("-- note")).toHaveClass("text-muted");
  });

  it("runs the statement at the cursor when there are several", async () => {
    seedWarehouse();
    const { user } = renderWithProviders(<SqlWorkbench />, { url: PATH });
    await ready();
    const editor = screen.getByLabelText<HTMLTextAreaElement>("SQL");
    await user.type(editor, "SELECT 1;\nSELECT 2;\nSELECT 3");
    editor.setSelectionRange(12, 12);
    fireEvent.select(editor);
    expect(await screen.findByText("Statement 2 of 3.")).toBeInTheDocument();
    await user.keyboard("{Control>}{Enter}{/Control}");
    await screen.findByRole("table", { name: "Query results" });
    expect(warehouseState().executes[0]!.statement).toBe("SELECT 2");
  });

  it("drops the terminator of a single statement", async () => {
    seedWarehouse();
    const { user } = renderWithProviders(<SqlWorkbench />, { url: PATH });
    await ready();
    await user.type(screen.getByLabelText("SQL"), "SELECT 1;  ");
    await user.click(screen.getByRole("button", { name: "Run" }));
    await screen.findByRole("table", { name: "Query results" });
    expect(warehouseState().executes[0]!.statement).toBe("SELECT 1");
  });

  it("completes catalog, schema, table and column names from the catalog", async () => {
    seedWarehouse();
    seedCatalog("sales");
    seedSchema("sales", "raw");
    seedTable("sales", "raw", "orders");
    const { user } = renderWithProviders(<SqlWorkbench />, { url: PATH });
    await ready();
    await screen.findByRole("button", { name: "Insert sales" });
    const editor = screen.getByLabelText<HTMLTextAreaElement>("SQL");

    await user.type(editor, "SELECT * FROM sa");
    const list = await screen.findByRole("listbox", { name: "Suggestions" });
    expect(within(list).getByRole("option", { name: /sales/ })).toHaveAttribute("aria-selected", "true");
    expect(editor).toHaveAttribute("aria-activedescendant", within(list).getAllByRole("option")[0]!.id);
    await user.keyboard("{Enter}");
    expect(editor).toHaveValue("SELECT * FROM sales");

    await user.type(editor, ".");
    expect(await screen.findByRole("option", { name: /raw/ })).toBeInTheDocument();
    await user.keyboard("{Tab}");
    await user.type(editor, ".");
    await user.click(await screen.findByRole("option", { name: /orders/ }));
    expect(editor).toHaveValue("SELECT * FROM sales.raw.orders");

    await user.clear(editor);
    await user.type(editor, "SELECT re");
    expect(screen.queryByRole("option", { name: /region/ })).not.toBeInTheDocument();
    await user.clear(editor);
    await user.type(editor, "SELECT o.re FROM sales.raw.orders o");
    editor.setSelectionRange(11, 11);
    fireEvent.select(editor);
    await user.keyboard("{Control>} {/Control}");
    await user.click(await screen.findByRole("option", { name: /region/ }));
    expect(editor).toHaveValue("SELECT o.region FROM sales.raw.orders o");
    expect(screen.queryByRole("listbox")).not.toBeInTheDocument();
  });

  it("closes suggestions on Escape and never swallows Ctrl+Enter", async () => {
    seedWarehouse();
    const { user } = renderWithProviders(<SqlWorkbench />, { url: PATH });
    await ready();
    const editor = screen.getByLabelText("SQL");
    await user.type(editor, "SELECT co");
    expect(await screen.findByRole("listbox", { name: "Suggestions" })).toBeInTheDocument();
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("listbox")).not.toBeInTheDocument();
    await user.type(editor, "u");
    await screen.findByRole("listbox", { name: "Suggestions" });
    await user.keyboard("{Control>}{Enter}{/Control}");
    expect(screen.queryByRole("listbox")).not.toBeInTheDocument();
    await screen.findByRole("table", { name: "Query results" });
    expect(warehouseState().executes[0]!.statement).toBe("SELECT cou");
  });
});
