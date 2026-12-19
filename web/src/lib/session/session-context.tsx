"use client";

import { createContext, useContext, type ReactNode } from "react";
import type { DevSession } from "./dev-token";

// The signed-in principal, read from the HttpOnly cookie by a server layout
// and handed down; the browser never sees a token.
const SessionContext = createContext<DevSession | null>(null);

export function SessionProvider({ session, children }: { session: DevSession; children: ReactNode }) {
  return <SessionContext.Provider value={session}>{children}</SessionContext.Provider>;
}

/** The session when there is one: the platform console has no account session. */
export function useOptionalSession(): DevSession | null {
  return useContext(SessionContext);
}

export function useSession(): DevSession {
  const session = useContext(SessionContext);
  if (!session) throw new Error("useSession must be used inside <SessionProvider>");
  return session;
}
