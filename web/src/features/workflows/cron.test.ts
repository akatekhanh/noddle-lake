import { describeCron, describeInterval, isValidTimezone, nextRuns, parseCron } from "./cron";

function spec(expression: string) {
  const parsed = parseCron(expression);
  if (!parsed.ok) throw new Error(parsed.error);
  return parsed.spec;
}

const FROM = Date.UTC(2026, 11, 7, 10, 30); // Monday 7 Dec 2026, 10:30 UTC

describe("parseCron", () => {
  it("parses ranges, steps, lists and names", () => {
    const s = spec("*/15 9-17 * JAN,JUL MON-FRI");
    expect(s.minutes).toEqual([0, 15, 30, 45]);
    expect(s.hours).toEqual([9, 10, 11, 12, 13, 14, 15, 16, 17]);
    expect(s.months).toEqual([1, 7]);
    expect(s.daysOfWeek).toEqual([1, 2, 3, 4, 5]);
  });

  it("reads Quartz expressions (seconds first, Sunday = 1, ?)", () => {
    const s = spec("0 0 6 ? * 2");
    expect(s.minutes).toEqual([0]);
    expect(s.hours).toEqual([6]);
    expect(s.daysOfWeek).toEqual([1]);
    expect(s.domRestricted).toBe(false);
  });

  it("refuses malformed expressions with a reason", () => {
    expect(parseCron("0 6 * *")).toMatchObject({ ok: false });
    expect(parseCron("61 * * * *")).toEqual({ ok: false, error: "Minute: 61 is outside 0-59" });
    expect(parseCron("0 0 L * ?")).toMatchObject({ ok: false });
  });
});

describe("describeCron", () => {
  it("says common schedules in words with the timezone", () => {
    expect(describeCron(spec("0 6 * * *"), "Europe/Paris")).toBe("At 06:00, every day (Europe/Paris)");
    expect(describeCron(spec("*/5 * * * *"), "UTC")).toBe("Every 5 minutes (UTC)");
    expect(describeCron(spec("30 9 * * 1-5"), "UTC")).toBe("At 09:30, on weekdays (UTC)");
    expect(describeCron(spec("0 2 1 * *"), "UTC")).toBe("At 02:00, on day 1 of the month (UTC)");
    expect(describeCron(spec("0 * * * SUN"), "UTC")).toBe("Every hour at minute 0, on Sunday (UTC)");
  });
});

// covers("AC-WF-02")
describe("nextRuns", () => {
  it("lists the next slots in the trigger's timezone", () => {
    expect(nextRuns(spec("0 6 * * *"), "UTC", FROM, 2)).toEqual([Date.UTC(2026, 11, 8, 6), Date.UTC(2026, 11, 9, 6)]);
    // 06:00 in Ho Chi Minh City (UTC+7) is 23:00 UTC the day before.
    expect(nextRuns(spec("0 6 * * *"), "Asia/Ho_Chi_Minh", FROM, 1)).toEqual([Date.UTC(2026, 11, 7, 23)]);
  });

  it("honours weekdays and minute steps", () => {
    expect(nextRuns(spec("0 9 * * SAT"), "UTC", FROM, 1)).toEqual([Date.UTC(2026, 11, 12, 9)]);
    expect(nextRuns(spec("*/20 * * * *"), "UTC", FROM, 3)).toEqual([Date.UTC(2026, 11, 7, 10, 40), Date.UTC(2026, 11, 7, 11, 0), Date.UTC(2026, 11, 7, 11, 20)]);
  });
});

describe("helpers", () => {
  it("checks timezones and words the table-update interval", () => {
    expect(isValidTimezone("Europe/Paris")).toBe(true);
    expect(isValidTimezone("Mars/Olympus")).toBe(false);
    expect(describeInterval(0)).toBe("Runs after every new snapshot of a watched table.");
    expect(describeInterval(300)).toBe("Runs at most once every 5 minutes, after a new snapshot of a watched table.");
    expect(describeInterval(3600)).toBe("Runs at most once every hour, after a new snapshot of a watched table.");
  });
});
