import { draftProblems, addWidget, removeDataset, setDataset } from "./editor/draft";
import { clampPosition, moveBy, placeNew, resizeBy } from "./grid";
import { abilities, newDefinition, toIdentifier } from "./model";
import { formatTick, linearScale, niceTicks } from "./scale";
import { parseSuggestion } from "./suggest";

describe("grid", () => {
  it("clamps moves and resizes to the 12-column grid", () => {
    expect(moveBy({ x: 8, y: 0, w: 4, h: 3 }, 3, -2)).toEqual({ x: 8, y: 0, w: 4, h: 3 });
    expect(resizeBy({ x: 8, y: 0, w: 4, h: 3 }, 2, 30)).toEqual({ x: 8, y: 0, w: 4, h: 24 });
    expect(clampPosition({ x: 11, y: -1, w: 6, h: 0 })).toEqual({ x: 6, y: 0, w: 6, h: 1 });
    expect(placeNew([{ position: { x: 0, y: 0, w: 6, h: 4 } }, { position: { x: 6, y: 2, w: 6, h: 5 } }], { w: 4, h: 2 })).toEqual({ x: 0, y: 7, w: 4, h: 2 });
  });
});

describe("scales", () => {
  it("picks round ticks and compacts large axes", () => {
    expect(niceTicks(0, 87)).toEqual([0, 20, 40, 60, 80, 100]);
    expect(linearScale([3, 9], [100, 0]).domain).toEqual([0, 10]);
    expect(formatTick(20000, 40000)).toBe("20K");
    expect(formatTick(2000, 8000)).toBe("2,000");
  });
});

describe("draft and model", () => {
  it("renames a dataset into its widgets and filters, and removing it removes them", () => {
    let def = newDefinition();
    def = setDataset(def, null, { name: "a", sql: "SELECT 1 AS v", parameters: [] });
    def = addWidget(def, "page_1", "kpi", "a").def;
    def = { ...def, filters: [{ id: "f", kind: "field", column: "v", datasets: ["a"], default: null }] };
    def = setDataset(def, "a", { name: "b", sql: "SELECT 1 AS v", parameters: [] });
    expect(def.pages[0]!.widgets[0]!.dataset).toBe("b");
    expect(def.filters![0]!.datasets).toEqual(["b"]);
    expect(draftProblems(def)).toEqual([]);
    const gone = removeDataset(def, "b");
    expect(gone.pages[0]!.widgets).toEqual([]);
    expect(gone.filters).toEqual([]);
  });

  it("names what the server would refuse", () => {
    const def = { ...newDefinition(), datasets: [{ name: "1bad", sql: "", parameters: [] }] };
    expect(draftProblems(def)).toEqual(expect.arrayContaining([expect.stringContaining("identifier"), expect.stringContaining("no SQL")]));
    expect(toIdentifier("Daily sales!")).toBe("daily_sales");
  });

  it("maps levels to abilities along the ladder", () => {
    expect(abilities("CAN_VIEW")).toMatchObject({ view: true, seeDraft: false, edit: false, share: false });
    expect(abilities("CAN_RUN")).toMatchObject({ seeDraft: true, edit: false });
    expect(abilities("CAN_EDIT")).toMatchObject({ edit: true, share: false });
    expect(abilities("CAN_MANAGE")).toMatchObject({ share: true, remove: true });
  });
});

describe("suggestions", () => {
  const columns = [
    { name: "day", type: "DATE" },
    { name: "amount", type: "DOUBLE" },
  ];
  it("parses a fenced JSON answer and drops unknown columns", () => {
    const s = parseSuggestion('Here:\n```json\n{"type":"line","title":"Sales","x":"day","y":["amount","secret"],"color":"nope","agg":"sum"}\n```', columns);
    expect(s).toEqual({ type: "line", title: "Sales", encodings: { x: "day", y: ["amount"], color: null, agg: "sum", columns: [] } });
  });
  it("refuses answers it cannot use", () => {
    expect(parseSuggestion("no json here", columns)).toBeNull();
    expect(parseSuggestion('{"type":"line","y":["amount"]}', columns)).toBeNull();
    expect(parseSuggestion('{"type":"radar"}', columns)).toBeNull();
  });
});
