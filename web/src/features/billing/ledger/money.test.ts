import { cycleLabel, formatMoney, parseMoney, parsePrice } from "./money";

describe("billing money", () => {
  it("formats micros in the currency", () => {
    expect(formatMoney(12_340_000)).toBe("$12.34");
    expect(formatMoney(-1_000_000)).toBe("-$1.00");
    expect(formatMoney(105_000, "usd", true)).toBe("$0.105");
  });

  it("parses typed amounts into whole-cent micros and prices into micros", () => {
    expect(parseMoney("12.34")).toBe(12_340_000);
    expect(parseMoney("-5")).toBe(-5_000_000);
    expect(parseMoney("1.234")).toBeNull();
    expect(parsePrice("0.105")).toBe(105_000);
    expect(parsePrice("abc")).toBeNull();
  });

  it("labels a cycle by its UTC month", () => {
    expect(cycleLabel(Date.UTC(2026, 10, 1))).toBe("2026-11");
  });
});
