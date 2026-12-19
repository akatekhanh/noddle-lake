import { countBy, formatBytes, formatPercent, formatRelative } from "./format";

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

describe("formatBytes", () => {
  it("uses binary units", () => {
    expect(formatBytes(null)).toBe("-");
    expect(formatBytes(512)).toBe("512 B");
    expect(formatBytes(1536)).toBe("1.5 KiB");
    expect(formatBytes(20 * 1024 * 1024)).toBe("20 MiB");
  });
});

describe("formatPercent and countBy", () => {
  it("rounds shares and counts keys", () => {
    expect(formatPercent(1, 3)).toBe("33 %");
    expect(formatPercent(1, 0)).toBe("0 %");
    expect(countBy(["a", "b", "a"], (x) => x)).toEqual({ a: 2, b: 1 });
  });
});
