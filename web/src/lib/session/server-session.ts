import { cookies } from "next/headers";
import { parsePrincipal, SESSION_COOKIE, type DevSession } from "./dev-token";

/** Reads the signed-in dev principal in a server component or route handler. */
export async function readSession(): Promise<DevSession | null> {
  const store = await cookies();
  const principal = parsePrincipal(store.get(SESSION_COOKIE)?.value);
  return principal ? { principal } : null;
}
