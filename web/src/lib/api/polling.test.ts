import { ACTIVE_POLL_MS, pollWhile } from "./polling";

describe("pollWhile", () => {
  it("polls only while something is active and never in background tabs", () => {
    const options = pollWhile<{ active: boolean }>((data) => Boolean(data?.active));
    expect(options.refetchIntervalInBackground).toBe(false);
    expect(options.refetchInterval({ state: { data: { active: true } } })).toBe(ACTIVE_POLL_MS);
    expect(options.refetchInterval({ state: { data: { active: false } } })).toBe(false);
    expect(options.refetchInterval({ state: { data: undefined } })).toBe(false);
  });
});
