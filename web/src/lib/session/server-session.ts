import { cookies } from "next/headers";
import { parsePlatformSession, parseSession, PLATFORM_COOKIE, SESSION_COOKIE, type DevSession, type PlatformSession } from "./dev-token";

/** Reads the account session (principal and account) in a server component or route handler. */
export async function readSession(): Promise<DevSession | null> {
  const store = await cookies();
  return parseSession(store.get(SESSION_COOKIE)?.value);
}

/** Reads the platform session; the account and workspace consoles never call this. */
export async function readPlatformSession(): Promise<PlatformSession | null> {
  const store = await cookies();
  return parsePlatformSession(store.get(PLATFORM_COOKIE)?.value);
}
