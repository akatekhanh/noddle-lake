/** Clock time of an epoch-ms instant in the viewer's locale, e.g. "14:05". */
export function formatTimeOfDay(ms: number): string {
  return new Date(ms).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
}

export const WINDOWS = [
  { value: 60, label: "Last hour" },
  { value: 360, label: "Last 6 hours" },
  { value: 1440, label: "Last 24 hours" },
  { value: 10080, label: "Last 7 days" },
] as const;
