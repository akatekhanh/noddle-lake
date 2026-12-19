import { spokenSuffix } from "./completion-source";

describe("spokenSuffix", () => {
  it("names the kind only when the visible detail does not", () => {
    expect(spokenSuffix({ type: "function", detail: "AI function" })).toBe("");
    expect(spokenSuffix({ type: "function", detail: "table function" })).toBe("");
    expect(spokenSuffix({ type: "column", detail: "BIGINT" })).toBe("column");
    expect(spokenSuffix({ type: "keyword" })).toBe("keyword");
  });

  it("says no SELECT for a locked table once", () => {
    expect(spokenSuffix({ type: "table", detail: "no SELECT", locked: true })).toBe("table");
    expect(spokenSuffix({ type: "table", detail: "sales.raw", locked: true })).toBe("table, no SELECT");
  });
});
