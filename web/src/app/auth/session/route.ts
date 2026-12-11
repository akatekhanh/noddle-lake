import { NextResponse, type NextRequest } from "next/server";
import { isValidName, SESSION_COOKIE } from "@/lib/session/dev-token";
import { isSameOriginJson } from "@/lib/session/request-guards";

/** The origin the browser used: Next normalises nextUrl's host, so read Host. */
function requestOrigin(request: NextRequest): string {
  return `${request.nextUrl.protocol}//${request.headers.get("host") ?? request.nextUrl.host}`;
}

const FORBIDDEN = { error_code: "PERMISSION_DENIED", message: "Sign-in requests must come from this console." };

// Development sign-in only (ADR-016 default). Sets or clears the HttpOnly
// cookie holding the principal; no business logic here - the metastore
// validates the token built from it on every call.
export async function POST(request: NextRequest) {
  if (!isSameOriginJson(request.headers, requestOrigin(request), true)) {
    return NextResponse.json(FORBIDDEN, { status: 403 });
  }
  const body = (await request.json().catch(() => ({}))) as { principal?: unknown };
  const principal = typeof body.principal === "string" ? body.principal.trim() : "";
  if (!isValidName(principal)) {
    return NextResponse.json(
      { error_code: "INVALID_PARAMETER_VALUE", message: "Use letters, digits, dot, dash or underscore (up to 64)." },
      { status: 400 },
    );
  }
  const response = NextResponse.json({ principal });
  response.cookies.set(SESSION_COOKIE, principal, {
    httpOnly: true,
    sameSite: "lax",
    secure: request.nextUrl.protocol === "https:",
    path: "/",
    maxAge: 60 * 60 * 12,
  });
  return response;
}

export async function DELETE(request: NextRequest) {
  if (!isSameOriginJson(request.headers, requestOrigin(request), false)) {
    return NextResponse.json(FORBIDDEN, { status: 403 });
  }
  const response = NextResponse.json({ signedOut: true });
  response.cookies.delete(SESSION_COOKIE);
  return response;
}
