import { formatRelative } from "./format";

describe("formatRelative", () => {
  const now = 1_000_000_000;
  it("renders compact elapsed time", () => {
    expect(formatRelative(null, now)).toBe("never");
    expect(formatRelative(now - 2_000, now)).toBe("just now");
    expect(formatRelative(now - 12_000, now)).toBe("12 s ago");
    expect(formatRelative(now - 3 * 60_000, now)).toBe("3 min ago");
    expect(formatRelative(now - 2 * 3_600_000, now)).toBe("2 h ago");
    expect(formatRelative(now - 4 * 86_400_000, now)).toBe("4 d ago");
  });
});
