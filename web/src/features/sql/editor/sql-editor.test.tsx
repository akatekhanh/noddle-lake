import { undo } from "@codemirror/commands";
import { foldable } from "@codemirror/language";
import { EditorState } from "@codemirror/state";
import { act, screen, waitFor, within } from "@testing-library/react";
import { seedCatalog, seedSchema, seedTable } from "@/test/msw/fake-db";
import { seedWarehouse, warehouseState } from "@/test/msw/fake-warehouse";
import { renderWithProviders } from "@/test/render";
import { SqlWorkbench } from "../sql-workbench";
import { afterListOpens, clearSql, findSqlEditor, selectSql, sqlText, typeSql } from "./codemirror/testing";

const PATH = "/w/default/sql";

async function ready() {
  return screen.findByText(/Statements run on analytics as you/);
}

describe("SQL editor", () => {
  it("is a CodeMirror editor that highlights with our lexer, undoes and folds statements", async () => {
    seedWarehouse();
    renderWithProviders(<SqlWorkbench />, { url: PATH });
    await ready();
    const view = await typeSql("SELECT 'x' -- note");
    const content = screen.getByLabelText("SQL");
    expect(content).toHaveAttribute("role", "textbox");
    expect(within(content).getByText("SELECT")).toHaveClass("text-accent");
    expect(within(content).getByText("'x'")).toHaveClass("text-accent-strong");
    expect(within(content).getByText("-- note")).toHaveClass("text-muted");

    act(() => void undo(view));
    expect(sqlText(view)).toBe("");

    clearSql(view);
    await typeSql("SELECT 1,\n  2\nFROM t;\nSELECT 3", view);
    expect(foldable(view.state, 0, view.state.doc.line(1).to)).toEqual({ from: 9, to: 20 });
  });

  it("runs the statement at the cursor when there are several and marks its lines", async () => {
    seedWarehouse();
    const { user } = renderWithProviders(<SqlWorkbench />, { url: PATH });
    await ready();
    const view = await typeSql("SELECT 1;\nSELECT 2;\nSELECT 3");
    selectSql(12);
    expect(await screen.findByText("Statement 2 of 3.")).toBeInTheDocument();
    const marked = view.dom.querySelectorAll(".cm-lineNumbers .cm-sql-statement-line");
    expect([...marked].map((el) => el.textContent)).toEqual(["2"]);
    await user.keyboard("{Control>}{Enter}{/Control}");
    await screen.findByRole("table", { name: "Query results" });
    expect(warehouseState().executes[0]!.statement).toBe("SELECT 2");
  });

  it("drops the terminator of a single statement", async () => {
    seedWarehouse();
    const { user } = renderWithProviders(<SqlWorkbench />, { url: PATH });
    await ready();
    await typeSql("SELECT 1;  ");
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

    const view = await typeSql("SELECT * FROM sa");
    const list = await screen.findByRole("listbox", { name: "Suggestions" });
    expect(within(list).getByRole("option", { name: /sales/ })).toHaveAttribute("aria-selected", "true");
    expect(screen.getByLabelText("SQL")).toHaveAttribute("aria-activedescendant", within(list).getAllByRole("option")[0]!.id);
    await afterListOpens();
    await user.keyboard("{Enter}");
    expect(sqlText(view)).toBe("SELECT * FROM sales");

    await typeSql(".", view);
    expect(await screen.findByRole("option", { name: /raw/ })).toBeInTheDocument();
    await afterListOpens();
    await user.keyboard("{Tab}");
    await typeSql(".", view);
    await user.click(await screen.findByRole("option", { name: /orders/ }));
    expect(sqlText(view)).toBe("SELECT * FROM sales.raw.orders");

    clearSql(view);
    await typeSql("SELECT re", view);
    await new Promise((resolve) => setTimeout(resolve, 250));
    expect(screen.queryByRole("option", { name: /region/ })).not.toBeInTheDocument();
    clearSql(view);
    await typeSql("SELECT o.re FROM sales.raw.orders o", view);
    selectSql(11);
    await user.keyboard("{Control>} {/Control}");
    await user.click(await screen.findByRole("option", { name: /region/ }));
    expect(sqlText(view)).toBe("SELECT o.region FROM sales.raw.orders o");
    expect(screen.queryByRole("listbox")).not.toBeInTheDocument();
  });

  it("closes suggestions on Escape and never swallows Ctrl+Enter", async () => {
    seedWarehouse();
    const { user } = renderWithProviders(<SqlWorkbench />, { url: PATH });
    await ready();
    const view = await typeSql("SELECT co");
    expect(await screen.findByRole("listbox", { name: "Suggestions" })).toBeInTheDocument();
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("listbox")).not.toBeInTheDocument();
    await typeSql("u", view);
    await screen.findByRole("listbox", { name: "Suggestions" });
    await user.keyboard("{Control>}{Enter}{/Control}");
    expect(screen.queryByRole("listbox")).not.toBeInTheDocument();
    await screen.findByRole("table", { name: "Query results" });
    expect(warehouseState().executes[0]!.statement).toBe("SELECT cou");
  });

  it("keeps several cursors and opens search with Ctrl+F", async () => {
    seedWarehouse();
    const { user } = renderWithProviders(<SqlWorkbench />, { url: PATH });
    await ready();
    const view = await findSqlEditor();
    expect(view.state.facet(EditorState.allowMultipleSelections)).toBe(true);
    await typeSql("SELECT 1", view);
    await user.keyboard("{Control>}f{/Control}");
    expect(await screen.findByRole("textbox", { name: /find/i })).toBeInTheDocument();
  });

  it("marks a statement that calls AI functions and helps with their arguments", async () => {
    seedWarehouse();
    const { user } = renderWithProviders(<SqlWorkbench />, { url: PATH });
    await ready();
    const view = await typeSql("SELECT 'ai_gen(x)' -- ai_query(a)\n");
    expect(screen.queryByText("Calls AI functions")).not.toBeInTheDocument();

    // An AI function option reads its kind once: "ai_gen AI function", not "... AI function function".
    clearSql(view);
    await typeSql("SELECT ai_ge", view);
    // (jsdom joins the inline label and detail without the space a browser puts between them.)
    expect(await screen.findByRole("option", { name: /^ai_gen ?AI function$/ })).toBeInTheDocument();

    clearSql(view);
    await typeSql("SELECT ai_gen(", view);
    const badge = await screen.findByText("Calls AI functions");
    await user.hover(badge);
    expect(await screen.findByRole("tooltip")).toHaveTextContent(/stops past 1,000 AI rows/);
    // Signature help above the call, the current argument marked.
    await waitFor(() => expect(view.dom.querySelector(".cm-sql-signature-current")).toHaveTextContent("prompt VARCHAR"));

    clearSql(view);
    await typeSql("SELECT * FROM vector_search(", view);
    expect(await screen.findByText("Calls vector search")).toBeInTheDocument();
    expect(await screen.findByRole("option", { name: /index =>/ })).toBeInTheDocument();
    await afterListOpens();
    await user.keyboard("{Enter}");
    expect(sqlText(view)).toBe("SELECT * FROM vector_search(index => ");
  });
});
