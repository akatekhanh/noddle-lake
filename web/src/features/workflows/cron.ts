// Cron preview for the trigger panel: parses a 5-field cron, or a
// Quartz-style one (seconds first, optional year, `?`), describes it in
// words and lists the next run times in the trigger's timezone. The
// scheduler is the authority; this only previews.

export type CronSpec = {
  minutes: number[];
  hours: number[];
  daysOfMonth: number[];
  months: number[];
  /** 0 = Sunday. */
  daysOfWeek: number[];
  /** Which day fields were restricted (cron ORs them when both are). */
  domRestricted: boolean;
  dowRestricted: boolean;
  raw: { minute: string; hour: string; dom: string; month: string; dow: string };
};

export type CronParse = { ok: true; spec: CronSpec } | { ok: false; error: string };

const MONTH_NAMES = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"];
const DOW_NAMES = ["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"];
const MONTH_LABELS = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DOW_LABELS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

type FieldDef = { name: string; min: number; max: number; names?: string[]; namesBase?: number };

function range(from: number, to: number, step = 1): number[] {
  const out: number[] = [];
  for (let v = from; v <= to; v += step) out.push(v);
  return out;
}

function parseValue(token: string, def: FieldDef): number {
  const upper = token.toUpperCase();
  const named = def.names?.indexOf(upper) ?? -1;
  if (named >= 0) return named + (def.namesBase ?? 0);
  if (!/^\d+$/.test(token)) throw new Error(`${def.name}: "${token}" is not a number`);
  return Number(token);
}

function parseField(text: string, def: FieldDef): number[] {
  const values = new Set<number>();
  for (const part of text.split(",")) {
    const [base, stepText] = part.split("/");
    const step = stepText === undefined ? 1 : Number(stepText);
    if (!Number.isInteger(step) || step < 1) throw new Error(`${def.name}: bad step "${stepText}"`);
    let from: number;
    let to: number;
    if (base === "*" || base === "?") {
      from = def.min;
      to = def.max;
    } else if (base?.includes("-")) {
      const [a, b] = base.split("-");
      from = parseValue(a ?? "", def);
      to = parseValue(b ?? "", def);
    } else {
      from = parseValue(base ?? "", def);
      to = stepText === undefined ? from : def.max;
    }
    if (from < def.min || to > def.max || from > to) throw new Error(`${def.name}: ${part} is outside ${def.min}-${def.max}`);
    for (const v of range(from, to, step)) values.add(v);
  }
  return [...values].sort((a, b) => a - b);
}

