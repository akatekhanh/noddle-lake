"use client";

import { QueryClientProvider } from "@tanstack/react-query";
import { LogOut, ShieldCheck } from "lucide-react";
import { usePathname } from "next/navigation";
import { useState, type ReactNode } from "react";
import { ConsoleFrame, navItems, UserMenu, type CommandItem } from "@/components/kit";
import { makeQueryClient, redirectToPlatformSignIn } from "@/lib/api/query-client";
import { PLATFORM_SIGN_IN_PATH } from "@/lib/session/console-routing";
import { usePlatformPrincipal } from "@/features/platform/queries";
import { endPlatformSession } from "@/lib/session/session-actions";
import { PLATFORM_HINTS } from "../start/area-hints";
import { ConsoleStart } from "../start/console-start";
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
  const user = (
    <UserMenu
      variant="topbar"
      principal={principal}
      context={staffContext(me.data?.roles)}
      signInHref={PLATFORM_SIGN_IN_PATH}
      onSignOut={() => void endPlatformSession()}
    />
  );
  const commands: CommandItem[] = [{ id: "session:sign-out", label: "Sign out", group: "Actions", icon: LogOut, onSelect: () => void endPlatformSession() }];
  const items = navItems(PLATFORM_AREAS, PLATFORM_ROOT);
  // The root redirects to the accounts list; the start band shows above it.
  const landing = (usePathname() ?? "") === `${PLATFORM_ROOT}/accounts`;
  return (
    <ConsoleFrame
      consoleName="Platform console"
      items={items}
      switcher={<StaffBadge />}
      user={user}
      commands={commands}
      recentScope={`platform.${principal}`}
      homeHref={PLATFORM_ROOT}
    >
      <PlatformGate>
        {landing ? <ConsoleStart items={items} hints={PLATFORM_HINTS} skip={["accounts"]} /> : null}
        {children}
      </PlatformGate>
    </ConsoleFrame>
  );
}

/** The platform console has no switcher: a platform session never opens another console. */
function StaffBadge() {
  return (
    <span className="flex min-w-0 items-center gap-2.5 pl-1">
      <span className="flex size-7 shrink-0 items-center justify-center rounded-md border border-border bg-surface shadow-xs">
        <ShieldCheck aria-hidden className="size-3.5 text-ink" />
      </span>
      <span className="flex min-w-0 flex-col leading-none">
        <span className="hidden text-[10px] leading-3 font-medium tracking-wider text-muted uppercase sm:block">Console</span>
        <span className="truncate text-body leading-5 font-semibold tracking-tight text-ink">Platform</span>
      </span>
      <span className="hidden rounded-full bg-subtle px-2 text-2xs leading-5 font-medium text-muted ring-1 ring-inset ring-border/60 sm:inline">Staff only</span>
    </span>
  );
}
