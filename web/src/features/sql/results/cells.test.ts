import { isNumericType, toTsv, tsvField } from "./cells";

describe("result cells", () => {
  it("treats ClickHouse and SQL numeric types as numeric", () => {
    for (const type of ["Int64", "UInt8", "Float64", "Decimal(10, 2)", "Nullable(Int32)", "BIGINT", "double"]) expect(isNumericType(type)).toBe(true);
    for (const type of ["String", "Nullable(String)", "Date", "Bool", "Array(Int32)"]) expect(isNumericType(type)).toBe(false);
  });

  it("writes spreadsheet-safe TSV", () => {
    expect(tsvField(null)).toBe("");
    expect(tsvField("=HYPERLINK()")).toBe("'=HYPERLINK()");
    expect(tsvField(-5)).toBe("-5");
    expect(tsvField("a\tb\nc")).toBe("a b c");
    expect(toTsv([{ name: "id" }, { name: "v" }], [[1, null], [2, "x"]])).toBe("id\tv\n1\t\n2\tx");
  });
});

describe("CSV copy", () => {
  it("quotes fields that need it and guards formulas", async () => {
    const { csvField, toCsv } = await import("./cells");
    expect(csvField('say "hi", ok')).toBe('"say ""hi"", ok"');
    expect(csvField("=1+1")).toBe("'=1+1");
    expect(csvField(null)).toBe("");
    expect(toCsv([{ name: "id" }, { name: "v" }], [[1, "a\nb"]])).toBe('id,v\r\n1,"a\nb"');
  });
});

describe("previews and JSON export", () => {
  it("cuts long or multi-line text and sends it to the value panel", async () => {
    const { cellPreview, cellFull, needsPanel } = await import("./cells");
    expect(cellPreview("a\nb")).toBe("a b");
    expect(cellPreview("x".repeat(250))).toHaveLength(203);
    expect(needsPanel("short")).toBe(false);
    expect(needsPanel("x".repeat(61))).toBe(true);
    expect(needsPanel({ k: 1 })).toBe(true);
    expect(needsPanel(null)).toBe(false);
    expect(cellFull({ k: [1, 2] })).toBe('{\n  "k": [\n    1,\n    2\n  ]\n}');
    expect(cellFull(null)).toBe("NULL");
  });

  it("writes one object per row and keeps repeated column names apart", async () => {
    const { toJson } = await import("./cells");
    const json = JSON.parse(toJson([{ name: "id" }, { name: "id" }, { name: "v" }], [[1, 2, null]]));
    expect(json).toEqual([{ id: 1, id_2: 2, v: null }]);
  });
});
