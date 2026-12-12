import { moveSelection, selectionLabel, selectionText } from "./grid-selection";
import { clampWidth, initialWidths, MAX_AUTO_WIDTH, MIN_WIDTH } from "./use-column-widths";
import { FALLBACK_ROWS, rowWindow } from "./use-virtual-rows";

const result = {
  columns: [
    { name: "id", type: "INTEGER" },
    { name: "note", type: "VARCHAR" },
  ],
  rows: [
    [1, "a\tb"],
    [2, null],
  ],
  row_count: 2,
  truncated: false,
};

describe("grid selection", () => {
  it("copies a cell, a row and a column", () => {
    expect(selectionText({ kind: "cell", row: 1, col: 1 }, result)).toBe("");
    expect(selectionText({ kind: "cell", row: 0, col: 1 }, result)).toBe("a\tb");
    expect(selectionText({ kind: "row", row: 0 }, result)).toBe("1\ta b");
    expect(selectionText({ kind: "column", col: 0 }, result)).toBe("1\n2");
    expect(selectionLabel({ kind: "cell", row: 0, col: 1 }, result)).toBe("note, row 1");
    expect(selectionLabel({ kind: "column", col: 0 }, result)).toBe("Column id");
  });

  it("moves with arrow keys inside the grid", () => {
    expect(moveSelection(null, "ArrowDown", 2, 2)).toEqual({ kind: "cell", row: 0, col: 0 });
    expect(moveSelection({ kind: "cell", row: 0, col: 0 }, "ArrowRight", 2, 2)).toEqual({ kind: "cell", row: 0, col: 1 });
    expect(moveSelection({ kind: "cell", row: 1, col: 1 }, "ArrowDown", 2, 2)).toEqual({ kind: "cell", row: 1, col: 1 });
    expect(moveSelection({ kind: "row", row: 1 }, "ArrowUp", 2, 2)).toEqual({ kind: "cell", row: 0, col: 0 });
    expect(moveSelection({ kind: "column", col: 1 }, "Home", 2, 2)).toEqual({ kind: "column", col: 1 });
  });
});

describe("row window", () => {
  it("renders only the rows near the viewport, with spacers for the rest", () => {
    const window = rowWindow(10_000, 28, 28 * 5000, 280, 10);
    expect(window.start).toBe(4990);
    expect(window.end).toBe(5020);
    expect(window.padTop).toBe(4990 * 28);
    expect(window.padBottom).toBe((10_000 - 5020) * 28);
  });

  it("falls back to a fixed count while the viewport is unknown", () => {
    expect(rowWindow(1000, 28, 0, 0, 0).end).toBe(FALLBACK_ROWS);
    expect(rowWindow(0, 28, 0, 300)).toEqual({ start: 0, end: 0, padTop: 0, padBottom: 0 });
  });
});

describe("column widths", () => {
  it("guesses from the header and the values, within bounds", () => {
    const [id, note] = initialWidths(result.columns, result.rows);
    expect(id).toBeGreaterThanOrEqual(MIN_WIDTH);
    expect(note).toBeGreaterThan(id!);
    expect(initialWidths([{ name: "t", type: "VARCHAR" }], [["x".repeat(500)]])[0]).toBe(MAX_AUTO_WIDTH);
    expect(clampWidth(10)).toBe(MIN_WIDTH);
  });
});
