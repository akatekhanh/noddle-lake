import { DEFAULT_WINDOW, fromLocalInput, hasActiveFilters, outcomeOf, readAuditFilters, toAuditQuery, toLocalInput } from "./filters";

const NOW = Date.UTC(2026, 11, 11, 12);

function filtersFrom(search: string) {
  const params = new URLSearchParams(search);
  return readAuditFilters((key) => params.get(key));
}

describe("audit filters", () => {
  it("defaults to the last 24 hours with no other filter", () => {
    const filters = filtersFrom("");
    expect(filters.window).toBe(DEFAULT_WINDOW);
    expect(hasActiveFilters(filters)).toBe(false);
    expect(toAuditQuery(filters, NOW)).toEqual({ startTime: NOW - 86_400_000 });
  });

  it("builds every server-side filter from the URL", () => {
    const filters = filtersFrom("window=1h&principal=%20bob%20&action=updatePermissions&outcome=failure&ws=w-1");
    expect(hasActiveFilters(filters)).toBe(true);
    expect(toAuditQuery(filters, NOW)).toEqual({
      startTime: NOW - 3_600_000,
      principal: "bob",
      action: "updatePermissions",
      outcome: "failure",
      workspaceId: "w-1",
    });
  });

  it("sends no time bound for all retained events, and the custom range as given", () => {
    expect(toAuditQuery(filtersFrom("window=all"), NOW).startTime).toBeUndefined();
    const custom = toAuditQuery(filtersFrom("window=custom&from=1000&to=2000"), NOW);
    expect(custom.startTime).toBe(1000);
    expect(custom.endTime).toBe(2000);
  });

  it("ignores unknown values and custom bounds outside the custom window", () => {
    const filters = filtersFrom("window=year&outcome=maybe&from=5");
    expect(filters.window).toBe(DEFAULT_WINDOW);
    expect(filters.outcome).toBeNull();
    expect(filters.from).toBeNull();
  });

  it("round-trips datetime-local values and splits outcomes at 400", () => {
    const ms = new Date(2026, 11, 11, 9, 30).getTime();
    expect(toLocalInput(ms)).toBe("2026-12-11T09:30");
    expect(fromLocalInput("2026-12-11T09:30")).toBe(ms);
    expect(fromLocalInput("")).toBeNull();
    expect(outcomeOf(399)).toBe("success");
    expect(outcomeOf(400)).toBe("failure");
  });
});
