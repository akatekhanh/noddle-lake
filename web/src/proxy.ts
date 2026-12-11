import { NextResponse, type NextRequest } from "next/server";
import { formatDevToken, parsePrincipal, parseWorkspaceHeader, SESSION_COOKIE, WORKSPACE_HEADER } from "@/lib/session/dev-token";

// ADR-012: the browser calls same-origin /api/*; this proxy rewrites it to
// the metastore and attaches `Authorization: Bearer dev:<name>[@<workspace>]`
// built from the HttpOnly principal cookie and the X-Lake-Workspace header
// (the workspace console's URL workspace), so browser JS never holds a token.
// Console pages without a session redirect to /sign-in.
const METASTORE_URL = process.env.LAKE_METASTORE_URL ?? "http://127.0.0.1:8480";

export function proxy(request: NextRequest) {
  const principal = parsePrincipal(request.cookies.get(SESSION_COOKIE)?.value);
  const { pathname, search } = request.nextUrl;

  if (pathname === "/api" || pathname.startsWith("/api/")) {
    let workspace: string | null;
    try {
      workspace = parseWorkspaceHeader(request.headers.get(WORKSPACE_HEADER));
    } catch {
      return NextResponse.json({ error_code: "INVALID_PARAMETER_VALUE", message: "INVALID_PARAMETER_VALUE: bad workspace name" }, { status: 400 });
    }
    const headers = new Headers(request.headers);
    headers.delete("authorization");
    headers.delete("cookie");
    headers.delete(WORKSPACE_HEADER);
    if (principal) headers.set("authorization", `Bearer ${formatDevToken(principal, workspace)}`);
    const target = new URL(`${pathname}${search}`, METASTORE_URL);
    return NextResponse.rewrite(target, { request: { headers } });
  }

  if (!principal) {
    const signIn = new URL("/sign-in", request.url);
    if (pathname !== "/") signIn.searchParams.set("next", `${pathname}${search}`);
    return NextResponse.redirect(signIn);
  }
  return NextResponse.next();
}

export const config = {
  // Everything except the sign-in flow, Next internals and static files.
  matcher: ["/((?!sign-in|auth/|_next/|favicon.ico|.*\\.(?:svg|png|ico|txt)$).*)"],
};
