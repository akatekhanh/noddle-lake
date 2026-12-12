// Shared parts of the dev sign-in route handlers (src/app/auth/*). Each
// session kind has its own cookie; a handler only ever sets or clears its own.
import { NextResponse, type NextRequest } from "next/server";
import { isSameOriginJson } from "./request-guards";

/** The origin the browser used: Next normalises nextUrl's host, so read Host. */
function requestOrigin(request: NextRequest): string {
  return `${request.nextUrl.protocol}//${request.headers.get("host") ?? request.nextUrl.host}`;
}

const FORBIDDEN = { error_code: "PERMISSION_DENIED", message: "Sign-in requests must come from this console." };

/** A 403 response when the request is not a same-origin (JSON) request from the console, else null. */
export function refuseForeign(request: NextRequest, requireJson: boolean): NextResponse | null {
  return isSameOriginJson(request.headers, requestOrigin(request), requireJson) ? null : NextResponse.json(FORBIDDEN, { status: 403 });
}

export function invalid(message: string): NextResponse {
  return NextResponse.json({ error_code: "INVALID_PARAMETER_VALUE", message }, { status: 400 });
}

/** HttpOnly, SameSite=Lax, Secure over https, 12 hours. */
export function setSessionCookie(response: NextResponse, request: NextRequest, name: string, value: string): NextResponse {
  response.cookies.set(name, value, {
    httpOnly: true,
    sameSite: "lax",
    secure: request.nextUrl.protocol === "https:",
    path: "/",
    maxAge: 60 * 60 * 12,
  });
  return response;
}

export { ACCOUNT_RULE, NAME_RULE } from "./rules";
