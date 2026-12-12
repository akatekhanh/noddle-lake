"use client";

import { QueryClientProvider } from "@tanstack/react-query";
import { useState, type ReactNode } from "react";
import { ConsoleFrame, navItems, UserMenu } from "@/components/kit";
import { makeQueryClient, redirectToPlatformSignIn } from "@/lib/api/query-client";
import { PLATFORM_SIGN_IN_PATH } from "@/lib/session/console-routing";
import { usePlatformPrincipal } from "@/features/platform/queries";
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
  return (
    <QueryClientProvider client={client}>
      <PlatformFrame principal={principal}>{children}</PlatformFrame>
    </QueryClientProvider>
  );
}

const ROLE_LABEL: Record<string, string> = { PLATFORM_ADMIN: "Platform admin", BILLING_ADMIN: "Billing admin", SUPPORT: "Support", VIEWER: "Viewer" };

/** The strongest role's label; "Platform admin" until the answer arrives. */
function staffContext(roles: string[] | undefined): string {
  const first = ["PLATFORM_ADMIN", "BILLING_ADMIN", "SUPPORT", "VIEWER"].find((r) => roles?.includes(r));
  return first ? ROLE_LABEL[first]! : roles?.length === 0 ? "No staff role" : "Platform admin";
}

function PlatformFrame({ principal, children }: { principal: string; children: ReactNode }) {
  const me = usePlatformPrincipal();
  const footer = (collapsed: boolean) => (
    <UserMenu
      principal={principal}
      context={staffContext(me.data?.roles)}
      signInHref={PLATFORM_SIGN_IN_PATH}
      collapsed={collapsed}
      onSignOut={() => void endPlatformSession()}
    />
  );
  return (
    <ConsoleFrame consoleName="Platform console" items={navItems(PLATFORM_AREAS, PLATFORM_ROOT)} footer={footer}>
      <PlatformGate>{children}</PlatformGate>
    </ConsoleFrame>
  );
}
