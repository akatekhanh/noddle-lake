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
