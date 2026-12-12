"use client";

import { QueryClientProvider } from "@tanstack/react-query";
import { useState, type ReactNode } from "react";
import { ConsoleFrame, navItems, UserMenu } from "@/components/kit";
import { makeQueryClient, redirectToPlatformSignIn } from "@/lib/api/query-client";
import { PLATFORM_SIGN_IN_PATH } from "@/lib/session/console-routing";
import { endPlatformSession } from "@/lib/session/session-actions";
import { PLATFORM_AREAS, PLATFORM_ROOT } from "./areas";
import { PlatformGate } from "./platform-gate";

/**
 * The platform console (ADR-024): our staff's view of tenants as records.
 * Its own session kind, query cache and 401 handling; it has no console
 * switcher, because a platform session never opens an account or
 * workspace console. A name that is not a platform admin sees one calm
 * page (PlatformGate); the server refuses its calls regardless.
 */
export function PlatformShell({ principal, children }: { principal: string; children: ReactNode }) {
  const [client] = useState(() => makeQueryClient(redirectToPlatformSignIn));
  const footer = (collapsed: boolean) => (
    <UserMenu
      principal={principal}
      context="Platform admin"
      signInHref={PLATFORM_SIGN_IN_PATH}
      collapsed={collapsed}
      onSignOut={() => void endPlatformSession()}
    />
  );
  return (
    <QueryClientProvider client={client}>
      <ConsoleFrame consoleName="Platform console" items={navItems(PLATFORM_AREAS, PLATFORM_ROOT)} footer={footer}>
        <PlatformGate>{children}</PlatformGate>
      </ConsoleFrame>
    </QueryClientProvider>
  );
}