/** Parses a 5-field cron, or a 6/7-field Quartz cron (seconds and year are ignored). */
export function parseCron(expression: string): CronParse {
  const fields = expression.trim().split(/\s+/).filter(Boolean);
  if (fields.length < 5 || fields.length > 7) {
    return { ok: false, error: "Use 5 fields (minute hour day-of-month month day-of-week), or a Quartz expression with seconds first." };
  }
  const quartz = fields.length > 5;
  const [minute, hour, dom, month, dow] = (quartz ? fields.slice(1, 6) : fields) as [string, string, string, string, string];
  if (/[LW#]/i.test(`${dom} ${dow}`.replace(/[A-Z]{3}/gi, ""))) {
    return { ok: false, error: "L, W and # are not previewed; the scheduler still accepts them." };
  }
  try {
    const dowDef: FieldDef = quartz
      ? { name: "Day of week", min: 1, max: 7, names: DOW_NAMES, namesBase: 1 }
      : { name: "Day of week", min: 0, max: 7, names: DOW_NAMES };
    const rawDow = parseField(dow, dowDef);
    const spec: CronSpec = {
      minutes: parseField(minute, { name: "Minute", min: 0, max: 59 }),
      hours: parseField(hour, { name: "Hour", min: 0, max: 23 }),
      daysOfMonth: parseField(dom, { name: "Day of month", min: 1, max: 31 }),
      months: parseField(month, { name: "Month", min: 1, max: 12, names: MONTH_NAMES, namesBase: 1 }),
      // Quartz numbers Sunday 1; plain cron 0 or 7.
      daysOfWeek: [...new Set(rawDow.map((d) => (quartz ? d - 1 : d % 7)))].sort((a, b) => a - b),
      domRestricted: dom !== "*" && dom !== "?",
      dowRestricted: dow !== "*" && dow !== "?",
      raw: { minute, hour, dom, month, dow },
    };
    return { ok: true, spec };
  } catch (cause) {
    return { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  }
}

function pad(n: number): string {
  return String(n).padStart(2, "0");
}

function list(labels: string[]): string {
  if (labels.length <= 1) return labels[0] ?? "";
  return `${labels.slice(0, -1).join(", ")} and ${labels.at(-1)}`;
}

function timePart(spec: CronSpec): string {
  const { minute, hour } = spec.raw;
  const everyMinutes = /^\*\/(\d+)$/.exec(minute);
  if (minute === "*" && hour === "*") return "Every minute";
  if (everyMinutes && hour === "*") return `Every ${everyMinutes[1]} minutes`;
  if (spec.minutes.length === 1 && hour === "*") return `Every hour at minute ${spec.minutes[0]}`;
  if (spec.minutes.length === 1 && spec.hours.length <= 4) {
    return `At ${list(spec.hours.map((h) => `${pad(h)}:${pad(spec.minutes[0]!)}`))}`;
  }
  const minutes = minute === "*" ? "every minute" : `minute ${list(spec.minutes.map(String))}`;
  const hours = hour === "*" ? "every hour" : `hour ${list(spec.hours.map(String))}`;
  return `At ${minutes} of ${hours}`;
}

function dayPart(spec: CronSpec): string {
  const days = spec.daysOfWeek;
  const weekdays = days.length === 5 && [1, 2, 3, 4, 5].every((d) => days.includes(d));
  const dow = spec.dowRestricted ? (weekdays ? "on weekdays" : `on ${list(days.map((d) => DOW_LABELS[d]!))}`) : "";
  const dom = spec.domRestricted ? `on day ${list(spec.daysOfMonth.map(String))} of the month` : "";
  const day = dow && dom ? `${dom} or ${dow}` : dow || dom || "every day";
  const month = spec.raw.month === "*" ? "" : ` in ${list(spec.months.map((m) => MONTH_LABELS[m - 1]!))}`;
  return `${day}${month}`;
}

/** "At 06:00 every day (Europe/Paris)" - the words the trigger panel shows. */
export function describeCron(spec: CronSpec, timezone: string): string {
  const time = timePart(spec);
  const day = dayPart(spec);
  const joined = time.startsWith("Every") && day === "every day" ? time : `${time}, ${day}`;
  return `${joined} (${timezone || "UTC"})`;
}

/** True when the browser knows the IANA zone name. */
export function isValidTimezone(zone: string): boolean {
  try {
    new Intl.DateTimeFormat("en-US", { timeZone: zone });
    return zone.trim() !== "";
  } catch {
    return false;
  }
}

type WallClock = { month: number; day: number; weekday: number; hour: number; minute: number };

function wallClock(ms: number, formatter: Intl.DateTimeFormat): WallClock {
  const parts = Object.fromEntries(formatter.formatToParts(new Date(ms)).map((p) => [p.type, p.value]));
  return {
    month: Number(parts.month),
    day: Number(parts.day),
    weekday: DOW_NAMES.indexOf(String(parts.weekday).toUpperCase().slice(0, 3)),
    hour: Number(parts.hour) % 24,
    minute: Number(parts.minute),
  };
}

function dayMatches(spec: CronSpec, wall: WallClock): boolean {
  if (!spec.months.includes(wall.month)) return false;
  const dom = spec.daysOfMonth.includes(wall.day);
  const dow = spec.daysOfWeek.includes(wall.weekday);
  if (spec.domRestricted && spec.dowRestricted) return dom || dow;
  if (spec.domRestricted) return dom;
  if (spec.dowRestricted) return dow;
  return true;
}

const MINUTE = 60_000;

/**
 * The next `count` run times after `from` (epoch ms) in `timezone`. It walks
 * forward, skipping whole hours and days that cannot match, and gives up
 * after about two years.
 */
export function nextRuns(spec: CronSpec, timezone: string, from: number, count: number): number[] {
  const formatter = new Intl.DateTimeFormat("en-US", {
    timeZone: timezone || "UTC",
    hourCycle: "h23",
    month: "numeric",
    day: "numeric",
    weekday: "short",
    hour: "numeric",
    minute: "numeric",
  });
  const runs: number[] = [];
  let t = Math.floor(from / MINUTE) * MINUTE + MINUTE;
  const limit = from + 2 * 366 * 24 * 60 * MINUTE;
  while (runs.length < count && t < limit) {
    const wall = wallClock(t, formatter);
    const minuteOfDay = wall.hour * 60 + wall.minute;
    if (!dayMatches(spec, wall)) {
      // Jump close to the next local midnight, leaving an hour for DST shifts.
      t += Math.max(1, 1440 - minuteOfDay - 60) * MINUTE;
    } else if (!spec.hours.includes(wall.hour)) {
      t += (60 - wall.minute) * MINUTE;
    } else {
      if (spec.minutes.includes(wall.minute)) runs.push(t);
      t += MINUTE;
    }
  }
  return runs;
}

/** "every 5 min", "at most once an hour" style phrase for min_interval_seconds. */
export function describeInterval(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds <= 0) return "Runs after every new snapshot of a watched table.";
  const units: [number, string][] = [
    [86_400, "day"],
    [3_600, "hour"],
    [60, "minute"],
    [1, "second"],
  ];
  const [size, unit] = units.find(([size]) => seconds % size === 0) ?? [1, "second"];
  const n = seconds / size;
  return `Runs at most once every ${n === 1 ? unit : `${n} ${unit}s`}, after a new snapshot of a watched table.`;
}
