import { describe, expect, it } from "vitest";
import { isSameOriginJson, safeNextPath } from "./request-guards";

describe("safeNextPath", () => {
  it.each([
    ["/w/main/catalog?x=1#t", "/w/main/catalog?x=1#t"],
    ["/account", "/account"],
  ])("keeps same-origin path %s", (input, expected) => {
    expect(safeNextPath(input)).toBe(expected);
  });

  it.each([undefined, null, "", "https://evil.example/", "//evil.example/x", "/\\evil.example/x", "/\t/evil.example", "evil"])(
    "falls back to / for %s",
    (input) => {
      expect(safeNextPath(input)).toBe("/");
    },
  );
});

const headers = (values: Record<string, string>) => new Headers(values);
const ORIGIN = "http://localhost:3470";

describe("isSameOriginJson", () => {
  it("accepts a same-origin JSON request", () => {
    const h = headers({ "content-type": "application/json", origin: ORIGIN, "sec-fetch-site": "same-origin" });
    expect(isSameOriginJson(h, ORIGIN, true)).toBe(true);
  });

  it("refuses a text/plain form post (login CSRF)", () => {
    const h = headers({ "content-type": "text/plain", origin: "https://evil.example", "sec-fetch-site": "cross-site" });
    expect(isSameOriginJson(h, ORIGIN, true)).toBe(false);
  });

  it("refuses JSON from another origin", () => {
    expect(isSameOriginJson(headers({ "content-type": "application/json", origin: "https://evil.example" }), ORIGIN, true)).toBe(false);
    expect(isSameOriginJson(headers({ "content-type": "application/json", "sec-fetch-site": "same-site" }), ORIGIN, true)).toBe(false);
  });

  it("does not require a body type when asked not to (sign-out)", () => {
    expect(isSameOriginJson(headers({ origin: ORIGIN }), ORIGIN, false)).toBe(true);
    expect(isSameOriginJson(headers({ origin: "https://evil.example" }), ORIGIN, false)).toBe(false);
  });
});
