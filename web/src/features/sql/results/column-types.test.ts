import { baseType, isNumericType, typeFamily } from "./column-types";

describe("column type families", () => {
  it("unwraps serving-engine wrappers", () => {
    expect(baseType("Nullable(LowCardinality(String))")).toBe("String");
    expect(baseType(" Decimal(10, 2) ")).toBe("Decimal(10, 2)");
  });

  it.each([
    ["INTEGER", "number"],
    ["DECIMAL(4,2)", "number"],
    ["Nullable(Int64)", "number"],
    ["UInt8", "number"],
    ["double", "number"],
    ["hugeint", "number"],
    ["VARCHAR", "text"],
    ["Nullable(String)", "text"],
    ["string", "text"],
    ["UUID", "text"],
    ["TIMESTAMP WITH TIME ZONE", "datetime"],
    ["DateTime64(3)", "datetime"],
    ["Date", "datetime"],
    ["INTERVAL", "datetime"],
    ["BOOLEAN", "boolean"],
    ["Bool", "boolean"],
    ["BLOB", "binary"],
    ["LIST", "nested"],
    ["INTEGER[]", "nested"],
    ["Array(Int32)", "nested"],
    ["STRUCT", "nested"],
    ["MAP", "nested"],
    ["JSON", "nested"],
    ["NULL", "null"],
    ["Nullable(Nothing)", "null"],
    ["GEOMETRY", "other"],
    ["", "other"],
  ])("%s is %s", (type, family) => {
    expect(typeFamily(type)).toBe(family);
  });

  it("aligns only numbers to the right", () => {
    expect(isNumericType("Decimal(10, 2)")).toBe(true);
    expect(isNumericType("Array(Int32)")).toBe(false);
    expect(isNumericType("interval")).toBe(false);
  });
});
