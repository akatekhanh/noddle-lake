// Guards for the development sign-in flow (security review 2026-12-11,
// findings 7 and 8). Pure functions so they are easy to test.

const PLACEHOLDER_ORIGIN = "http://console.invalid";

/**
 * The post-sign-in target as a same-origin path, or "/" when `next` would
 * leave the console. Resolving with the URL parser (not a prefix check)
 * catches `/\evil.example`, `/\t/evil.example` and other spellings that
 * browsers treat as another host.
 */
export function safeNextPath(next: string | null | undefined): string {
  if (!next || !next.startsWith("/")) return "/";
  let url: URL;
  try {
    url = new URL(next, PLACEHOLDER_ORIGIN);
  } catch {
    return "/";
  }
  if (url.origin !== PLACEHOLDER_ORIGIN) return "/";
  return `${url.pathname}${url.search}${url.hash}`;
}

type HeaderSource = { get(name: string): string | null };

/**
 * True when a session-changing request comes from the console itself: a
 * JSON body (a cross-site HTML form cannot send application/json without a
 * CORS preflight) and, when the browser says where it came from, the same
 * origin. Requests without Sec-Fetch-Site and Origin are not from a browser,
 * so they cannot carry a victim's cookies.
 */
export function isSameOriginJson(headers: HeaderSource, origin: string, requireJson: boolean): boolean {
  if (requireJson && !(headers.get("content-type") ?? "").toLowerCase().startsWith("application/json")) {
    return false;
  }
  const site = headers.get("sec-fetch-site");
  if (site && site !== "same-origin") return false;
  const from = headers.get("origin");
  return !from || from === origin;
}
